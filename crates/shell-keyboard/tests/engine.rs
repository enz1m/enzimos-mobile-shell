//! Engine behaviour on small built-in dictionaries (no data files needed).

use std::sync::Arc;

use shell_keyboard::{
    CandidateKind, Context, DictionaryBuilder, Engine, Field, Input, Layout, WordFlags, ideal_path,
    strip,
};

fn english() -> Arc<shell_keyboard::Dictionary> {
    let mut b = DictionaryBuilder::new("en");
    let words = [
        ("the", 2.3),
        ("I", 3.0),
        ("you", 3.2),
        ("to", 3.0),
        ("and", 3.3),
        ("there", 6.0),
        ("they", 5.5),
        ("their", 6.2),
        ("hello", 9.0),
        ("help", 8.0),
        ("see", 6.5),
        ("soon", 8.0),
        ("later", 8.5),
        ("tomorrow", 8.5),
        ("don't", 6.0),
        ("I'm", 5.0),
        ("Paris", 9.0),
        ("café", 10.0),
        ("cafe", 10.5),
        ("quixotic", 15.0),
        ("of", 3.0),
        ("damn", 10.0),
    ];
    for (w, c) in words {
        b.add_word(
            w,
            c,
            WordFlags {
                offensive: w == "damn",
                ..Default::default()
            },
        );
    }
    b.add_shortcut("alot", "a lot");
    b.add_bigram(Some("see"), "you", 0.7);
    b.add_bigram(Some("you"), "later", 1.5);
    b.add_bigram(Some("you"), "soon", 2.0);
    b.add_bigram(None, "I", 1.0);
    b.add_bigram(None, "the", 1.5);
    Arc::new(b.build())
}

fn german() -> Arc<shell_keyboard::Dictionary> {
    let mut b = DictionaryBuilder::new("de");
    for (w, c) in [
        ("die", 2.5),
        ("der", 2.5),
        ("und", 3.0),
        ("Hallo", 8.0),
        ("hier", 6.0),
        ("sie", 4.0),
    ] {
        b.add_word(w, c, WordFlags::default());
    }
    Arc::new(b.build())
}

fn engine() -> Engine {
    let mut e = Engine::empty();
    e.add_dictionary(english());
    e
}

fn suggest(e: &Engine, w: &str) -> Vec<shell_keyboard::Candidate> {
    e.suggest(&Input::from_word(w), &Context::default(), Field::Normal)
}

#[test]
fn corrects_and_keeps_case() {
    let e = engine();
    let c = suggest(&e, "teh");
    assert_eq!(c[0].word, "the");
    assert!(c[0].autocorrect);
    assert_eq!(
        strip(&c)[0].unwrap().word,
        "teh",
        "typed word offered on the left"
    );
    assert_eq!(suggest(&e, "Teh")[0].word, "The");
    assert_eq!(suggest(&e, "TEH")[0].word, "THE");
    assert_eq!(suggest(&e, "dont")[0].word, "don't");
    assert_eq!(suggest(&e, "im")[0].word, "I'm");
    assert_eq!(suggest(&e, "i")[0].word, "I");
    assert_eq!(suggest(&e, "paris")[0].word, "Paris");
    assert_eq!(suggest(&e, "alot")[0].word, "a lot");
}

#[test]
fn never_corrects_known_or_literal() {
    let e = engine();
    for w in [
        "quixotic",
        "cafe",
        "the",
        "damn",
        "www.x.org",
        "a@b.c",
        "@sam",
        "#tag",
        "123",
        "x_y",
    ] {
        assert!(!suggest(&e, w).iter().any(|c| c.autocorrect), "{w}");
    }
    // offensive words are valid but never offered
    assert!(!suggest(&e, "dam").iter().any(|c| c.word == "damn"));
    // accents are optional: "cafe" offers "café"
    assert!(suggest(&e, "cafe").iter().any(|c| c.word == "café"));
}

