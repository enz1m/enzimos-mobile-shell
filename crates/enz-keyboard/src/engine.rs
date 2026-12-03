//! The engine: active languages, user model, ranking and autocorrect decisions.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::context::{Context, looks_literal};
use crate::dict::{DictError, Dictionary, DictionaryBuilder, F_NOT_A_WORD, START, WordFlags};
use crate::fold::{
    CasePattern, Folded, apply_case, capitalize, case_pattern, fold, fold_char, same_word_typed,
};
use crate::layout::{Input, Layout};
use crate::search::{self, Costs, prepare, score_syms};
use crate::user::UserModel;
use crate::{Candidate, CandidateKind, Field, Params};

/// Lowest probability the language model gives anything.
const LM_FLOOR: f32 = 25.0;
/// Weight of the user's history against the dictionaries.
const USER_WEIGHT: f32 = 0.5;
/// Parts of a split word ("ofthe" → "of the") must be at least this common.
const SPLIT_MAX_COST: f32 = 11.0;
/// Weight of a dictionary next-word entry against the plain word frequency.
const BIGRAM_WEIGHT: f32 = 0.6;
/// Weight of a dictionary two-word context entry against the shorter contexts.
const TRIGRAM_WEIGHT: f32 = 0.5;
/// A real-word typo ("of out" → "our", "go hone" → "home"): the context's model must find the
/// other word this much likelier (nats) to offer it first in the strip (e³ ≈ 20×) …
const REAL_WORD_MARGIN: f32 = 3.0;
/// … and this much to autocorrect it (e⁸ ≈ 3000×: measured on held-out English text, about one
/// correct word in 10 000 changed, before what the user has typed themselves rules words out)
const REAL_WORD_AUTO: f32 = 8.0;

/// Text prediction engine. See the crate docs for an overview.
///
/// Queries take `&self` and are cheap; learning and configuration take `&mut self`.
/// The engine is `Send + Sync`: it can live behind a lock on a worker thread.
pub struct Engine {
    data_dir: Option<PathBuf>,
    langs: Vec<Arc<Dictionary>>,
    layout: Option<Layout>,
    fallbacks: Vec<Layout>,
    user: UserModel,
    user_dict: Dictionary,
    /// Words the app knows to be right though no dictionary has them (contacts' names): known,
    /// suggested, never saved
    extra: std::collections::HashSet<String>,
    params: Params,
}

/// A candidate before final ranking.
#[derive(Clone, Debug)]
struct Raw {
    word: String,
    spatial: f32,
    full: f32,
    completion: bool,
    shortcut: bool,
}

/// Per-language context: id of the previous word (or sentence start).
struct Ctx {
    prev_ids: Vec<Option<u32>>,
    /// Word before the previous one (`START` when the previous word starts a sentence).
    prev2_ids: Vec<Option<u32>>,
    prev: Option<String>,
    prev2: Option<String>,
    weights: Vec<f32>,
}

impl Engine {
    /// An engine loading dictionaries from `data_dir` (files named `<lang>.dict`).
    pub fn new(data_dir: impl Into<PathBuf>) -> Self {
        let mut e = Self::empty();
        e.data_dir = Some(data_dir.into());
        e
    }

    /// An engine without a data directory; add dictionaries with [`Engine::add_dictionary`].
    pub fn empty() -> Self {
        Self {
            data_dir: None,
            langs: Vec::new(),
            layout: None,
            fallbacks: vec![
                Layout::qwerty(),
                Layout::qwertz(),
                Layout::azerty(),
                Layout::russian(),
                Layout::greek(),
            ],
            user: UserModel::default(),
            extra: Default::default(),
            user_dict: DictionaryBuilder::new("user").build(),
            params: Params::default(),
        }
    }

