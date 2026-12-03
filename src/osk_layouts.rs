//! The on-screen keyboard's languages: each one's letter rows (Gboard's layouts) and the
//! dictionary it predicts with. Latin letters of the US keymap go out as key codes (every app
//! takes them); any other letter (ü, ñ, й, λ …) is committed as text.

/// A keyboard language
pub(crate) struct OskLang {
    /// Its code (also the prediction dictionary's): "en", "de", …
    pub code: &'static str,
    /// Its own name, shown on the space bar and in Settings
    pub native: &'static str,
    /// Its name in English (Settings' subtitle)
    pub english: &'static str,
    /// The three letter rows; English follows Settings' QWERTY / QWERTZ / AZERTY choice instead
    pub rows: [&'static [&'static str]; 3],
}

const QWERTY: [&[&str]; 3] = [
    &["q", "w", "e", "r", "t", "y", "u", "i", "o", "p"],
    &["a", "s", "d", "f", "g", "h", "j", "k", "l"],
    &["z", "x", "c", "v", "b", "n", "m"],
];
const QWERTZ: [&[&str]; 3] = [
    &["q", "w", "e", "r", "t", "z", "u", "i", "o", "p"],
    &["a", "s", "d", "f", "g", "h", "j", "k", "l"],
    &["y", "x", "c", "v", "b", "n", "m"],
];
const AZERTY: [&[&str]; 3] = [
    &["a", "z", "e", "r", "t", "y", "u", "i", "o", "p"],
    &["q", "s", "d", "f", "g", "h", "j", "k", "l", "m"],
    &["w", "x", "c", "v", "b", "n"],
];

/// English's rows for Settings' layout choice (0 QWERTY, 1 QWERTZ, 2 AZERTY)
pub(crate) const BASE_LAYOUTS: [[&[&str]; 3]; 3] = [QWERTY, QWERTZ, AZERTY];

pub(crate) const LANGS: &[OskLang] = &[
    OskLang { code: "en", native: "English", english: "English", rows: QWERTY },
    OskLang {
        code: "de",
        native: "Deutsch",
        english: "German",
        rows: [
            &["q", "w", "e", "r", "t", "z", "u", "i", "o", "p", "ü"],
            &["a", "s", "d", "f", "g", "h", "j", "k", "l", "ö", "ä"],
            &["y", "x", "c", "v", "b", "n", "m"],
        ],
    },
    OskLang { code: "fr", native: "Français", english: "French", rows: AZERTY },
    OskLang {
        code: "es",
        native: "Español",
        english: "Spanish",
        rows: [QWERTY[0], &["a", "s", "d", "f", "g", "h", "j", "k", "l", "ñ"], QWERTY[2]],
    },
    OskLang { code: "it", native: "Italiano", english: "Italian", rows: QWERTY },
    OskLang {
        code: "pt",
        native: "Português",
        english: "Portuguese",
        rows: [QWERTY[0], &["a", "s", "d", "f", "g", "h", "j", "k", "l", "ç"], QWERTY[2]],
    },
    OskLang { code: "nl", native: "Nederlands", english: "Dutch", rows: QWERTY },
    OskLang {
        code: "sv",
        native: "Svenska",
        english: "Swedish",
        rows: [
            &["q", "w", "e", "r", "t", "y", "u", "i", "o", "p", "å"],
            &["a", "s", "d", "f", "g", "h", "j", "k", "l", "ö", "ä"],
            QWERTY[2],
        ],
    },
    OskLang {
        code: "fi",
        native: "Suomi",
        english: "Finnish",
        rows: [
            &["q", "w", "e", "r", "t", "y", "u", "i", "o", "p", "å"],
            &["a", "s", "d", "f", "g", "h", "j", "k", "l", "ö", "ä"],
            QWERTY[2],
        ],
    },
    OskLang {
        code: "da",
        native: "Dansk",
        english: "Danish",
        rows: [
            &["q", "w", "e", "r", "t", "y", "u", "i", "o", "p", "å"],
            &["a", "s", "d", "f", "g", "h", "j", "k", "l", "æ", "ø"],
            QWERTY[2],
        ],
    },
    OskLang {
        code: "nb",
        native: "Norsk",
        english: "Norwegian",
        rows: [
            &["q", "w", "e", "r", "t", "y", "u", "i", "o", "p", "å"],
            &["a", "s", "d", "f", "g", "h", "j", "k", "l", "ø", "æ"],
            QWERTY[2],
        ],
    },
    OskLang { code: "pl", native: "Polski", english: "Polish", rows: QWERTY },
    OskLang { code: "cs", native: "Čeština", english: "Czech", rows: QWERTZ },
    OskLang { code: "hu", native: "Magyar", english: "Hungarian", rows: QWERTZ },
    OskLang { code: "ro", native: "Română", english: "Romanian", rows: QWERTY },
    OskLang { code: "hr", native: "Hrvatski", english: "Croatian", rows: QWERTZ },
    OskLang {
        code: "tr",
        native: "Türkçe",
        english: "Turkish",
        rows: [
            &["q", "w", "e", "r", "t", "y", "u", "ı", "o", "p", "ğ", "ü"],
            &["a", "s", "d", "f", "g", "h", "j", "k", "l", "ş", "i"],
            &["z", "x", "c", "v", "b", "n", "m", "ö", "ç"],
        ],
    },
    OskLang {
        code: "ru",
        native: "Русский",
        english: "Russian",
        rows: [
            &["й", "ц", "у", "к", "е", "н", "г", "ш", "щ", "з", "х"],
            &["ф", "ы", "в", "а", "п", "р", "о", "л", "д", "ж", "э"],
            &["я", "ч", "с", "м", "и", "т", "ь", "б", "ю"],
        ],
    },
    OskLang {
        code: "uk",
        native: "Українська",
        english: "Ukrainian",
        rows: [
            &["й", "ц", "у", "к", "е", "н", "г", "ш", "щ", "з", "х", "ї"],
            &["ф", "і", "в", "а", "п", "р", "о", "л", "д", "ж", "є"],
            &["я", "ч", "с", "м", "и", "т", "ь", "б", "ю"],
        ],
    },
    OskLang {
        code: "el",
        native: "Ελληνικά",
        english: "Greek",
        rows: [
            &["ς", "ε", "ρ", "τ", "υ", "θ", "ι", "ο", "π"],
            &["α", "σ", "δ", "φ", "γ", "η", "ξ", "κ", "λ"],
            &["ζ", "χ", "ψ", "ω", "β", "ν", "μ"],
        ],
    },
];