#[test]
fn fields() {
    let e = engine();
    let i = Input::from_word("teh");
    assert!(
        e.suggest(&i, &Context::default(), Field::Password)
            .is_empty()
    );
    assert!(e.suggest(&i, &Context::default(), Field::Number).is_empty());
    assert!(e.suggest(&i, &Context::default(), Field::Email).is_empty());
    let c = e.suggest(&i, &Context::default(), Field::Name);
    assert_eq!(c[0].word, "the");
    assert!(!c[0].autocorrect);
    assert!(
        e.predict_next(&Context::start(), Field::Password)
            .is_empty()
    );
}

#[test]
fn completions_and_typed() {
    let e = engine();
    let c = suggest(&e, "tomo");
    assert_eq!(c[0].word, "tomorrow");
    assert_eq!(c[0].kind, CandidateKind::Completion);
    assert!(!c[0].autocorrect, "completions are offered, not forced");
    assert!(
        c.iter()
            .any(|c| c.kind == CandidateKind::Typed && c.word == "tomo")
    );
    let c = suggest(&e, "hello");
    assert_eq!(c[0].word, "hello");
    assert_eq!(c[0].kind, CandidateKind::Typed);
}

#[test]
fn revert_learns_the_word() {
    let mut e = engine();
    assert!(suggest(&e, "thw")[0].autocorrect);
    e.reverted("thw", "the");
    assert!(e.is_known("thw"));
    assert!(!suggest(&e, "thw").iter().any(|c| c.autocorrect));
}

#[test]
fn learning_needs_two_uses() {
    let mut e = engine();
    let cx = Context::default();
    e.learn_commit(&cx, "zorblax");
    assert!(
        !e.is_known("zorblax"),
        "a single (possibly mistyped) use is not enough"
    );
    e.learn_commit(&cx, "zorblax");
    assert!(e.is_known("zorblax"));
    assert!(suggest(&e, "zorb").iter().any(|c| c.word == "zorblax"));
    assert!(!suggest(&e, "zorblax").iter().any(|c| c.autocorrect));
    // a sentence-start capital is not learned as part of the word
    e.learn_commit(&Context::start(), "There");
    e.forget("zorblax");
    assert!(!e.is_known("zorblax"));
}

#[test]
fn block_hides_a_word() {
    let mut e = engine();
    assert!(suggest(&e, "ther").iter().any(|c| c.word == "there"));
    e.block("there");
    assert!(!suggest(&e, "ther").iter().any(|c| c.word == "there"));
    e.forget("there");
    assert!(suggest(&e, "ther").iter().any(|c| c.word == "there"));
}

#[test]
fn next_word() {
    let mut e = engine();
    let p = e.predict_next(&Context::from_text("see "), Field::Normal);
    assert_eq!(p[0].word, "you");
    let p = e.predict_next(&Context::from_text("Done. "), Field::Normal);
    assert_eq!(p[0].word, "I");
    assert!(
        p.iter().any(|c| c.word == "The"),
        "sentence starts are capitalised: {p:?}"
    );
    // the user's own habits win: "see you soon" over the dictionary's "later"
    for _ in 0..3 {
        e.learn_commit(&Context::from_text("see "), "you");
        e.learn_commit(&Context::from_text("see you "), "soon");
    }
    let p = e.predict_next(&Context::from_text("I will see you "), Field::Normal);
    assert_eq!(p[0].word, "soon", "{p:?}");
}

#[test]
fn context_ranks_corrections() {
    let e = engine();
    // "lster" is a slip for "later"; after "you" the next-word list confirms it
    let c = e.suggest(
        &Input::from_word("lster"),
        &Context::from_text("see you "),
        Field::Normal,
    );
    assert_eq!(c[0].word, "later");
}

#[test]
fn save_and_load() {
    let dir = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("shell-keyboard-test");
    let path = dir.join("user.bin");
    let _ = std::fs::remove_file(&path);
    let mut e = engine();
    e.learn_word("Grimsby");
    e.reverted("thw", "the");
    e.save_user_model(&path).unwrap();
    let mut e2 = engine();
    assert!(e2.load_user_model(&path));
    assert!(e2.is_known("Grimsby"));
    assert!(!suggest(&e2, "thw").iter().any(|c| c.autocorrect));
    // damaged file: ignored, engine still works
    let mut data = std::fs::read(&path).unwrap();
    let n = data.len();
    data[n - 1] ^= 0xff;
    std::fs::write(&path, &data).unwrap();
    let mut e3 = engine();
    assert!(!e3.load_user_model(&path));
    assert!(!e3.is_known("Grimsby"));
    assert_eq!(suggest(&e3, "teh")[0].word, "the");
    assert!(!e3.load_user_model(&dir.join("missing.bin")));
}