    /// Language codes with a `.dict` file in the data directory.
    pub fn available_languages(&self) -> Vec<String> {
        let Some(dir) = &self.data_dir else {
            return Vec::new();
        };
        let mut v: Vec<String> = std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| {
                e.file_name()
                    .to_str()?
                    .strip_suffix(".dict")
                    .map(str::to_string)
            })
            .collect();
        v.sort();
        v
    }

    /// Sets the active languages, in priority order. Dictionaries already
    /// loaded are kept; missing ones are loaded from the data directory
    /// (each takes some tens of milliseconds); others are dropped.
    /// On error the active set is unchanged.
    pub fn set_languages(&mut self, codes: &[&str]) -> Result<(), DictError> {
        let mut next = Vec::with_capacity(codes.len());
        for code in codes {
            if let Some(d) = self.langs.iter().find(|d| d.locale() == *code) {
                next.push(d.clone());
                continue;
            }
            let dir = self
                .data_dir
                .as_ref()
                .ok_or(DictError::Format("no data directory"))?;
            if code.contains(['/', '\\', '.']) {
                return Err(DictError::Format("bad language code"));
            }
            next.push(Arc::new(Dictionary::load(
                &dir.join(format!("{code}.dict")),
            )?));
        }
        self.langs = next;
        Ok(())
    }

    /// Adds (activates) an already loaded dictionary, replacing one with the same locale.
    pub fn add_dictionary(&mut self, dict: Arc<Dictionary>) {
        self.langs.retain(|d| d.locale() != dict.locale());
        self.langs.push(dict);
    }

    /// The active languages' locale codes.
    pub fn languages(&self) -> Vec<&str> {
        self.langs.iter().map(|d| d.locale()).collect()
    }

    /// Sets the key geometry the taps refer to (`None`: plain typed letters,
    /// judged on built-in QWERTY/QWERTZ/AZERTY/Russian/Greek grids).
    pub fn set_layout(&mut self, layout: Option<Layout>) {
        self.layout = layout;
    }

    /// The current layout.
    pub fn layout(&self) -> Option<&Layout> {
        self.layout.as_ref()
    }

    /// Replaces the tuning parameters.
    pub fn set_params(&mut self, params: Params) {
        self.params = params;
    }

    /// The tuning parameters.
    pub fn params(&self) -> &Params {
        &self.params
    }

    /// Whether `word` is a known word: in an active dictionary (capitals the
    /// user adds allowed) or learned from the user.
    pub fn is_known(&self, word: &str) -> bool {
        if word.is_empty() {
            return false;
        }
        if self.langs.iter().any(|d| d.is_valid(word)) {
            return true;
        }
        if self.user.is_known(word) {
            return true;
        }
        let lw = word.to_lowercase();
        if self.extra.contains(&lw) {
            return true;
        }
        case_pattern(word) != CasePattern::AsDictionary && self.user.is_known(&lw)
    }

    fn blocked(&self, word: &str) -> bool {
        self.user.is_blocked(word)
    }

    fn lang_weights(&self) -> Vec<f32> {
        if self.langs.len() < 2 {
            return vec![1.0; self.langs.len()];
        }
        let counts: Vec<f32> = self
            .langs
            .iter()
            .map(|d| {
                self.user
                    .lang_counts
                    .get(d.locale())
                    .copied()
                    .unwrap_or(0.0)
            })
            .collect();
        let max = counts.iter().copied().fold(0.0f32, f32::max);
        counts
            .iter()
            .map(|c| ((c + 3.0) / (max + 3.0)).max(0.1))
            .collect()
    }

    fn ctx(&self, c: &Context) -> Ctx {
        let prev_ids: Vec<Option<u32>> = self
            .langs
            .iter()
            .map(|d| match &c.prev {
                Some(p) => d.lookup_ci(p),
                None if c.sentence_start => Some(START),
                None => None,
            })
            .collect();
        let prev2_ids = self
            .langs
            .iter()
            .map(|d| match (&c.prev, &c.prev2) {
                (Some(_), Some(p2)) => d.lookup_ci(p2),
                (Some(_), None) => Some(START),
                _ => None,
            })
            .collect();
        // a language that does not know the previous word is probably not being typed
        let mut weights = self.lang_weights();
        if c.prev.is_some() && prev_ids.iter().any(Option::is_some) {
            for (w, id) in weights.iter_mut().zip(&prev_ids) {
                if id.is_none() {
                    *w *= 0.25;
                }
            }
        }
        Ctx {
            prev_ids,
            prev2_ids,
            prev: c.prev.as_deref().map(str::to_lowercase),
            prev2: c.prev2.as_deref().map(str::to_lowercase),
            weights,
        }
    }

    /// Language-model cost of `word` in context.
    fn lm_cost(&self, word: &str, cx: &Ctx) -> f32 {
        let mut p_static = 0.0f32;
        for (li, d) in self.langs.iter().enumerate() {
            let Some(id) = d.lookup(word) else { continue };
            if !d.is_word(id) {
                continue;
            }
            let uni = (-d.unigram(id)).exp();
            let mut p = uni;
            if let Some(prev) = cx.prev_ids[li] {
                let find = |list: &[(u32, u8)]| {
                    list.iter()
                        .find(|e| e.0 == id)
                        .map_or(0.0, |e| (-crate::dict::dequantize(e.1)).exp())
                };
                let bi = d.nexts(prev);
                let tri = cx.prev2_ids[li].map_or(&[][..], |p2| d.nexts2(p2, prev));
                if !tri.is_empty() {
                    p = TRIGRAM_WEIGHT * find(tri)
                        + (1.0 - TRIGRAM_WEIGHT)
                            * (BIGRAM_WEIGHT * find(bi) + (1.0 - BIGRAM_WEIGHT) * uni);
                } else if !bi.is_empty() {
                    p = BIGRAM_WEIGHT * find(bi) + (1.0 - BIGRAM_WEIGHT) * uni;
                }
            }
            p_static = p_static.max(p * cx.weights[li]);
        }
        let p_user = self
            .user
            .prob(cx.prev2.as_deref(), cx.prev.as_deref(), word);
        let p = p_static + USER_WEIGHT * p_user;
        if p <= 0.0 {
            LM_FLOOR
        } else {
            (-p.ln()).min(LM_FLOOR)
        }
    }

    /// Candidates for the word being typed, best first.
    ///
    /// The list holds at most `max_candidates` suggestions plus the typed word
    /// (kind [`CandidateKind::Typed`]); its order is the ranking. If the first
    /// has `autocorrect` set, commit it on space/punctuation (it comes first even
    /// when a completion scores higher). Use [`crate::strip`] to lay out three slots.
    pub fn suggest(&self, input: &Input, context: &Context, field: Field) -> Vec<Candidate> {
        self.suggest_inner(input, context, field, true)
    }

    /// Alternatives for an existing word (cursor placed inside it), best first,
    /// without the word itself. Empty for known words with no likelier neighbour.
    pub fn corrections(&self, word: &str, context: &Context) -> Vec<Candidate> {
        let mut v = self.suggest_inner(&Input::from_word(word), context, Field::Normal, false);
        v.retain(|c| c.kind != CandidateKind::Typed);
        for c in &mut v {
            c.autocorrect = false;
        }
        v
    }

    fn suggest_inner(
        &self,
        input: &Input,
        context: &Context,
        field: Field,
        completions: bool,
    ) -> Vec<Candidate> {
        if input.is_empty() || !field.suggests() {
            return Vec::new();
        }
        let p = &self.params;
        let typed = input.text();
        let pattern = case_pattern(&typed);
        let literal_only = |score: f32| {
            vec![Candidate {
                word: typed.clone(),
                score,
                kind: CandidateKind::Typed,
                autocorrect: false,
            }]
        };
        let known = self.is_known(&typed);
        if !known && looks_literal(&typed) {
            return literal_only(0.0);
        }
        let taps = prepare(input, self.layout.as_ref(), &self.fallbacks, p);
        if taps.is_empty() || taps.len() > crate::dict::MAX_KEY {
            return literal_only(0.0);
        }
        let cx = self.ctx(context);
        // accents chosen on purpose (long-press, or no key geometry to tell)
        let deliberate: Vec<char> = input
            .taps()
            .iter()
            .map(|t| (t.ch.to_lowercase().next().unwrap_or(t.ch), t.pos))
            .filter(|&(c, pos)| {
                accented(c)
                    && (pos.is_none() || !self.layout.as_ref().is_some_and(|l| l.has_char(c)))
            })
            .map(|(c, _)| c)
            .collect();
        let mut raws: Vec<Raw> = Vec::with_capacity(64);
        let k = 12;

        // likeliest language first: its best word bounds the search in the others
        let mut order: Vec<usize> = (0..self.langs.len()).collect();
        order.sort_by(|&a, &b| cx.weights[b].total_cmp(&cx.weights[a]));
        let mut best_total = f32::INFINITY;
        for li in order {
            let d = &self.langs[li];
            let bias = -cx.weights[li].max(1e-3).ln();
            let costs = Costs::new(d, &taps, p);
            let hits = search::search(d, &costs, p, k, completions, best_total - bias);
            if let Some(h) = hits.first() {
                best_total = best_total.min(h.total + bias);
            }
            for h in hits {
                raws.push(Raw {
                    word: d.word(h.id).to_string(),
                    spatial: h.spatial,
                    full: h.full,
                    completion: h.completion,
                    shortcut: false,
                });
            }
            // likely next words, scored directly (the trie search ranks by frequency alone)
            if let Some(prev) = cx.prev_ids[li] {
                let mut syms = Vec::new();
                let tri = cx.prev2_ids[li].map_or(&[][..], |p2| d.nexts2(p2, prev));
                for &(id, _) in tri.iter().chain(d.nexts(prev).iter().take(24)) {
                    if d.is_suggestible(id) && d.key_syms(d.word(id), &mut syms) {
                        self.push_scored(&mut raws, d.word(id), &syms, &costs, completions);
                    }
                }
            }
            // whitelisted shortcuts of the typed word (`im` → `I'm`, `alot` → `a lot`)
            for id in d.same_key(&typed) {
                let Some(target) = d.shortcut(id) else {
                    continue;
                };
                let src = d.word(id);
                let matches =
                    same_word_typed(&typed, src) || typed.to_lowercase() == src.to_lowercase();
                let safe = d.flags[id as usize] & F_NOT_A_WORD != 0 || fold(target) == fold(src);
                if matches && safe {
                    raws.push(Raw {
                        word: target.to_string(),
                        spatial: 0.0,
                        full: 0.0,
                        completion: false,
                        shortcut: true,
                    });
                }
            }
        }

        // the user's own words
        if !self.user_dict.is_empty() {
            let costs = Costs::new(&self.user_dict, &taps, p);
            for h in search::search(&self.user_dict, &costs, p, 8, completions, f32::INFINITY) {
                let w = self.user_dict.word(h.id);
                raws.push(Raw {
                    word: w.to_string(),
                    spatial: h.spatial,
                    full: h.full,
                    completion: h.completion,
                    shortcut: false,
                });
            }
            let mut syms = Vec::new();
            for w in self
                .user
                .followers(cx.prev2.as_deref(), cx.prev.as_deref(), 12)
            {
                if self.user.is_known(&w) && self.user_dict.key_syms(&w, &mut syms) {
                    self.push_scored(&mut raws, &w, &syms, &costs, completions);
                }
            }
        }

        // a missed space: "ofthe" → "of the"
        if !known
            && completions
            && taps.len() >= 5
            && let Some(r) = self.split_candidate(&typed, &cx)
        {
            raws.push(r);
        }

        // merge duplicates
        raws.sort_by(|a, b| a.word.cmp(&b.word).then(a.spatial.total_cmp(&b.spatial)));
        raws.dedup_by(|b, a| {
            if a.word == b.word {
                a.full = a.full.min(b.full);
                a.shortcut |= b.shortcut;
                true
            } else {
                false
            }
        });

        let literal_cost = p.lm_weight * p.oov_cost;
        let n_letters = typed.chars().filter(|c| c.is_alphabetic()).count();
        let mut scored: Vec<(f32, f32, Raw)> = Vec::with_capacity(raws.len());
        for r in raws {
            if self.blocked(&r.word) {
                continue;
            }
            let lm = if r.word.contains(' ') {
                r.word.split(' ').map(|w| self.lm_cost(w, &cx)).sum::<f32>()
            } else {
                self.lm_cost(&r.word, &cx)
            };
            let pen = surface_penalty(&typed, &deliberate, &r.word);
            let exact = if r.full == 0.0 && same_word_typed(&typed, &r.word) {
                p.exact_bonus
            } else {
                0.0
            };
            let total = r.spatial + p.lm_weight * lm + pen - exact;
            let ac = r.full + p.lm_weight * lm + pen;
            scored.push((total, ac, r));
        }
        scored.sort_by(|a, b| a.0.total_cmp(&b.0));

        // autocorrect decision
        let mut ac_index = None;
        if field.autocorrects() && !known && !looks_literal(&typed) {
            let max_ac = (p.autocorrect_spatial_per_tap * taps.len() as f32).max(2.2);
            let best = scored
                .iter()
                .enumerate()
                .filter(|(_, (_, _, r))| !r.completion || r.full.is_finite())
                .min_by(|a, b| (a.1).1.total_cmp(&(b.1).1));
            if let Some((i, (_, ac, r))) = best {
                let same_key = fold(&r.word) == fold(&typed);
                let margin = match n_letters {
                    0..=1 => f32::INFINITY,
                    2 => p.short_margin[0],
                    3 => p.short_margin[1],
                    4 => p.short_margin[2],
                    _ => 0.0,
                };
                let ok = !self.user.is_reverted(&typed, &r.word)
                    && (r.full <= max_ac || r.shortcut)
                    && if same_key || r.shortcut {
                        *ac < literal_cost
                    } else {
                        *ac + margin < literal_cost
                    };
                if ok {
                    ac_index = Some(i);
                }
            }
        }

        // a typo that is itself a word ("love out house"): only with context, see `real_word`
        let mut real = None;
        if ac_index.is_none() && field.autocorrects() && known && completions && n_letters >= 3 {
            real = self.real_word(&typed, &cx);
        }
        let mut out: Vec<Candidate> = Vec::with_capacity(p.max_candidates + 1);
        if let Some((w, lm, margin, last)) = real {
            scored.retain(|(_, _, r)| r.word != w);
            out.push(Candidate {
                word: apply_case(pattern, &w),
                score: -(p.lm_weight * lm),
                kind: CandidateKind::Correction,
                // (only the last letter: an inflection more often than a typo, "compressi" /
                // "compresso"; offered, not put in)
                autocorrect: margin >= REAL_WORD_AUTO && !last,
            });
        }
        if let Some(i) = ac_index {
            let (total, _, r) = scored.remove(i);
            out.push(Candidate {
                word: apply_case(pattern, &r.word),
                score: -total,
                kind: if r.completion {
                    CandidateKind::Completion
                } else {
                    CandidateKind::Correction
                },
                autocorrect: true,
            });
        }
        let mut have_typed = false;
        for (total, _, r) in scored {
            if out.len() >= p.max_candidates {
                break;
            }
            let word = apply_case(pattern, &r.word);
            if out.iter().any(|c| c.word == word) {
                continue;
            }
            let is_typed = word == typed || same_word_typed(&typed, &r.word);
            have_typed |= is_typed;
            let kind = if is_typed {
                CandidateKind::Typed
            } else if r.completion {
                CandidateKind::Completion
            } else {
                CandidateKind::Correction
            };
            out.push(Candidate {
                word: if is_typed { typed.clone() } else { word },
                score: -total,
                kind,
                autocorrect: false,
            });
        }
        if !have_typed && !out.iter().any(|c| c.word == typed) {
            out.push(Candidate {
                word: typed.clone(),
                score: -literal_cost,
                kind: CandidateKind::Typed,
                autocorrect: false,
            });
        }
        out
    }

    fn push_scored(
        &self,
        raws: &mut Vec<Raw>,
        word: &str,
        syms: &[u8],
        costs: &Costs,
        completions: bool,
    ) {
        let (spatial, full, completion) = score_syms(syms, costs, &self.params);
        if completion && !completions {
            if full <= search::max_spatial(costs.n, &self.params) {
                raws.push(Raw {
                    word: word.to_string(),
                    spatial: full,
                    full,
                    completion: false,
                    shortcut: false,
                });
            }
            return;
        }
        if spatial <= search::max_spatial(costs.n, &self.params) {
            raws.push(Raw {
                word: word.to_string(),
                spatial,
                full,
                completion,
                shortcut: false,
            });
        }
    }

    /// Whether the static model has `word` among the words seen after the context
    fn follows(&self, word: &str, cx: &Ctx) -> bool {
        self.langs.iter().enumerate().any(|(li, d)| {
            let Some(id) = d.lookup(word) else { return false };
            let Some(prev) = cx.prev_ids[li] else { return false };
            let tri = cx.prev2_ids[li].map_or(&[][..], |p2| d.nexts2(p2, prev));
            d.nexts(prev).iter().chain(tri).any(|e| e.0 == id)
        })
    }

    /// A word one adjacent key away from `typed` (itself a word) that the context wants instead:
    /// a known follower of the previous word where `typed` isn't, `REAL_WORD_MARGIN` likelier, and
    /// never a pair the user has undone or a word the user has written there themselves.
    fn real_word(&self, typed: &str, cx: &Ctx) -> Option<(String, f32, f32, bool)> {
        // (acronyms and names with inner capitals are meant as typed: "HDR", "JACK")
        if cx.prev_ids.iter().all(Option::is_none)
            || typed.chars().any(|c| !c.is_alphabetic())
            || typed.chars().skip(1).any(char::is_uppercase)
        {
            return None;
        }
        let lower = typed.to_lowercase();
        // (a word the user writes is meant: "bug" for a programmer)
        if self.follows(&lower, cx)
            || self.user.is_known(&lower)
            || self.user.prob(cx.prev2.as_deref(), cx.prev.as_deref(), &lower) > 0.0
        {
            return None;
        }
        let layout = self.layout.as_ref().or(self.fallbacks.first())?;
        let typed_lm = self.lm_cost(&lower, cx);
        let chars: Vec<char> = lower.chars().collect();
        let mut best: Option<(f32, String, bool)> = None;
        for (i, &c) in chars.iter().enumerate() {
            for n in layout.neighbours(c) {
                let mut v = chars.clone();
                v[i] = n;
                let w: String = v.into_iter().collect();
                if !self.langs.iter().any(|d| d.lookup(&w).is_some_and(|id| d.is_suggestible(id))) || !self.follows(&w, cx) {
                    continue;
                }
                if self.blocked(&w) || self.user.is_reverted(typed, &w) {
                    continue;
                }
                let lm = self.lm_cost(&w, cx);
                if lm + REAL_WORD_MARGIN <= typed_lm && best.as_ref().is_none_or(|b| lm < b.0) {
                    best = Some((lm, w, i + 1 == chars.len()));
                }
            }
        }
        best.map(|(lm, w, last)| (w, lm, typed_lm - lm, last))
    }

    fn split_candidate(&self, typed: &str, cx: &Ctx) -> Option<Raw> {
        let chars: Vec<(usize, char)> = typed.char_indices().collect();
        let mut best: Option<(f32, String)> = None;
        for &(i, _) in chars.iter().skip(1) {
            let (a, b) = typed.split_at(i);
            let short_ok = |w: &str| w.chars().count() >= 2 || matches!(w, "a" | "I" | "i");
            if !short_ok(a) || !short_ok(b) {
                continue;
            }
            // both parts common words of one language
            let common = |d: &Dictionary, w: &str| {
                d.lookup_ci(w)
                    .is_some_and(|id| d.is_suggestible(id) && d.unigram(id) <= SPLIT_MAX_COST)
            };
            if !self.langs.iter().any(|d| common(d, a) && common(d, b)) {
                continue;
            }
            let a = self.canonical_case(a);
            let b = self.canonical_case(b);
            let cost = self.lm_cost(&a, cx) + self.lm_cost(&b, cx);
            if best.as_ref().is_none_or(|x| cost < x.0) {
                best = Some((cost, format!("{a} {b}")));
            }
        }
        best.map(|(_, w)| Raw {
            word: w,
            spatial: self.params.split,
            full: self.params.split,
            completion: false,
            shortcut: false,
        })
    }

    /// The dictionary spelling of a typed word when only case differs ("i" → "I").
    fn canonical_case(&self, w: &str) -> String {
        for d in &self.langs {
            if let Some(id) = d.lookup_ci(w) {
                return d.word(id).to_string();
            }
        }
        w.to_string()
    }

    /// Up to three likely next words after `context` (nothing typed yet).
    /// Capitalised when `context.sentence_start` is set.
    pub fn predict_next(&self, context: &Context, field: Field) -> Vec<Candidate> {
        if !field.suggests() {
            return Vec::new();
        }
        let cx = self.ctx(context);
        let mut words: Vec<String> =
            self.user
                .followers(cx.prev2.as_deref(), cx.prev.as_deref(), 8);
        for (li, d) in self.langs.iter().enumerate() {
            let prev = match (cx.prev_ids[li], &context.prev) {
                (Some(p), _) => p,
                (None, None) => START,
                (None, Some(_)) => continue, // the previous word is not in this language
            };
            let tri = cx.prev2_ids[li].map_or(&[][..], |p2| d.nexts2(p2, prev));
            for &(id, _) in tri.iter().chain(d.nexts(prev).iter().take(12)) {
                if d.is_suggestible(id) {
                    words.push(d.word(id).to_string());
                }
            }
        }
        words.sort();
        words.dedup();
        let mut scored: Vec<(f32, String)> = words
            .into_iter()
            .filter(|w| !self.blocked(w) && !looks_literal(w))
            .map(|w| (self.lm_cost(&w, &cx), w))
            .collect();
        scored.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut out: Vec<Candidate> = Vec::with_capacity(3);
        for (cost, w) in scored {
            let word = if context.sentence_start {
                capitalize(&w)
            } else {
                w
            };
            if out.iter().any(|c| c.word == word) {
                continue;
            }
            out.push(Candidate {
                word,
                score: -cost,
                kind: CandidateKind::Prediction,
                autocorrect: false,
            });
            if out.len() == 3 {
                break;
            }
        }
        out
    }

    /// Decodes a glide gesture (touch points in layout coordinates, in order)
    /// into candidates, best first; the first is marked `autocorrect` (commit it).
    /// Needs a layout ([`Engine::set_layout`]); returns nothing without one.
    pub fn decode_gesture(&self, points: &[(f32, f32)], context: &Context) -> Vec<Candidate> {
        let Some(layout) = &self.layout else {
            return Vec::new();
        };
        let cx = self.ctx(context);
        let mut found: Vec<(f32, String)> = Vec::new();
        for d in self.langs.iter() {
            for (geo, id) in crate::gesture::decode(d, layout, points, 12) {
                found.push((geo, d.word(id).to_string()));
            }
        }
        for (w, _) in self.user.known_words() {
            if let Some(geo) = crate::gesture::score_word(layout, points, w) {
                found.push((geo, w.to_string()));
            }
        }
        let mut scored: Vec<(f32, String)> = found
            .into_iter()
            .filter(|(_, w)| !self.blocked(w))
            .map(|(geo, w)| (geo + self.params.lm_weight * self.lm_cost(&w, &cx), w))
            .collect();
        scored.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        let mut out: Vec<Candidate> = Vec::new();
        for (cost, w) in scored {
            let word = if context.sentence_start {
                capitalize(&w)
            } else {
                w
            };
            if out.iter().any(|c| c.word == word) {
                continue;
            }
            let first = out.is_empty();
            out.push(Candidate {
                word,
                score: -cost,
                kind: CandidateKind::Gesture,
                autocorrect: first,
            });
            if out.len() == self.params.max_candidates {
                break;
            }
        }
        out
    }

    /// The form of a committed word to remember: a capital only added for the
    /// sentence start (or caps lock) is dropped when the lower-case word exists.
    fn canonical(&self, word: &str) -> String {
        if case_pattern(word) == CasePattern::AsDictionary {
            return word.to_string();
        }
        let lw = word.to_lowercase();
        let lower_known = self
            .langs
            .iter()
            .any(|d| d.lookup(&lw).is_some_and(|id| d.is_word(id)))
            || self.user.is_known(&lw);
        let exact_known = self
            .langs
            .iter()
            .any(|d| d.lookup(word).is_some_and(|id| d.is_word(id)));
        if lower_known && !exact_known {
            return lw;
        }
        if case_pattern(word) == CasePattern::Upper {
            // caps lock: keep the dictionary spelling when there is one
            if let Some(w) = self
                .langs
                .iter()
                .find_map(|d| d.lookup_ci(word).map(|id| d.word(id).to_string()))
            {
                return w;
            }
        }
        word.to_string()
    }

    /// Learns a committed word (typed, accepted suggestion or autocorrection)
    /// with its context. Call for every word committed in fields that
    /// [`Field::learns`]; never in password fields.
    pub fn learn_commit(&mut self, context: &Context, word: &str) {
        let word = word.trim_matches(|c: char| !crate::context::is_word_char(c));
        if word.is_empty() || word.chars().count() > crate::dict::MAX_KEY || looks_literal(word) {
            return;
        }
        let w = self.canonical(word);
        let prev = context.prev.as_deref().map(str::to_lowercase);
        let prev2 = context.prev2.as_deref().map(str::to_lowercase);
        // language usage, for ranking across active languages
        if self.langs.len() > 1 {
            for c in self.user.lang_counts.values_mut() {
                *c *= 0.995;
            }
            for d in &self.langs {
                if d.is_valid(word) {
                    *self
                        .user
                        .lang_counts
                        .entry(d.locale().to_string())
                        .or_default() += 1.0;
                }
            }
        }
        let in_dict = self.langs.iter().any(|d| d.is_valid(&w));
        if self.user.commit(prev2.as_deref(), prev.as_deref(), &w) && !in_dict {
            self.rebuild_user_dict();
        }
    }

    /// Words that are right though no dictionary has them (contacts' names): known (never
    /// autocorrected) and suggested, but not learned or saved; each call replaces the last set
    pub fn set_extra_words(&mut self, words: impl IntoIterator<Item = String>) {
        self.extra = words
            .into_iter()
            .map(|w| w.trim().to_owned())
            .filter(|w| w.chars().count() >= 2 && w.chars().count() <= crate::dict::MAX_KEY && w.chars().all(char::is_alphabetic))
            .filter(|w| !self.langs.iter().any(|d| d.is_valid(w)))
            .map(|w| w.to_lowercase())
            .collect();
        self.rebuild_user_dict();
    }

    /// Adds a word to the user's dictionary right away (e.g. "add to dictionary").
    pub fn learn_word(&mut self, word: &str) {
        let word = word.trim();
        if word.is_empty() || word.chars().count() > crate::dict::MAX_KEY {
            return;
        }
        self.user.add_explicit(word);
        self.rebuild_user_dict();
    }

    /// The user undid an autocorrection (backspace right after it): `typed`
    /// stays and becomes a known word, and `typed` is never corrected to
    /// `correction` again.
    pub fn reverted(&mut self, typed: &str, correction: &str) {
        self.user.add_reverted(typed, correction);
        self.learn_word(typed);
    }

    /// Never suggest `word` again (e.g. "remove suggestion").
    pub fn block(&mut self, word: &str) {
        self.user.block(word);
        self.rebuild_user_dict();
    }

    /// Removes everything learned about `word` (history, block, reverts).
    pub fn forget(&mut self, word: &str) {
        self.user.forget(word);
        self.rebuild_user_dict();
    }

    /// Clears the whole user model.
    pub fn clear_user_model(&mut self) {
        self.user = UserModel::default();
        self.rebuild_user_dict();
    }

    /// Loads the user model from `path`. A missing or damaged file leaves an
    /// empty model and returns `false`.
    pub fn load_user_model(&mut self, path: &Path) -> bool {
        let m = std::fs::read(path)
            .ok()
            .and_then(|d| UserModel::from_bytes(&d));
        let ok = m.is_some();
        self.user = m.unwrap_or_default();
        self.rebuild_user_dict();
        ok
    }

    /// Saves the user model to `path` atomically (parent directories are created).
    pub fn save_user_model(&self, path: &Path) -> std::io::Result<()> {
        self.user.save(path)
    }

    /// Approximate heap memory of dictionaries and user model, in bytes.
    pub fn memory_bytes(&self) -> usize {
        self.langs.iter().map(|d| d.memory_bytes()).sum::<usize>()
            + self.user_dict.memory_bytes()
            + self.user.words.len() * 64
    }

    fn rebuild_user_dict(&mut self) {
        let mut b = DictionaryBuilder::new("user");
        for (w, eff) in self.user.known_words() {
            b.add_word(w, (12.0 - (1.0 + eff).ln()).max(1.0), WordFlags::default());
        }
        // (names: capitalised, a middling frequency)
        for w in &self.extra {
            if !self.user.is_known(w) {
                b.add_word(&crate::fold::capitalize(w), 9.0, WordFlags::default());
            }
        }
        self.user_dict = b.build();
    }
}

fn accented(c: char) -> bool {
    !c.is_ascii() && c.is_alphabetic() && fold_char(c) != Folded::One(c)
}

/// Small costs for spelling differences the touch model does not see:
/// accents chosen on purpose must be kept, accents not typed are a slight
/// preference, a typed apostrophe should stay, capitals not typed cost a little.
fn surface_penalty(typed: &str, deliberate: &[char], word: &str) -> f32 {
    let mut pen = 0.0;
    let tl = typed.to_lowercase();
    let wl = word.to_lowercase();
    for &c in deliberate {
        if !wl.contains(c) {
            pen += 3.0;
        }
    }
    for c in wl.chars().filter(|&c| accented(c)) {
        if !tl.contains(c) {
            pen += 0.3;
        }
    }
    let apos = |s: &str| s.contains(['\'', '\u{2019}']);
    if apos(typed) && !apos(word) {
        pen += 1.5;
    }
    if case_pattern(typed) == CasePattern::AsDictionary && word.chars().any(char::is_uppercase) {
        pen += 0.4;
    }
    pen
}
