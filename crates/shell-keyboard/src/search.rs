//! Error-tolerant trie search.
//!
//! Each dictionary word is aligned with the taps by a weighted edit distance:
//! substitutions cost what the touch model says (near keys are cheap), plus
//! insertions (extra taps), omissions (skipped letters), transpositions, and
//! cheap doubled-letter edits. Rows of the edit-distance table are computed
//! once per trie node, so shared prefixes are paid for once. Subtrees are
//! pruned by a spatial bound and by the best unigram cost below them.

use std::collections::BinaryHeap;

use crate::Params;
use crate::dict::{Dictionary, MAX_KEY, dequantize};
use crate::fold::{Folded, fold_char};
use crate::layout::{Input, Layout};

/// One prepared tap: its folded letter and the letters it may have meant.
#[derive(Clone, Debug)]
pub(crate) struct PTap {
    pub ch: char,
    /// (folded letter, cost) pairs; the typed letter is always present.
    pub prox: Vec<(char, f32)>,
}

/// Turns the input into prepared taps. Apostrophes and hyphens are dropped
/// (keys have none); letters that fold to two (ß) become two exact taps.
pub(crate) fn prepare(
    input: &Input,
    layout: Option<&Layout>,
    fallbacks: &[Layout],
    p: &Params,
) -> Vec<PTap> {
    let mut out = Vec::with_capacity(input.len());
    let mut buf = Vec::new();
    for t in input.taps() {
        let lc = t.ch.to_lowercase().next().unwrap_or(t.ch);
        match fold_char(lc) {
            Folded::Skip => {}
            Folded::Two(a, b) => {
                out.push(PTap {
                    ch: a,
                    prox: vec![(a, 0.0)],
                });
                out.push(PTap {
                    ch: b,
                    prox: vec![(b, 0.0)],
                });
            }
            Folded::One(c) => {
                buf.clear();
                match (layout, t.pos) {
                    (Some(l), Some((x, y))) if l.has_folded(c) => {
                        l.proximity(x, y, p.sub_max, &mut buf)
                    }
                    _ => {
                        let from = layout
                            .filter(|l| l.has_folded(c))
                            .or_else(|| fallbacks.iter().find(|l| l.has_folded(c)));
                        if let Some(l) = from {
                            // a tap known only by its key: assume its centre, trust it more
                            let (x, y) = l.folded_center(c).unwrap_or((0.0, 0.0));
                            l.proximity(x, y, p.sub_max / p.centre_scale, &mut buf);
                            for e in buf.iter_mut() {
                                e.1 *= p.centre_scale;
                            }
                        }
                    }
                }
                if !buf.iter().any(|e| e.0 == c) {
                    buf.push((c, 0.0));
                }
                out.push(PTap {
                    ch: c,
                    prox: buf.clone(),
                });
            }
        }
    }
    out
}

/// Per-dictionary cost tables for one input.
pub(crate) struct Costs {
    pub n: usize,
    /// `tc[sym * n + j]`: cost of letter `sym` for tap `j`.
    pub tc: Vec<f32>,
    /// Cost of tap `j` being an extra tap.
    pub ins: Vec<f32>,
}

impl Costs {
    pub(crate) fn new(dict: &Dictionary, taps: &[PTap], p: &Params) -> Self {
        let n = taps.len();
        let mut tc = vec![p.sub_max; dict.alphabet.len().max(1) * n];
        for (j, t) in taps.iter().enumerate() {
            for &(c, cost) in &t.prox {
                if let Some(s) = dict.sym_of(c) {
                    tc[s as usize * n + j] = cost;
                }
            }
        }
        // an extra tap is likelier next to a key just typed (two keys hit at once)
        let near =
            |a: usize, b: usize| taps[b].prox.iter().any(|e| e.0 == taps[a].ch && e.1 <= 3.5);
        let ins = (0..n)
            .map(|j| {
                if j > 0 && taps[j].ch == taps[j - 1].ch {
                    p.ins_dup
                } else if (j > 0 && near(j, j - 1)) || (j + 1 < n && near(j, j + 1)) {
                    p.ins_near
                } else {
                    p.ins
                }
            })
            .collect();
        Self { n, tc, ins }
    }
}

/// Computes the edit-distance row for appending letter `s` to a prefix.
#[inline]
fn step(
    prev: &[f32],
    pprev: Option<&[f32]>,
    cur: &mut [f32],
    s: u8,
    ps: Option<u8>,
    c: &Costs,
    p: &Params,
) {
    let n = c.n;
    let tcs = &c.tc[s as usize * n..s as usize * n + n];
    let om = if ps == Some(s) { p.omit_dup } else { p.omit };
    cur[0] = prev[0] + om;
    for j in 1..=n {
        let mut v = prev[j - 1] + tcs[j - 1];
        v = v.min(prev[j] + om);
        v = v.min(cur[j - 1] + c.ins[j - 1]);
        if let (Some(pp), Some(ps)) = (pprev, ps)
            && j >= 2
            && ps != s
        {
            let t = pp[j - 2] + c.tc[ps as usize * n + j - 1] + tcs[j - 2] + p.trans;
            v = v.min(t);
        }
        cur[j] = v;
    }
}

