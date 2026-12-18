//! Character folding and case handling.
//!
//! Words are matched on a folded key: lowercase, accents removed, ligatures
//! expanded, apostrophes and hyphens dropped. "Café", "cafe" and "CAFE" share
//! the key `cafe`; "don't" and "dont" share `dont`.

/// The result of folding one character.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Folded {
    /// The character does not appear in keys (apostrophe, hyphen, combining mark).
    Skip,
    One(char),
    Two(char, char),
}

/// Folds one character.
pub(crate) fn fold_char(c: char) -> Folded {
    if c.is_ascii() {
        return match c {
            '\'' | '-' => Folded::Skip,
            'A'..='Z' => Folded::One(c.to_ascii_lowercase()),
            _ => Folded::One(c),
        };
    }
    match c {
        '\u{2019}' | '\u{2018}' | '\u{02bc}' | '\u{2010}' | '\u{2011}' | '\u{00ad}' => {
            return Folded::Skip;
        }
        '\u{0300}'..='\u{036f}' | '\u{0591}'..='\u{05c7}' => return Folded::Skip,
        'ß' | 'ẞ' => return Folded::Two('s', 's'),
        'æ' | 'Æ' => return Folded::Two('a', 'e'),
        'œ' | 'Œ' => return Folded::Two('o', 'e'),
        'ĳ' | 'Ĳ' => return Folded::Two('i', 'j'),
        'İ' => return Folded::One('i'),
        _ => {}
    }
    let lc = c.to_lowercase().next().unwrap_or(c);
    Folded::One(strip_accent(lc))
}

/// Maps a lowercase accented letter to its base letter.
fn strip_accent(c: char) -> char {
    match c {
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' | 'ă' | 'ą' | 'ǎ' | 'ạ' | 'ả' | 'ấ' | 'ầ' | 'ẩ'
        | 'ẫ' | 'ậ' | 'ắ' | 'ằ' | 'ẳ' | 'ẵ' | 'ặ' => 'a',
        'ç' | 'ć' | 'ĉ' | 'ċ' | 'č' => 'c',
        'ď' | 'đ' | 'ð' => 'd',
        'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ĕ' | 'ė' | 'ę' | 'ě' | 'ẹ' | 'ẻ' | 'ẽ' | 'ế' | 'ề' | 'ể'
        | 'ễ' | 'ệ' => 'e',
        'ĝ' | 'ğ' | 'ġ' | 'ģ' => 'g',
        'ĥ' | 'ħ' => 'h',
        'ì' | 'í' | 'î' | 'ï' | 'ĩ' | 'ī' | 'ĭ' | 'į' | 'ı' | 'ǐ' | 'ỉ' | 'ị' => 'i',
        'ĵ' => 'j',
        'ķ' => 'k',
        'ĺ' | 'ļ' | 'ľ' | 'ŀ' | 'ł' => 'l',
        'ñ' | 'ń' | 'ņ' | 'ň' | 'ŉ' => 'n',
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'ō' | 'ŏ' | 'ő' | 'ơ' | 'ǒ' | 'ọ' | 'ỏ' | 'ố' | 'ồ'
        | 'ổ' | 'ỗ' | 'ộ' | 'ớ' | 'ờ' | 'ở' | 'ỡ' | 'ợ' => 'o',
        'ŕ' | 'ŗ' | 'ř' => 'r',
        'ś' | 'ŝ' | 'ş' | 'š' | 'ș' => 's',
        'ţ' | 'ť' | 'ŧ' | 'ț' | 'þ' => 't',
        'ù' | 'ú' | 'û' | 'ü' | 'ũ' | 'ū' | 'ŭ' | 'ů' | 'ű' | 'ų' | 'ư' | 'ǔ' | 'ụ' | 'ủ' | 'ứ'
        | 'ừ' | 'ử' | 'ữ' | 'ự' => 'u',
        'ŵ' => 'w',
        'ý' | 'ÿ' | 'ŷ' | 'ỳ' | 'ỵ' | 'ỷ' | 'ỹ' => 'y',
        'ź' | 'ż' | 'ž' => 'z',
        // Greek: tonos and dialytika are optional, final sigma is sigma
        'ά' => 'α',
        'έ' => 'ε',
        'ή' => 'η',
        'ί' | 'ϊ' | 'ΐ' => 'ι',
        'ό' => 'ο',
        'ύ' | 'ϋ' | 'ΰ' => 'υ',
        'ώ' => 'ω',
        'ς' => 'σ',
        // Russian: ё is commonly typed as е
        'ё' => 'е',
        _ => c,
    }
}

