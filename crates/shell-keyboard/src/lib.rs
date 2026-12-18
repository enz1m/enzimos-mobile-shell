//! Text prediction for the enzUI on-screen keyboard.
//!
//! The [`Engine`] holds the active language dictionaries and the user model and
//! answers the keyboard's questions:
//!
//! - [`Engine::suggest`]: candidates for the word being typed (completions,
//!   corrections from the touch model, the typed word itself) and whether to
//!   autocorrect on space or punctuation;
//! - [`Engine::predict_next`]: the next word after a space;
//! - [`Engine::corrections`]: spell-check style alternatives for an existing word;
//! - [`Engine::decode_gesture`]: glide typing;
//! - learning: [`Engine::learn_commit`], [`Engine::learn_word`],
//!   [`Engine::reverted`], [`Engine::block`], [`Engine::forget`], saved with
//!   [`Engine::save_user_model`].
//!
//! Costs throughout are negative natural-log probabilities: lower is more likely.
//! The engine is `Send + Sync` and keeps no global state.

mod bytes;
mod context;
mod dict;
mod engine;
mod fold;
mod gesture;
mod layout;
mod search;
mod user;

pub use context::{Context, is_word_char, looks_literal};
pub use dict::{DictError, Dictionary, DictionaryBuilder, WordFlags};
pub use engine::Engine;
pub use fold::{capitalize, fold};
pub use gesture::ideal_path;
pub use layout::{DEFAULT_SIGMA, Input, Key, Layout, Rect, Tap};

/// Where a candidate comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CandidateKind {
    /// The literal typed text (or a dictionary word equal to it).
    Typed,
    /// A longer word starting like the typed text.
    Completion,
    /// A different word the touches probably meant.
    Correction,
    /// A next-word prediction (nothing typed yet).
    Prediction,
    /// A glide-typing result.
    Gesture,
}

/// One suggestion.
#[derive(Clone, Debug, PartialEq)]
pub struct Candidate {
    /// The text to commit, with the typed capitalisation applied.
    pub word: String,
    /// Log-probability-like score (higher is better), comparable within one result
    /// list. The list order is the ranking.
    pub score: f32,
    /// Where it comes from.
    pub kind: CandidateKind,
    /// Commit this instead of the typed text when the user types space or punctuation.
    /// At most one candidate per list has it, and it is then the first.
    pub autocorrect: bool,
}

/// The purpose of the focused text field.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Field {
    /// Ordinary text: suggestions and autocorrection.
    #[default]
    Normal,
    /// Person or place names: suggestions, no autocorrection.
    Name,
    /// E-mail addresses: no suggestions.
    Email,
    /// URLs: no suggestions.
    Url,
    /// Terminals and code: suggestions, no autocorrection.
    Terminal,
    /// Numbers: no suggestions.
    Number,
    /// Passwords: no suggestions (and the caller should not learn).
    Password,
}

impl Field {
    /// Whether suggestions are shown in this field.
    pub fn suggests(self) -> bool {
        matches!(self, Field::Normal | Field::Name | Field::Terminal)
    }

    /// Whether autocorrection may happen in this field.
    pub fn autocorrects(self) -> bool {
        matches!(self, Field::Normal)
    }

    /// Whether committed words should be learned (passwords never; e-mail/URL tokens are not words).
    pub fn learns(self) -> bool {
        matches!(self, Field::Normal | Field::Name)
    }
}