fn root_row(row: &mut [f32], c: &Costs, p: &Params) {
    row[0] = 0.0;
    for j in 1..=c.n {
        row[j] = row[j - 1] + c.ins[j - 1].max(p.ins_start);
    }
}

/// A word found by the search.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Hit {
    pub id: u32,
    /// Spatial cost as shown (completion or full alignment, whichever is lower).
    pub spatial: f32,
    /// Cost of the full alignment (all letters matched to taps).
    pub full: f32,
    /// The word continues past the typed letters.
    pub completion: bool,
    /// Ranking cost used for pruning: spatial + weighted unigram.
    pub total: f32,
}

impl PartialEq for Hit {
    fn eq(&self, o: &Self) -> bool {
        self.total.total_cmp(&o.total).is_eq()
    }
}
impl Eq for Hit {}
impl PartialOrd for Hit {
    fn partial_cmp(&self, o: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for Hit {
    fn cmp(&self, o: &Self) -> std::cmp::Ordering {
        self.total.total_cmp(&o.total)
    }
}

struct Search<'a> {
    d: &'a Dictionary,
    c: &'a Costs,
    p: &'a Params,
    rows: Vec<f32>,
    path: Vec<u8>,
    heap: BinaryHeap<Hit>,
    k: usize,
    max: f32,
    completions: bool,
    second_pass: bool,
    best: f32,
}

impl Search<'_> {
    fn row(&self, d: usize) -> &[f32] {
        let w = self.c.n + 1;
        &self.rows[d * w..d * w + w]
    }

    /// Totals at or above this cannot enter the results.
    fn worst(&self) -> f32 {
        let w = if self.heap.len() < self.k {
            f32::INFINITY
        } else {
            self.heap.peek().map_or(f32::INFINITY, |h| h.total)
        };
        w.min(self.best + self.p.beam)
    }

    fn push(&mut self, h: Hit) {
        if self.second_pass && self.heap.iter().any(|e| e.id == h.id) {
            // seen in the first pass, maybe with a worse alignment: keep the better one
            let mut v = std::mem::take(&mut self.heap).into_vec();
            for e in v.iter_mut().filter(|e| e.id == h.id) {
                e.full = e.full.min(h.full);
                if h.total < e.total {
                    (e.spatial, e.completion, e.total) = (h.spatial, h.completion, h.total);
                }
            }
            self.heap = v.into();
            return;
        }
        self.best = self.best.min(h.total);
        if self.heap.len() < self.k {
            self.heap.push(h);
        } else if h.total < self.heap.peek().map_or(f32::INFINITY, |e| e.total) {
            self.heap.pop();
            self.heap.push(h);
        }
    }

    fn visit(&mut self, node: u32, depth: usize, comp: f32, alive: bool) {
        let n = self.c.n;
        let full = if alive {
            self.row(depth)[n]
        } else {
            f32::INFINITY
        };
        if depth > 0 {
            let compc = comp + self.p.completion;
            let (sp, is_comp) = if full <= compc {
                (full, false)
            } else {
                (compc, true)
            };
            if sp <= self.max {
                for id in self.d.terms(node) {
                    if self.d.is_suggestible(id) {
                        let total = sp + self.p.lm_weight * self.d.unigram(id);
                        self.push(Hit {
                            id,
                            spatial: sp,
                            full,
                            completion: is_comp,
                            total,
                        });
                    }
                }
            }
        }
        if depth >= MAX_KEY {
            return;
        }
        let child_comp = if depth > 0 && alive && self.completions {
            comp.min(full)
        } else {
            comp
        };
        let w = n + 1;
        for ch in self.d.children(node) {
            let cn = self.d.nodes[ch as usize];
            if cn.best == 255 {
                continue;
            }
            let lmb = self.p.lm_weight * dequantize(cn.best);
            let mut child_alive = false;
            let mut rmin = f32::INFINITY;
            if alive {
                let ps = if depth > 0 {
                    Some(self.path[depth - 1])
                } else {
                    None
                };
                let (head, tail) = self.rows.split_at_mut((depth + 1) * w);
                let prev = &head[depth * w..depth * w + w];
                let pprev = if depth > 0 {
                    Some(&head[(depth - 1) * w..depth * w])
                } else {
                    None
                };
                let cur = &mut tail[..w];
                step(prev, pprev, cur, cn.sym, ps, self.c, self.p);
                rmin = cur.iter().copied().fold(f32::INFINITY, f32::min);
                // errors may not crowd a prefix: each cell keeps to the budget of its length
                let d1 = depth + 1;
                let dense = cur.iter().enumerate().all(|(j, &v)| {
                    v > self.p.max_spatial_base
                        + self.p.prefix_slack
                        + self.p.max_spatial_per_tap * j.max(d1) as f32
                });
                child_alive = rmin <= self.max && !dense;
            }
            let base = rmin.min(child_comp + self.p.completion);
            if base > self.max {
                if !alive {
                    break;
                }
                continue;
            }
            if base + lmb >= self.worst() {
                if !alive {
                    break; // pure completion: siblings are sorted by best cost
                }
                continue;
            }
            self.path[depth] = cn.sym;
            self.visit(ch, depth + 1, child_comp, child_alive);
        }
    }
}