pub(crate) fn lang(code: &str) -> &'static OskLang {
    LANGS.iter().find(|l| l.code == code).unwrap_or(&LANGS[0])
}

/// The rows a language types with (English: Settings' layout)
pub(crate) fn rows(code: &str, base_layout: u8) -> [&'static [&'static str]; 3] {
    if code == "en" {
        return BASE_LAYOUTS[(base_layout as usize).min(2)];
    }
    lang(code).rows
}

/// The US keymap's key code of a Latin letter (the compositor types it as a key); None: commit it
/// as text
pub(crate) fn keycode(letter: &str) -> Option<u32> {
    const CODES: [(char, u32); 26] = [
        ('q', 16), ('w', 17), ('e', 18), ('r', 19), ('t', 20), ('y', 21), ('u', 22), ('i', 23), ('o', 24), ('p', 25),
        ('a', 30), ('s', 31), ('d', 32), ('f', 33), ('g', 34), ('h', 35), ('j', 36), ('k', 37), ('l', 38),
        ('z', 44), ('x', 45), ('c', 46), ('v', 47), ('b', 48), ('n', 49), ('m', 50),
    ];
    let mut chars = letter.chars();
    let (Some(c), None) = (chars.next(), chars.next()) else { return None };
    CODES.iter().find(|(l, _)| *l == c).map(|(_, k)| *k)
}

/// The Latin letter a US key code types (lower case)
pub(crate) fn letter_of(code: u32) -> Option<char> {
    "qwertyuiopasdfghjklzxcvbnm".chars().find(|c| keycode(&c.to_string()) == Some(code))
}

/// Extra letters held on a key, per language (on top of the shared accents): Cyrillic and Greek
/// letters that have no key of their own
pub(crate) fn extra_alternates(label: &str) -> &'static [&'static str] {
    match label {
        "е" => &["ё"],
        "ь" => &["ъ"],
        "г" => &["ґ"],
        "ε" => &["έ"],
        "υ" => &["ύ", "ϋ", "ΰ"],
        "ι" => &["ί", "ϊ", "ΐ"],
        "ο" => &["ό"],
        "α" => &["ά"],
        "η" => &["ή"],
        "ω" => &["ώ"],
        _ => &[],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_language_has_three_rows_and_latin_codes() {
        for l in LANGS {
            for r in l.rows {
                assert!(!r.is_empty() && r.len() <= 12, "{}", l.code);
            }
        }
        for r in QWERTY {
            for k in r {
                assert!(keycode(k).is_some(), "{k}");
            }
        }
        assert_eq!(keycode("ü"), None);
        assert_eq!(keycode("й"), None);
    }
}