/// Tuning knobs. All costs are in nats (-ln p). The defaults are tuned on the
/// bundled quality tests; change them only with those tests at hand.
#[derive(Clone, Debug, PartialEq)]
pub struct Params {
    /// Highest cost of a substitution (tap far from the letter's key).
    pub sub_max: f32,
    /// Factor on substitution costs for taps without a touch point (assumed at the key centre).
    pub centre_scale: f32,
    /// An extra tap.
    pub ins: f32,
    /// An extra tap on a key next to the one typed before or after it.
    pub ins_near: f32,
    /// An extra tap before the first letter.
    pub ins_start: f32,
    /// An extra tap repeating the previous letter ("helllo").
    pub ins_dup: f32,
    /// A letter not typed.
    pub omit: f32,
    /// One letter of a double letter not typed ("leter").
    pub omit_dup: f32,
    /// Two letters swapped.
    pub trans: f32,
    /// Base cost of offering a longer word than typed.
    pub completion: f32,
    /// Spatial cost limit: base + per tap, capped.
    pub max_spatial_base: f32,
    /// See `max_spatial_base`.
    pub max_spatial_per_tap: f32,
    /// See `max_spatial_base`.
    pub max_spatial_cap: f32,
    /// Extra spatial budget of a word prefix over `max_spatial_base + per tap × length`
    /// (errors may not crowd the start of a word).
    pub prefix_slack: f32,
    /// Words costing this much more than the best one found are not considered.
    pub beam: f32,
    /// Spatial limit of the quick first search pass that seeds pruning.
    pub first_pass_max: f32,
    /// Weight of the language model against the touch model.
    pub lm_weight: f32,
    /// Language-model cost of a word in no dictionary.
    pub oov_cost: f32,
    /// Extra cost a correction must beat for 2-, 3- and 4-letter words
    /// (single letters are only fixed in case or by shortcuts: "i" → "I").
    pub short_margin: [f32; 3],
    /// Highest spatial cost of an autocorrection per typed letter.
    pub autocorrect_spatial_per_tap: f32,
    /// Cost of splitting a typed run into two words ("ofthe" → "of the").
    pub split: f32,
    /// Ranking bonus of a known word typed exactly (users mostly type what they mean).
    pub exact_bonus: f32,
    /// Candidates returned by `suggest` (besides the typed word).
    pub max_candidates: usize,
}

impl Default for Params {
    fn default() -> Self {
        Self {
            sub_max: 9.0,
            centre_scale: 2.0,
            ins: 7.0,
            ins_near: 4.0,
            ins_start: 6.5,
            ins_dup: 1.5,
            omit: 4.0,
            omit_dup: 1.2,
            trans: 2.5,
            completion: 1.2,
            max_spatial_base: 3.0,
            max_spatial_per_tap: 1.6,
            max_spatial_cap: 12.0,
            first_pass_max: 3.0,
            beam: 5.0,
            prefix_slack: 1.0,
            lm_weight: 1.0,
            oov_cost: 16.0,
            short_margin: [4.0, 3.0, 1.5],
            autocorrect_spatial_per_tap: 1.6,
            split: 5.0,
            exact_bonus: 1.0,
            max_candidates: 5,
        }
    }
}

/// Arranges a result list for a three-slot strip: `[left, middle, right]`.
///
/// The middle slot holds the best candidate (the autocorrection, if any).
/// When the typed word is not the best it goes left, so it can always be kept.
pub fn strip(cands: &[Candidate]) -> [Option<&Candidate>; 3] {
    let Some(best) = cands.first() else {
        return [None, None, None];
    };
    let typed = cands
        .iter()
        .skip(1)
        .find(|c| c.kind == CandidateKind::Typed);
    let mut others = cands
        .iter()
        .skip(1)
        .filter(|c| c.kind != CandidateKind::Typed);
    match typed {
        Some(t) => [Some(t), Some(best), others.next()],
        None => [others.next(), Some(best), others.next()],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn engine_is_send_sync<T: Send + Sync>() {}

    #[test]
    fn send_sync() {
        engine_is_send_sync::<Engine>();
        engine_is_send_sync::<Dictionary>();
    }

    #[test]
    fn strip_layout() {
        let c = |w: &str, kind, ac| Candidate {
            word: w.into(),
            score: 0.0,
            kind,
            autocorrect: ac,
        };
        let v = vec![
            c("the", CandidateKind::Correction, true),
            c("tea", CandidateKind::Correction, false),
            c("teh", CandidateKind::Typed, false),
        ];
        let s = strip(&v);
        assert_eq!(
            s.map(|c| c.map(|c| c.word.as_str())),
            [Some("teh"), Some("the"), Some("tea")]
        );
        let v = vec![
            c("hello", CandidateKind::Typed, false),
            c("help", CandidateKind::Completion, false),
        ];
        assert_eq!(
            strip(&v).map(|c| c.map(|c| c.word.as_str())),
            [Some("help"), Some("hello"), None]
        );
    }
}