/// Spatial cost limit for an input of `n` letters.
pub(crate) fn max_spatial(n: usize, p: &Params) -> f32 {
    (p.max_spatial_base + p.max_spatial_per_tap * n as f32).min(p.max_spatial_cap)
}

/// Finds the `k` best words for the input in one dictionary. `best_known` is
/// the best total already found elsewhere (other languages), in this
/// dictionary's units; words beyond it plus the beam are not searched.
pub(crate) fn search(
    d: &Dictionary,
    c: &Costs,
    p: &Params,
    k: usize,
    completions: bool,
    best_known: f32,
) -> Vec<Hit> {
    let n = c.n;
    if n == 0 || n > MAX_KEY || d.nodes.is_empty() {
        return Vec::new();
    }
    let mut s = Search {
        d,
        c,
        p,
        rows: vec![0.0; (MAX_KEY + 2) * (n + 1)],
        path: vec![0; MAX_KEY + 1],
        heap: BinaryHeap::with_capacity(k + 1),
        k,
        max: max_spatial(n, p),
        completions,
        second_pass: false,
        best: best_known,
    };
    root_row(&mut s.rows[..n + 1], c, p);
    // a tight first pass finds good words fast; its results then prune the full pass
    let full_max = s.max;
    s.max = full_max.min(p.first_pass_max);
    s.visit(0, 0, f32::INFINITY, true);
    if full_max > s.max {
        s.max = full_max;
        s.second_pass = true;
        s.visit(0, 0, f32::INFINITY, true);
    }
    let limit = s.best + p.beam;
    let mut v = s.heap.into_vec();
    v.retain(|h| h.total <= limit);
    v.sort();
    v
}

/// Scores one word (given as symbols) against the input: (spatial, full, completion).
pub(crate) fn score_syms(syms: &[u8], c: &Costs, p: &Params) -> (f32, f32, bool) {
    let n = c.n;
    let w = n + 1;
    let mut rows = vec![0.0f32; (syms.len() + 1) * w];
    root_row(&mut rows[..w], c, p);
    let mut comp = f32::INFINITY;
    for (d, &s) in syms.iter().enumerate() {
        let (head, tail) = rows.split_at_mut((d + 1) * w);
        let prev = &head[d * w..d * w + w];
        let pprev = if d > 0 {
            Some(&head[(d - 1) * w..d * w])
        } else {
            None
        };
        let ps = if d > 0 { Some(syms[d - 1]) } else { None };
        step(prev, pprev, &mut tail[..w], s, ps, c, p);
        if d + 1 < syms.len() {
            comp = comp.min(tail[n]);
        }
    }
    let full = rows[syms.len() * w + n];
    let compc = comp + p.completion;
    if full <= compc {
        (full, full, false)
    } else {
        (compc, full, true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dict::{DictionaryBuilder, WordFlags};

    fn dict() -> Dictionary {
        let mut b = DictionaryBuilder::new("xx");
        for (w, c) in [
            ("the", 2.0),
            ("there", 6.0),
            ("they", 6.0),
            ("hello", 8.0),
            ("help", 8.0),
            ("letter", 10.0),
            ("tea", 9.0),
        ] {
            b.add_word(w, c, WordFlags::default());
        }
        b.build()
    }

    fn find(word: &str, completions: bool) -> Vec<(String, f32, bool)> {
        let d = dict();
        let p = Params::default();
        let fb = [Layout::qwerty()];
        let taps = prepare(&Input::from_word(word), None, &fb, &p);
        let c = Costs::new(&d, &taps, &p);
        search(&d, &c, &p, 10, completions, f32::INFINITY)
            .into_iter()
            .map(|h| (d.word(h.id).to_string(), h.spatial, h.completion))
            .collect()
    }

    #[test]
    fn finds_typos() {
        assert_eq!(find("the", true)[0].0, "the");
        assert_eq!(find("teh", true)[0].0, "the");
        assert_eq!(find("thr", false)[0].0, "the");
        assert_eq!(find("helo", false)[0].0, "hello");
        assert_eq!(find("leter", false)[0].0, "letter");
        assert_eq!(find("hrllo", false)[0].0, "hello");
        let c = find("hel", true);
        assert!(c.iter().any(|h| h.0 == "help" && h.2));
    }

    #[test]
    fn score_matches_search() {
        let d = dict();
        let p = Params::default();
        let fb = [Layout::qwerty()];
        let taps = prepare(&Input::from_word("thw"), None, &fb, &p);
        let c = Costs::new(&d, &taps, &p);
        let hits = search(&d, &c, &p, 10, true, f32::INFINITY);
        let the = hits.iter().find(|h| d.word(h.id) == "the").unwrap();
        let mut syms = Vec::new();
        d.key_syms("the", &mut syms);
        let (sp, full, comp) = score_syms(&syms, &c, &p);
        assert!(
            (sp - the.spatial).abs() < 1e-4
                && (full - the.full).abs() < 1e-4
                && comp == the.completion
        );
    }
}
