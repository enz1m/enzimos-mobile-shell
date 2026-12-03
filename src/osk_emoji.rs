//! The keyboard's emoji: every emoji Unicode has (CLDR order, default skin tone), by category,
//! the ones used last, and the emoji a typed word names ("pizza" → 🍕) for the suggestion strip.

use std::collections::HashMap;
use std::sync::OnceLock;

use emojis::Group;

/// The panel's tabs: (what the tab shows, its category; None: the recent ones)
pub(crate) const TABS: [(&str, Option<Group>); 10] = [
    ("🕘", None),
    ("😀", Some(Group::SmileysAndEmotion)),
    ("👋", Some(Group::PeopleAndBody)),
    ("🐻", Some(Group::AnimalsAndNature)),
    ("🍔", Some(Group::FoodAndDrink)),
    ("✈️", Some(Group::TravelAndPlaces)),
    ("⚽", Some(Group::Activities)),
    ("💡", Some(Group::Objects)),
    ("🔣", Some(Group::Symbols)),
    ("🏁", Some(Group::Flags)),
];

/// The skin tones (the People tab's first row): none, light … dark
pub(crate) const TONES: [&str; 6] = ["✋", "✋🏻", "✋🏼", "✋🏽", "✋🏾", "✋🏿"];

/// `e` in skin tone `tone` (TONES' index) when it has tones, else `e`
pub(crate) fn toned(e: &'static str, tone: u8) -> &'static str {
    use emojis::SkinTone::*;
    let t = match tone {
        1 => Light,
        2 => MediumLight,
        3 => Medium,
        4 => MediumDark,
        5 => Dark,
        _ => return e,
    };
    emojis::get(e).and_then(|x| x.with_skin_tone(t)).map(|x| x.as_str()).unwrap_or(e)
}

/// How many recent emoji are kept
pub(crate) const RECENT_MAX: usize = 32;

/// A category's emoji, in Unicode's order
pub(crate) fn group(g: Group) -> &'static [&'static str] {
    static ALL: OnceLock<HashMap<Group, Vec<&'static str>>> = OnceLock::new();
    ALL.get_or_init(|| {
        let mut m: HashMap<Group, Vec<&'static str>> = HashMap::new();
        for e in emojis::iter() {
            m.entry(e.group()).or_default().push(e.as_str());
        }
        m
    })
    .get(&g)
    .map(Vec::as_slice)
    .unwrap_or(&[])
}

/// The emoji a word names: its shortcode ("pizza", "dog", "heart") or a one-word name, plus a few
/// everyday words the names miss. English only (the names are).
pub(crate) fn for_word(word: &str) -> Option<&'static str> {
    static MAP: OnceLock<HashMap<String, &'static str>> = OnceLock::new();
    let map = MAP.get_or_init(|| {
        let mut m: HashMap<String, &'static str> = HashMap::new();
        for e in emojis::iter() {
            // (symbols' codes are everyday words: "on" 🔛, "new" 🆕, "free" 🆓)
            if matches!(e.group(), Group::Flags | Group::Symbols) {
                continue;
            }
            for sc in e.shortcodes() {
                if sc.chars().all(|c| c.is_ascii_lowercase()) {
                    m.entry(sc.to_owned()).or_insert(e.as_str());
                }
            }
            let name = e.name().to_lowercase();
            if name.chars().all(|c| c.is_ascii_lowercase()) {
                m.entry(name).or_insert(e.as_str());
            }
        }
        for (w, e) in [
            ("love", "❤️"),
            ("happy", "😊"),
            ("sad", "😢"),
            ("lol", "😂"),
            ("haha", "😂"),
            ("thanks", "🙏"),
            ("please", "🙏"),
            ("yes", "👍"),
            ("ok", "👌"),
            ("okay", "👌"),
            ("party", "🎉"),
            ("congrats", "🎉"),
            ("birthday", "🎂"),
            ("coffee", "☕"),
            ("beer", "🍺"),
            ("wine", "🍷"),
            ("kiss", "😘"),
            ("cool", "😎"),
            ("angry", "😠"),
            ("sleep", "😴"),
            ("tired", "😴"),
            ("think", "🤔"),
            ("hello", "👋"),
            ("hi", "👋"),
            ("bye", "👋"),
            ("strong", "💪"),
            ("fire", "🔥"),
            ("money", "💰"),
            ("home", "🏠"),
            ("car", "🚗"),
            ("music", "🎵"),
            ("sun", "☀️"),
            ("rain", "🌧️"),
            ("snow", "❄️"),
            ("cat", "🐱"),
            ("dog", "🐶"),
        ] {
            m.insert(w.to_owned(), e);
        }
        m
    });
    let w = word.to_lowercase();
    if w.chars().count() < 2 {
        return None;
    }
    map.get(&w).copied().or_else(|| {
        // a plural: "dogs" → 🐶
        w.strip_suffix('s').filter(|s| s.chars().count() >= 3).and_then(|s| map.get(s).copied())
    })
}

/// Emoji whose name or shortcode matches `query` (every word of it starts a word there), the
/// ones whose name starts with it first; at most `max`
pub(crate) fn search(query: &str, max: usize) -> Vec<&'static str> {
    let q: Vec<String> = query.to_lowercase().split_whitespace().map(str::to_owned).collect();
    if q.is_empty() {
        return Vec::new();
    }
    let mut hits: Vec<(u8, &'static str)> = Vec::new();
    for e in emojis::iter() {
        let name = e.name().to_lowercase();
        let words: Vec<&str> = name.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
        let codes: Vec<String> = e.shortcodes().map(|c| c.to_lowercase()).collect();
        let all = q.iter().all(|t| words.iter().any(|w| w.starts_with(t.as_str())) || codes.iter().any(|c| c.split('_').any(|p| p.starts_with(t.as_str()))));
        if all {
            let whole = q.join(" ");
            let rank = if name == whole || name == format!("{whole} face") || codes.iter().any(|c| *c == whole.replace(' ', "_")) {
                0
            } else if name.starts_with(q[0].as_str()) {
                1
            } else {
                2
            };
            hits.push((rank, e.as_str()));
        }
    }
    hits.sort_by_key(|h| h.0);
    hits.into_iter().map(|h| h.1).take(max).collect()
}

/// `recent` with `e` first (once), at most RECENT_MAX long
pub(crate) fn remember(recent: &mut Vec<String>, e: &str) {
    recent.retain(|r| r != e);
    recent.insert(0, e.to_owned());
    recent.truncate(RECENT_MAX);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn groups_and_words() {
        assert!(group(Group::SmileysAndEmotion).len() > 100);
        assert_eq!(group(Group::SmileysAndEmotion)[0], "😀");
        assert_eq!(for_word("pizza"), Some("🍕"));
        assert_eq!(for_word("Love"), Some("❤️"));
        assert_eq!(for_word("dogs"), Some("🐶"));
        assert_eq!(for_word("the"), None);
        let mut r = vec!["a".to_owned(), "b".to_owned()];
        remember(&mut r, "b");
        assert_eq!(r, ["b", "a"]);
        assert_eq!(toned("👍", 3), "👍🏽");
        assert_eq!(toned("😀", 3), "😀");
        assert_eq!(toned("👍", 0), "👍");
        assert_eq!(search("pizza", 5).first(), Some(&"🍕"));
        assert!(matches!(search("cat", 5).first(), Some(&"🐈") | Some(&"🐱")));
        assert!(search("red heart", 5).contains(&"❤️"));
        assert!(search("", 5).is_empty());
    }
}
