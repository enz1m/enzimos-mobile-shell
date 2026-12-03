//! Text around the cursor: previous words, sentence starts, the word being typed.

/// What comes before the word being typed: the two previous words and
/// whether a new sentence starts here.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Context {
    /// The word right before, if in the same sentence.
    pub prev: Option<String>,
    /// The word before `prev`, if in the same sentence.
    pub prev2: Option<String>,
    /// A sentence starts at the cursor (start of text, or after `.`, `!`, `?`, newline).
    /// Predictions are capitalised when set.
    pub sentence_start: bool,
}

/// Whether `c` can be part of a word.
pub fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '\'' | '\u{2019}' | '-' | '\u{00ad}') || is_combining(c)
}

fn is_combining(c: char) -> bool {
    matches!(c, '\u{0300}'..='\u{036f}' | '\u{0591}'..='\u{05c7}')
}

impl Context {
    /// No previous words, at a sentence start.
    pub fn start() -> Self {
        Self {
            prev: None,
            prev2: None,
            sentence_start: true,
        }
    }

    /// A context with the given previous word(s), mid-sentence.
    pub fn after(prev: &str) -> Self {
        Self::from_text(prev)
    }

    /// The context from the text before the cursor, which must not include
    /// the word being typed (see [`Context::split`]).
    pub fn from_text(before: &str) -> Self {
        let mut words: Vec<&str> = Vec::with_capacity(2);
        let mut sentence_start = false;
        let mut end = before.len();
        let mut boundary = false;
        // walk back over separators and words
        let mut it = before.char_indices().rev().peekable();
        while let Some(&(i, c)) = it.peek() {
            if is_word_char(c) {
                // read a word ending at `end`
                let mut start = i;
                while let Some(&(j, c)) = it.peek() {
                    if is_word_char(c) {
                        start = j;
                        it.next();
                    } else {
                        break;
                    }
                }
                let w = before[start..end].trim_matches(|c| matches!(c, '\'' | '\u{2019}' | '-'));
                if !w.is_empty() {
                    if boundary {
                        break;
                    }
                    words.push(w);
                    if words.len() == 2 {
                        break;
                    }
                }
                end = start;
            } else {
                if matches!(c, '.' | '!' | '?' | '\n' | '\u{2029}' | '¿' | '¡' | '…') {
                    if words.is_empty() {
                        sentence_start = true;
                    }
                    boundary = true;
                }
                it.next();
                end = i;
            }
        }
        if words.is_empty() && !boundary {
            sentence_start = true; // start of text
        }
        let mut words = words.into_iter().map(str::to_string);
        let prev = words.next();
        let prev2 = words.next();
        Self {
            prev,
            prev2,
            sentence_start,
        }
    }

    /// Splits the text before the cursor into the context and the partial word at its end.
    pub fn split(before: &str) -> (Context, &str) {
        let start = before
            .char_indices()
            .rev()
            .take_while(|&(_, c)| is_word_char(c))
            .last()
            .map_or(before.len(), |(i, _)| i);
        (Self::from_text(&before[..start]), &before[start..])
    }
}

/// Whether typed text looks like something that must not be corrected:
/// URLs, e-mail addresses, numbers, @mentions, #tags, code-like tokens.
pub fn looks_literal(typed: &str) -> bool {
    let mut letters = 0;
    for c in typed.chars() {
        if c.is_alphabetic() {
            letters += 1;
        } else if c.is_ascii_digit()
            || matches!(
                c,
                '@' | '#'
                    | '/'
                    | '\\'
                    | '.'
                    | '_'
                    | ':'
                    | '='
                    | '<'
                    | '>'
                    | '{'
                    | '}'
                    | '['
                    | ']'
                    | '('
                    | ')'
                    | '$'
                    | '%'
                    | '&'
                    | '*'
                    | '+'
                    | '|'
                    | '~'
                    | '`'
                    | '^'
            )
        {
            return true;
        }
    }
    if letters == 0 {
        return true;
    }
    // camelCase inside a word ("fooBar", "iPhone" is fine as a dictionary word, checked by the caller)
    let mut prev_lower = false;
    for c in typed.chars() {
        if c.is_uppercase() && prev_lower {
            return true;
        }
        prev_lower = c.is_lowercase();
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn context() {
        let c = Context::from_text("I am going to the ");
        assert_eq!(c.prev.as_deref(), Some("the"));
        assert_eq!(c.prev2.as_deref(), Some("to"));
        assert!(!c.sentence_start);
        let c = Context::from_text("Hello there. ");
        assert_eq!(c.prev, None);
        assert!(c.sentence_start);
        let c = Context::from_text("");
        assert!(c.sentence_start);
        let c = Context::from_text("I don't ");
        assert_eq!(c.prev.as_deref(), Some("don't"));
        let c = Context::from_text("Yes, ");
        assert_eq!(c.prev.as_deref(), Some("Yes"));
        assert!(!c.sentence_start);
        let (c, w) = Context::split("see you tomor");
        assert_eq!(w, "tomor");
        assert_eq!(c.prev.as_deref(), Some("you"));
        let (c, w) = Context::split("Done. Wha");
        assert_eq!(w, "Wha");
        assert!(c.sentence_start && c.prev.is_none());
        let (_, w) = Context::split("ok ");
        assert_eq!(w, "");
    }

    #[test]
    fn literal() {
        for t in [
            "www.example.com",
            "a@b.de",
            "@enz",
            "#tag",
            "1234",
            "foo_bar",
            "fooBar",
            "x=1",
            "3pm",
        ] {
            assert!(looks_literal(t), "{t}");
        }
        for t in ["hello", "Hello", "HELLO", "don't", "e-mail", "café"] {
            assert!(!looks_literal(t), "{t}");
        }
    }
}