/// Appends the folded key of `word` to `out`.
pub(crate) fn fold_into(word: &str, out: &mut String) {
    for c in word.chars() {
        match fold_char(c) {
            Folded::Skip => {}
            Folded::One(a) => out.push(a),
            Folded::Two(a, b) => {
                out.push(a);
                out.push(b);
            }
        }
    }
}

/// The folded key of `word`.
pub fn fold(word: &str) -> String {
    let mut s = String::with_capacity(word.len());
    fold_into(word, &mut s);
    s
}

/// How a typed word is capitalised.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CasePattern {
    /// No capitals typed: keep the dictionary's capitals ("paris" gives "Paris").
    AsDictionary,
    /// First letter capital: capitalise the first letter of the suggestion.
    Capitalized,
    /// All letters capital (at least two): upper-case the suggestion.
    Upper,
}

pub(crate) fn case_pattern(typed: &str) -> CasePattern {
    let mut letters = 0;
    let mut upper = 0;
    let mut first_upper = false;
    for c in typed.chars().filter(|c| c.is_alphabetic()) {
        if letters == 0 {
            first_upper = c.is_uppercase();
        }
        letters += 1;
        if c.is_uppercase() {
            upper += 1;
        }
    }
    if letters >= 2 && upper == letters {
        CasePattern::Upper
    } else if first_upper {
        CasePattern::Capitalized
    } else {
        CasePattern::AsDictionary
    }
}

/// Applies a typed case pattern to a dictionary word.
pub(crate) fn apply_case(pattern: CasePattern, word: &str) -> String {
    match pattern {
        CasePattern::AsDictionary => word.to_string(),
        CasePattern::Upper => word.to_uppercase(),
        CasePattern::Capitalized => capitalize(word),
    }
}

/// Upper-cases the first letter of `word` (for sentence starts).
pub fn capitalize(word: &str) -> String {
    let mut chars = word.chars();
    match chars.next() {
        Some(f) => f.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

/// Whether `typed` names the same word as dictionary entry `dict`, allowing the
/// capitals a user adds (sentence start, caps lock) but not dropped ones.
pub(crate) fn same_word_typed(typed: &str, dict: &str) -> bool {
    if typed == dict {
        return true;
    }
    if typed.chars().count() != dict.chars().count() {
        // ß upper-cases to SS; compare lower-case forms instead
        return case_pattern(typed) == CasePattern::Upper
            && typed.to_lowercase() == dict.to_lowercase().replace('ß', "ss");
    }
    let mut first = true;
    for (t, d) in typed.chars().zip(dict.chars()) {
        let ok = if t == d {
            true
        } else if t.is_uppercase() && d.is_lowercase() {
            // a capital where the dictionary has none: fine at the start or in caps lock
            t.to_lowercase().eq(d.to_lowercase())
                && (first || case_pattern(typed) == CasePattern::Upper)
        } else {
            false
        };
        if !ok {
            return false;
        }
        first = false;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folding() {
        assert_eq!(fold("Café"), "cafe");
        assert_eq!(fold("don't"), "dont");
        assert_eq!(fold("don’t"), "dont");
        assert_eq!(fold("Straße"), "strasse");
        assert_eq!(fold("cœur"), "coeur");
        assert_eq!(fold("Ψυχή"), "ψυχη");
        assert_eq!(fold("ёлка"), "елка");
        assert_eq!(fold("e-mail"), "email");
        assert_eq!(fold("İstanbul"), "istanbul");
    }

    #[test]
    fn case() {
        assert_eq!(case_pattern("hello"), CasePattern::AsDictionary);
        assert_eq!(case_pattern("Hello"), CasePattern::Capitalized);
        assert_eq!(case_pattern("HELLO"), CasePattern::Upper);
        assert_eq!(case_pattern("I"), CasePattern::Capitalized);
        assert_eq!(apply_case(CasePattern::Capitalized, "hello"), "Hello");
        assert_eq!(apply_case(CasePattern::Upper, "hello"), "HELLO");
        assert_eq!(apply_case(CasePattern::AsDictionary, "Paris"), "Paris");
        assert!(same_word_typed("Hello", "hello"));
        assert!(same_word_typed("HELLO", "hello"));
        assert!(!same_word_typed("paris", "Paris"));
        assert!(!same_word_typed("hEllo", "hello"));
        assert!(same_word_typed("STRASSE", "straße"));
    }
}
