//! The keyboard's predictions (the `shell-keyboard` engine): loaded off the UI thread at start, asked
//! on every key (a millisecond or two; answered off the UI thread too), taught the words committed
//! in ordinary fields and saved to the user's model now and then.

use std::path::PathBuf;
use std::sync::{Arc, OnceLock, RwLock};
use std::time::{Duration, Instant};

use shell_keyboard::{Candidate, Context, Engine, Field, Input, Key, Layout, Rect};

/// The dictionaries (`<lang>.dict`), installed beside the shell
const DATA_DIR: &str = "/usr/local/share/enzimos-keyboard";

static ENGINE: OnceLock<Arc<RwLock<Engine>>> = OnceLock::new();
static LAST_SAVE: std::sync::Mutex<Option<Instant>> = std::sync::Mutex::new(None);

/// The dictionaries for the keyboard's languages: Portuguese is Brazil's; a language without one
/// (its keyboard types, without suggestions) is left out, as one missing would fail them all
fn dict_codes(langs: &[String]) -> Vec<String> {
    langs
        .iter()
        .map(|l| if l == "pt" { "pt_BR".to_owned() } else { l.clone() })
        .filter(|l| std::path::Path::new(DATA_DIR).join(format!("{l}.dict")).exists())
        .collect()
}

/// Whether the keyboard may autocorrect in `lang`: not where the dictionary is made from a small
/// corpus (Hungarian, Ukrainian: many correct word forms are missing from it, and would be
/// "corrected"); those get suggestions and predictions only
pub(crate) fn corrects(lang: &str) -> bool {
    !matches!(lang, "hu" | "uk")
}

/// Whether `typed` may be autocorrected to `to` in `lang`: always where `corrects`, and in the
/// other languages when only accents differ ("koszonom" → köszönöm: never a wrong word form)
pub(crate) fn may_correct(lang: &str, typed: &str, to: &str) -> bool {
    corrects(lang) || shell_keyboard::fold(typed).to_lowercase() == shell_keyboard::fold(to).to_lowercase()
}

#[cfg(test)]
mod correct_tests {
    #[test]
    fn accents_only() {
        assert!(super::may_correct("hu", "koszonom", "köszönöm"));
        assert!(!super::may_correct("hu", "kosonom", "köszönöm"));
        assert!(super::may_correct("en", "teh", "the"));
    }
}

fn user_model() -> PathBuf {
    crate::paths::home().join(".local/share/enzimos-mobile/keyboard/user.bin")
}

/// Load the engine with `langs` (a background thread; until it's ready, no suggestions)
pub(crate) fn start(langs: Vec<String>) {
    if ENGINE.get().is_some() {
        set_languages(langs);
        return;
    }
    let _ = std::thread::Builder::new().name("keyboard-engine".into()).spawn(move || {
        let t = Instant::now();
        let mut e = Engine::new(DATA_DIR);
        let langs = dict_codes(&langs);
        let codes: Vec<&str> = langs.iter().map(String::as_str).collect();
        if let Err(err) = e.set_languages(&codes) {
            log::warn!("keyboard dictionaries: {err:?}");
        }
        e.load_user_model(&user_model());
        log::info!("keyboard engine ready in {:?} ({:?})", t.elapsed(), e.languages());
        let _ = ENGINE.set(Arc::new(RwLock::new(e)));
    });
}

fn engine() -> Option<Arc<RwLock<Engine>>> {
    ENGINE.get().cloned()
}

/// The keyboard's languages changed (Settings, the globe key's list)
pub(crate) fn set_languages(langs: Vec<String>) {
    let Some(e) = engine() else { return };
    let _ = std::thread::Builder::new().name("keyboard-langs".into()).spawn(move || {
        let langs = dict_codes(&langs);
        let codes: Vec<&str> = langs.iter().map(String::as_str).collect();
        if let Ok(mut e) = e.write() {
            let _ = e.set_languages(&codes);
        }
    });
}

/// The letter keys on screen (character, x, y, width, height in the keyboard's pixels): the touch
/// model's geometry
pub(crate) fn set_layout_px(keys: Vec<(char, f32, f32, f32, f32)>) -> bool {
    let Some(e) = engine() else { return false };
    let layout = Layout::new(keys.into_iter().map(|(ch, x, y, w, h)| Key { ch, rect: Rect::new(x, y, w, h) }));
    match e.write() {
        Ok(mut e) => {
            e.set_layout(Some(layout));
            true
        }
        Err(_) => false,
    }
}

