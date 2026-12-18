//! Glide typing: matches a finger path against the ideal paths of frequent
//! words (straight lines through their key centres), SHARK²-style.
//!
//! Both paths are resampled to the same number of points. The location
//! channel compares points in place; the shape channel compares them after
//! moving both to their centroid and scaling to the same size. Candidates are
//! first narrowed to words starting near the first touch and ending near the
//! last, with a plausible path length.

use std::collections::BinaryHeap;

use crate::dict::Dictionary;
use crate::fold::fold;
use crate::layout::Layout;

const N: usize = 40;
/// Weight of the location channel (per squared key width).
const W_LOC: f32 = 6.0;
/// Weight of the shape channel.
const W_SHAPE: f32 = 12.0;
/// Weight of the start and end points (in squared key widths).
const W_ENDS: f32 = 1.0;
/// Weight of the squared log ratio of path lengths.
const W_LEN: f32 = 8.0;

type Pt = (f32, f32);

fn length(p: &[Pt]) -> f32 {
    p.windows(2)
        .map(|w| ((w[1].0 - w[0].0).powi(2) + (w[1].1 - w[0].1).powi(2)).sqrt())
        .sum()
}

/// Resamples a polyline to `N` points evenly spaced along it.
fn resample(p: &[Pt], out: &mut [Pt; N]) {
    let total = length(p);
    if p.len() == 1 || total <= 1e-6 {
        out.fill(p[0]);
        return;
    }
    let step = total / (N - 1) as f32;
    let mut seg = 0;
    let mut seg_pos = 0.0; // distance from p[seg] already consumed
    out[0] = p[0];
    for o in out.iter_mut().skip(1) {
        let mut need = step;
        loop {
            if seg + 1 >= p.len() {
                *o = p[p.len() - 1];
                break;
            }
            let (a, b) = (p[seg], p[seg + 1]);
            let len = ((b.0 - a.0).powi(2) + (b.1 - a.1).powi(2)).sqrt();
            if seg_pos + need <= len {
                seg_pos += need;
                let t = if len > 0.0 { seg_pos / len } else { 0.0 };
                *o = (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t);
                break;
            }
            need -= len - seg_pos;
            seg += 1;
            seg_pos = 0.0;
        }
    }
    out[N - 1] = p[p.len() - 1];
}

fn normalized(p: &[Pt; N], min_size: f32) -> [Pt; N] {
    let (mut cx, mut cy) = (0.0, 0.0);
    for q in p {
        cx += q.0;
        cy += q.1;
    }
    cx /= N as f32;
    cy /= N as f32;
    let (mut minx, mut maxx, mut miny, mut maxy) = (f32::MAX, f32::MIN, f32::MAX, f32::MIN);
    for q in p {
        minx = minx.min(q.0);
        maxx = maxx.max(q.0);
        miny = miny.min(q.1);
        maxy = maxy.max(q.1);
    }
    let s = (maxx - minx).max(maxy - miny).max(min_size);
    let mut out = [(0.0, 0.0); N];
    for (o, q) in out.iter_mut().zip(p) {
        *o = ((q.0 - cx) / s, (q.1 - cy) / s);
    }
    out
}

struct Prepared {
    g: [Pt; N],
    shape: [Pt; N],
    len: f32,
    kw: f32,
}

fn prepare(layout: &Layout, points: &[Pt]) -> Option<Prepared> {
    if points.len() < 2 {
        return None;
    }
    let kw = layout.scale();
    let len = length(points);
    if len < kw * 0.8 {
        return None; // a tap, not a glide
    }
    let mut g = [(0.0, 0.0); N];
    resample(points, &mut g);
    let shape = normalized(&g, kw);
    Some(Prepared { g, shape, len, kw })
}