#[test]
fn touch_points_decide() {
    let mut e = engine();
    let l = Layout::qwerty();
    e.set_layout(Some(l.clone()));
    // "ser" typed, but the last touch was on the e/r border: "see"
    let (sx, sy) = l.center('s').unwrap();
    let (ex, ey) = l.center('e').unwrap();
    let mut i = Input::new();
    i.push('s', Some((sx, sy)));
    i.push('e', Some((ex, ey)));
    i.push('r', Some((ex + 0.52, ey)));
    let c = e.suggest(&i, &Context::default(), Field::Normal);
    assert_eq!(c[0].word, "see", "{c:?}");
}

#[test]
fn glide() {
    let mut e = engine();
    e.set_layout(Some(Layout::qwerty()));
    for w in ["hello", "there", "tomorrow", "you"] {
        let path = ideal_path(&Layout::qwerty(), w);
        let mut pts = Vec::new();
        for p in path.windows(2) {
            for s in 0..5 {
                let t = s as f32 / 5.0;
                pts.push((
                    p[0].0 + (p[1].0 - p[0].0) * t,
                    p[0].1 + (p[1].1 - p[0].1) * t + 0.1,
                ));
            }
        }
        pts.push(*path.last().unwrap());
        let c = e.decode_gesture(&pts, &Context::default());
        assert_eq!(c[0].word, w, "{c:?}");
        assert!(c[0].autocorrect);
    }
    assert!(
        e.decode_gesture(&[(0.5, 0.5)], &Context::default())
            .is_empty(),
        "a tap is not a glide"
    );
}

#[test]
fn two_languages() {
    let mut e = engine();
    e.add_dictionary(german());
    assert_eq!(e.languages(), vec!["en", "de"]);
    assert!(e.is_known("und"));
    assert!(!suggest(&e, "und").iter().any(|c| c.autocorrect));
    assert_eq!(suggest(&e, "hallp")[0].word, "Hallo");
    // the language in use gains weight
    for _ in 0..20 {
        e.learn_commit(&Context::default(), "die");
        e.learn_commit(&Context::default(), "und");
    }
    let c = suggest(&e, "thw");
    assert!(c.iter().any(|c| c.word == "the"));
}

#[test]
fn usable_from_another_thread() {
    let e = Arc::new(std::sync::RwLock::new(engine()));
    let e2 = e.clone();
    let h = std::thread::spawn(move || suggest(&e2.read().unwrap(), "teh")[0].word.clone());
    assert_eq!(h.join().unwrap(), "the");
    e.write().unwrap().learn_word("foo");
}

#[test]
fn corrections_for_existing_word() {
    let e = engine();
    let c = e.corrections("tje", &Context::default());
    assert_eq!(c[0].word, "the");
    assert!(
        c.iter()
            .all(|c| !c.autocorrect && c.kind != CandidateKind::Typed)
    );
}

#[test]
fn contact_names_are_words() {
    let mut e = shell_keyboard::Engine::empty();
    let mut b = shell_keyboard::DictionaryBuilder::new("en");
    for w in ["the", "shiv", "show", "she"] {
        b.add_word(w, 5.0, shell_keyboard::WordFlags::default());
    }
    e.add_dictionary(std::sync::Arc::new(b.build()));
    assert!(!e.is_known("Siobhan"));
    e.set_extra_words(["Siobhan".to_owned(), "O'Neill".to_owned(), "x".to_owned()]);
    assert!(e.is_known("Siobhan"));
    assert!(e.is_known("siobhan"));
    let c = e.suggest(&shell_keyboard::Input::from_word("Siob"), &shell_keyboard::Context::default(), shell_keyboard::Field::Normal);
    assert!(c.iter().any(|c| c.word == "Siobhan"), "{c:?}");
}