/// The engine is loaded
pub(crate) fn ready() -> bool {
    ENGINE.get().is_some()
}

/// The text field's kind (text-input's content purpose)
pub(crate) fn field(purpose: u32, sensitive: bool) -> Field {
    if sensitive {
        return Field::Password;
    }
    match purpose {
        5 => Field::Url,
        6 => Field::Email,
        7 => Field::Name,
        2 | 3 | 4 | 10 | 11 | 12 => Field::Number,
        8 | 9 => Field::Password,
        13 => Field::Terminal,
        _ => Field::Normal,
    }
}

pub(crate) fn context(prev: &[String], sentence_start: bool) -> Context {
    let mut c = Context::default();
    c.prev = prev.last().cloned();
    c.prev2 = if prev.len() >= 2 { prev.get(prev.len() - 2).cloned() } else { None };
    c.sentence_start = sentence_start;
    c
}

/// Candidates for the word being typed (empty: the engine isn't loaded yet)
pub(crate) fn suggest(word: &str, taps: &[Option<(f32, f32)>], ctx: &Context, field: Field) -> Vec<Candidate> {
    let Some(e) = engine() else { return Vec::new() };
    let Ok(e) = e.read() else { return Vec::new() };
    let mut input = Input::new();
    for (i, ch) in word.chars().enumerate() {
        input.push(ch, taps.get(i).copied().flatten());
    }
    e.suggest(&input, ctx, field)
}

/// The next word after a space (nothing typed yet)
pub(crate) fn predict_next(ctx: &Context, field: Field) -> Vec<Candidate> {
    let Some(e) = engine() else { return Vec::new() };
    let Ok(e) = e.read() else { return Vec::new() };
    e.predict_next(ctx, field)
}

/// A glide across the letters (keyboard pixels, in order): its words, best first
pub(crate) fn decode_gesture(points: &[(f32, f32)], ctx: &Context) -> Vec<Candidate> {
    let Some(e) = engine() else { return Vec::new() };
    let Ok(e) = e.read() else { return Vec::new() };
    e.decode_gesture(points, ctx)
}

/// A word committed in a field that learns (never a password field): remembered with its context
pub(crate) fn learn(ctx: Context, word: String) {
    let Some(e) = engine() else { return };
    // (in place: the next suggestions already know it; microseconds)
    if let Ok(mut e) = e.write() {
        e.learn_commit(&ctx, &word);
    }
    save_soon();
}

/// Forget everything learned (Settings → Languages & input): the model in memory and on disk
pub(crate) fn clear_learned() {
    if let Some(e) = engine()
        && let Ok(mut e) = e.write()
    {
        e.clear_user_model();
    }
    let _ = std::fs::remove_file(user_model());
}

/// Contacts' names: known words (never autocorrected), suggested, not saved
pub(crate) fn set_names(words: Vec<String>) {
    let Some(e) = engine() else { return };
    log::info!("keyboard: {} words from contacts' names", words.len());
    if let Ok(mut e) = e.write() {
        e.set_extra_words(words);
    }
}

/// A suggestion held down in the strip: never suggested again (and no longer the user's own word,
/// so a learned typo gets corrected again)
pub(crate) fn block(word: String) {
    let Some(e) = engine() else { return };
    if let Ok(mut e) = e.write() {
        e.block(&word);
    }
    save_soon();
}

/// An autocorrection taken back: `typed` stays, and never becomes `corrected` again
pub(crate) fn reverted(typed: String, corrected: String) {
    let Some(e) = engine() else { return };
    // (in place: the next space mustn't correct it again)
    if let Ok(mut e) = e.write() {
        e.reverted(&typed, &corrected);
    }
    save_soon();
}

/// The user model to disk, at most every half minute (and when the keyboard closes)
fn save_soon() {
    let due = LAST_SAVE.lock().map(|l| l.is_none_or(|t| t.elapsed() > Duration::from_secs(30))).unwrap_or(false);
    if due {
        save();
    }
}

pub(crate) fn save() {
    let Some(e) = engine() else { return };
    if let Ok(mut l) = LAST_SAVE.lock() {
        *l = Some(Instant::now());
    }
    let _ = std::thread::Builder::new().name("keyboard-save".into()).spawn(move || {
        let path = user_model();
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Ok(e) = e.read()
            && let Err(err) = e.save_user_model(&path)
        {
            log::warn!("keyboard user model: {err}");
        }
    });
}