/// Geometric cost of a word's ideal path; `None` if it cannot match.
fn word_cost(layout: &Layout, pg: &Prepared, chars: &[char], buf: &mut Vec<Pt>) -> Option<f32> {
    buf.clear();
    for &c in chars {
        let p = layout.folded_center(c)?;
        if buf.last() != Some(&p) {
            buf.push(p);
        }
    }
    let kw = pg.kw;
    let d2 = |a: Pt, b: Pt| ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)) / (kw * kw);
    // ends must be near the first and last keys
    if d2(buf[0], pg.g[0]) > 2.25 || d2(buf[buf.len() - 1], pg.g[N - 1]) > 2.25 {
        return None;
    }
    let tl = length(buf);
    if (pg.len - tl).abs() > (0.45 * tl.max(pg.len)).max(1.5 * kw) {
        return None;
    }
    let mut t = [(0.0, 0.0); N];
    resample(buf, &mut t);
    let loc: f32 = pg.g.iter().zip(&t).map(|(a, b)| d2(*a, *b)).sum::<f32>() / N as f32;
    let ts = normalized(&t, kw);
    let shape: f32 = pg
        .shape
        .iter()
        .zip(&ts)
        .map(|(a, b)| ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)).sqrt())
        .sum::<f32>()
        / N as f32;
    let ends = d2(buf[0], pg.g[0]) + d2(buf[buf.len() - 1], pg.g[N - 1]);
    let ratio = ((pg.len + kw) / (tl + kw)).ln();
    Some(W_LOC * loc + W_SHAPE * shape + W_ENDS * ends + W_LEN * ratio * ratio)
}

#[derive(PartialEq)]
struct Item(f32, u32);
impl Eq for Item {}
impl PartialOrd for Item {
    fn partial_cmp(&self, o: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for Item {
    fn cmp(&self, o: &Self) -> std::cmp::Ordering {
        self.0.total_cmp(&o.0)
    }
}

/// The `k` best words of a dictionary for a gesture: (geometric cost + unigram cost, id).
/// The unigram cost is used only to prune; callers re-rank with context.
pub(crate) fn decode(d: &Dictionary, layout: &Layout, points: &[Pt], k: usize) -> Vec<(f32, u32)> {
    let Some(pg) = prepare(layout, points) else {
        return Vec::new();
    };
    // letters whose key is near the first / last touch
    let near = |p: Pt| -> Vec<char> {
        let mut v = Vec::new();
        layout.proximity(p.0, p.1, 2.5, &mut v);
        v.into_iter().map(|e| e.0).collect()
    };
    let firsts = near(pg.g[0]);
    let lasts = near(pg.g[N - 1]);
    let mut heap: BinaryHeap<Item> = BinaryHeap::with_capacity(k + 1);
    let mut buf = Vec::with_capacity(32);
    for gw in d.gesture_words() {
        let (Some(f), Some(l)) = (gw.chars.first(), gw.chars.last()) else {
            continue;
        };
        if !firsts.contains(f) || !lasts.contains(l) {
            continue;
        }
        let uni = d.unigram(gw.id);
        if heap.len() >= k && uni >= heap.peek().map_or(f32::MAX, |i| i.0) {
            continue;
        }
        let Some(geo) = word_cost(layout, &pg, &gw.chars, &mut buf) else {
            continue;
        };
        let total = geo + uni;
        if heap.len() < k {
            heap.push(Item(total, gw.id));
        } else if total < heap.peek().map_or(f32::MAX, |i| i.0) {
            heap.pop();
            heap.push(Item(total, gw.id));
        }
    }
    let mut v: Vec<(f32, u32)> = heap
        .into_iter()
        .map(|Item(_, id)| {
            let geo = word_cost(layout, &pg, &gw_chars(d, id), &mut buf).unwrap_or(f32::MAX);
            (geo, id)
        })
        .collect();
    v.sort_by(|a, b| a.0.total_cmp(&b.0));
    v
}

fn gw_chars(d: &Dictionary, id: u32) -> Vec<char> {
    fold(d.word(id)).chars().collect()
}

/// Geometric cost of one word for a gesture (for user words).
pub(crate) fn score_word(layout: &Layout, points: &[Pt], word: &str) -> Option<f32> {
    let pg = prepare(layout, points)?;
    let chars: Vec<char> = fold(word).chars().collect();
    if chars.len() < 2 {
        return None;
    }
    word_cost(layout, &pg, &chars, &mut Vec::new())
}

/// The ideal path of a word on a layout (key centres), for tests and demos.
pub fn ideal_path(layout: &Layout, word: &str) -> Vec<(f32, f32)> {
    fold(word)
        .chars()
        .filter_map(|c| layout.folded_center(c))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resample_even() {
        let mut out = [(0.0, 0.0); N];
        resample(&[(0.0, 0.0), (10.0, 0.0), (10.0, 10.0)], &mut out);
        assert_eq!(out[0], (0.0, 0.0));
        assert_eq!(out[N - 1], (10.0, 10.0));
        let mid = out[(N - 1) / 2];
        assert!((mid.0 - 10.0).abs() < 0.6 && mid.1 < 0.6);
    }
}
