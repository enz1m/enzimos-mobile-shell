//! The keyboard's view of the word being typed: the letters since the last space or punctuation
//! (with where each tap landed, for the prediction's touch model), the words before it, and the
//! last autocorrection (Backspace right after takes it back). It follows the app's text when the
//! app reports it (text-input's surrounding text), so a cursor moved by a tap starts afresh.

/// A letter, digit or the joints inside a word (don't, e-mail)
pub(crate) fn word_char(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '\'' | '’' | '-')
}

/// The word right before the cursor, and the words before it (at most two, oldest first)
pub(crate) fn split_before(before: &str) -> (String, Vec<String>) {
    let word_start = before
        .char_indices()
        .rev()
        .take_while(|(_, c)| word_char(*c))
        .last()
        .map(|(i, _)| i)
        .unwrap_or(before.len());
    let word = before[word_start..].to_owned();
    let rest = &before[..word_start];
    // only words of the same sentence are context
    let sentence = rest.rsplit(['.', '!', '?', '\n']).next().unwrap_or("");
    let mut prev: Vec<String> = sentence
        .split(|c: char| !word_char(c))
        .filter(|w| !w.is_empty())
        .map(str::to_owned)
        .collect();
    let keep = prev.len().saturating_sub(2);
    prev.drain(..keep);
    (word, prev)
}

/// A sentence starts at the cursor: nothing before it, or a full stop / ! / ? / new line and a space
pub(crate) fn sentence_start(before: &str) -> bool {
    let t = before.trim_end_matches([' ', '\u{a0}']);
    if t.is_empty() {
        return true;
    }
    if before.ends_with('\n') {
        return true;
    }
    t.len() < before.len() && t.ends_with(['.', '!', '?'])
}

/// The last autocorrection, until anything else is typed
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Correction {
    /// What was typed
    pub typed: String,
    /// What it became
    pub corrected: String,
    /// The separator typed after it (a space, a comma …)
    pub sep: String,
}

#[derive(Debug, Default)]
pub(crate) struct Composer {
    /// The word being typed, as typed (case kept)
    pub word: String,
    /// Where each of its letters was tapped (keyboard coordinates), None when unknown (synced
    /// from the app, an accent picked from a held key)
    pub taps: Vec<Option<(f32, f32)>>,
    /// The words before it in the sentence (at most two, oldest first)
    pub prev: Vec<String>,
    /// The last autocorrection, revertible by the next Backspace
    pub correction: Option<Correction>,
    /// A suggestion was picked and a space added after it: punctuation typed next takes that
    /// space's place ("word, ")
    pub auto_space: bool,
}

/// What a Backspace does
#[derive(Debug, PartialEq)]
pub(crate) enum Back {
    /// An ordinary delete
    Delete,
    /// Undo the autocorrection: replace `delete` characters before the cursor with `text`
    Revert { delete: u32, text: String, typed: String },
}

impl Composer {
    /// The app's text before the cursor changed: follow it, unless it only lags behind the
    /// letters typed here (the app reports a moment later)
    pub fn sync(&mut self, before: &str) {
        let (word, prev) = split_before(before);
        if word == self.word {
            self.prev = prev;
            return;
        }
        // (the app is a key or two behind: what it has is the start of what was typed)
        if !word.is_empty() && self.word.starts_with(&word) {
            return;
        }
        if word.is_empty() && !self.word.is_empty() && !before.ends_with(|c: char| !word_char(c)) {
            return;
        }
        self.word = word;
        self.taps = vec![None; self.word.chars().count()];
        self.prev = prev;
        self.correction = None;
        self.auto_space = false;
    }

    /// A letter typed (a word character)
    pub fn letter(&mut self, s: &str, at: Option<(f32, f32)>) {
        self.word.push_str(s);
        for _ in s.chars() {
            self.taps.push(at);
        }
        self.correction = None;
        self.auto_space = false;
    }

    /// The word ended (a space or punctuation typed): it becomes context
    pub fn end_word(&mut self, committed: &str) {
        if !committed.is_empty() {
            self.prev.push(committed.to_owned());
            let keep = self.prev.len().saturating_sub(2);
            self.prev.drain(..keep);
        }
        self.word.clear();
        self.taps.clear();
    }

    /// The sentence ended (. ! ? or a new line): no context into the next one
    pub fn end_sentence(&mut self) {
        self.prev.clear();
        self.word.clear();
        self.taps.clear();
    }

    pub fn backspace(&mut self) -> Back {
        self.auto_space = false;
        if let Some(c) = self.correction.take()
            && self.word.is_empty()
        {
            // the corrected word and its separator go back to what was typed (no separator: the
            // word can be continued)
            let delete = (c.corrected.chars().count() + c.sep.chars().count()) as u32;
            self.word = c.typed.clone();
            self.taps = vec![None; self.word.chars().count()];
            self.prev.pop();
            return Back::Revert { delete, text: c.typed.clone(), typed: c.typed };
        }
        if self.word.pop().is_some() {
            self.taps.pop();
        }
        Back::Delete
    }

    /// Anything else (cursor keys, a tap in the app): start afresh
    pub fn reset(&mut self) {
        *self = Composer::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_the_word_and_its_context() {
        assert_eq!(split_before("Hello there my fri"), ("fri".to_owned(), vec!["there".to_owned(), "my".to_owned()]));
        assert_eq!(split_before("It's done. I don't"), ("don't".to_owned(), vec!["I".to_owned()]));
        assert_eq!(split_before("see you "), (String::new(), vec!["see".to_owned(), "you".to_owned()]));
        assert_eq!(split_before(""), (String::new(), vec![]));
    }

    #[test]
    fn sentences_start_after_a_stop() {
        assert!(sentence_start(""));
        assert!(sentence_start("Done. "));
        assert!(sentence_start("Really?  "));
        assert!(sentence_start("line\n"));
        assert!(!sentence_start("Done."));
        assert!(!sentence_start("and "));
        assert!(!sentence_start("e.g"));
    }

    #[test]
    fn follows_the_app_but_not_its_lag() {
        let mut c = Composer::default();
        c.letter("h", Some((1.0, 1.0)));
        c.letter("e", Some((2.0, 1.0)));
        c.sync("h");
        assert_eq!(c.word, "he");
        assert_eq!(c.taps.len(), 2);
        c.sync("she");
        assert_eq!(c.word, "she");
        assert!(c.taps.iter().all(Option::is_none));
    }

    #[test]
    fn backspace_reverts_an_autocorrection() {
        let mut c = Composer::default();
        c.letter("teh", None);
        c.correction = Some(Correction { typed: "teh".into(), corrected: "the".into(), sep: " ".into() });
        c.end_word("the");
        assert_eq!(c.backspace(), Back::Revert { delete: 4, text: "teh".into(), typed: "teh".into() });
        assert_eq!(c.word, "teh");
        assert_eq!(c.backspace(), Back::Delete);
        assert_eq!(c.word, "te");
    }
}
