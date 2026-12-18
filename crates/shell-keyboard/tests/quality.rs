//! Quality checks on the bundled dictionaries: typo corrections and words
//! that must not be autocorrected. Prints hit rates; run with
//! `cargo test -p shell-keyboard --release --test quality -- --nocapture`.

use std::path::Path;
use std::sync::Arc;

use shell_keyboard::{CandidateKind, Context, Dictionary, Engine, Field, Input, looks_literal};

fn data(lang: &str) -> Option<Arc<Dictionary>> {
    let p = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("data")
        .join(format!("{lang}.dict"));
    match Dictionary::load(&p) {
        Ok(d) => Some(Arc::new(d)),
        Err(e) => {
            eprintln!("skipping: {}: {e}", p.display());
            None
        }
    }
}

fn list(name: &str) -> Vec<Vec<String>> {
    let p = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/quality")
        .join(name);
    std::fs::read_to_string(p)
        .unwrap()
        .lines()
        .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
        .map(|l| l.split('\t').map(str::to_string).collect())
        .collect()
}

struct Score {
    total: usize,
    top1: usize,
    top3: usize,
    autocorrected: usize,
    misses: Vec<String>,
}

fn typos(e: &Engine, name: &str) -> Score {
    let mut s = Score {
        total: 0,
        top1: 0,
        top3: 0,
        autocorrected: 0,
        misses: Vec::new(),
    };
    for row in list(name) {
        let (typo, want) = (&row[0], &row[1]);
        let c = e.suggest(&Input::from_word(typo), &Context::default(), Field::Normal);
        s.total += 1;
        let first = c.first().map(|c| c.word.as_str()).unwrap_or("");
        if first == want {
            s.top1 += 1;
            if c[0].autocorrect {
                s.autocorrected += 1;
            }
        } else {
            let shown: Vec<String> = c
                .iter()
                .map(|c| format!("{}{}", c.word, if c.autocorrect { "*" } else { "" }))
                .collect();
            s.misses
                .push(format!("{typo} → want {want}, got {shown:?}"));
        }
        if c.iter()
            .filter(|c| c.kind != CandidateKind::Typed)
            .take(3)
            .any(|c| &c.word == want)
            || first == want
        {
            s.top3 += 1;
        }
    }
    s
}

/// Autocorrections of words that must stay: (checked, known words changed, unknown words changed).
fn false_corrections(e: &Engine, name: &str) -> (usize, Vec<String>, Vec<String>) {
    let (mut bad, mut oov) = (Vec::new(), Vec::new());
    let rows = list(name);
    for row in &rows {
        let w = &row[0];
        let c = e.suggest(&Input::from_word(w), &Context::default(), Field::Normal);
        if let Some(ac) = c.iter().find(|c| c.autocorrect) {
            if e.is_known(w) || looks_literal(w) {
                bad.push(format!("{w} → {}", ac.word));
            } else {
                oov.push(format!("{w} → {}", ac.word));
            }
        }
    }
    (rows.len(), bad, oov)
}

fn report(label: &str, s: &Score) {
    let pct = |n: usize| 100.0 * n as f64 / s.total.max(1) as f64;
    println!(
        "{label}: {} typos, top-1 {:.1}%, top-3 {:.1}%, autocorrected {:.1}%",
        s.total,
        pct(s.top1),
        pct(s.top3),
        pct(s.autocorrected)
    );
    for m in &s.misses {
        println!("    miss: {m}");
    }
}

/// Default parameters, with overrides from `ENZ_KBD_PARAMS="omit=4,trans=2"` for tuning.
fn params() -> shell_keyboard::Params {
    let mut p = shell_keyboard::Params::default();
    for kv in std::env::var("ENZ_KBD_PARAMS")
        .unwrap_or_default()
        .split(',')
        .filter(|s| !s.is_empty())
    {
        let (k, v) = kv.split_once('=').expect("key=value");
        let v: f32 = v.parse().expect("number");
        match k {
            "centre_scale" => p.centre_scale = v,
            "ins" => p.ins = v,
            "ins_near" => p.ins_near = v,
            "ins_dup" => p.ins_dup = v,
            "omit" => p.omit = v,
            "omit_dup" => p.omit_dup = v,
            "trans" => p.trans = v,
            "completion" => p.completion = v,
            "lm_weight" => p.lm_weight = v,
            "oov_cost" => p.oov_cost = v,
            "sub_max" => p.sub_max = v,
            _ => panic!("unknown parameter {k}"),
        }
    }
    p
}

fn run(langs: &[&str], typo_file: &str, valid_file: &str, min_top1: f64) {
    let mut e = Engine::empty();
    e.set_params(params());
    for l in langs {
        let Some(d) = data(l) else { return };
        e.add_dictionary(d);
    }
    let s = typos(&e, typo_file);
    report(&format!("{langs:?} {typo_file}"), &s);
    let (n, bad, oov) = false_corrections(&e, valid_file);
    println!(
        "{langs:?} {valid_file}: {n} words, {} false autocorrections; {} words missing from the dictionary were changed",
        bad.len(),
        oov.len()
    );
    for b in &bad {
        println!("    false: {b}");
    }
    for b in &oov {
        println!("    not in dictionary, changed: {b}");
    }
    assert!(
        s.top1 as f64 / s.total as f64 >= min_top1,
        "top-1 below {min_top1}"
    );
    assert!(bad.is_empty(), "known words or literals were autocorrected");
}

#[test]
fn english() {
    run(&["en"], "typos_en.txt", "valid_en.txt", 0.9);
}

#[test]
fn german() {
    run(&["de"], "typos_de.txt", "valid_de.txt", 0.9);
}

#[test]
fn english_and_german() {
    run(&["en", "de"], "typos_en.txt", "valid_en.txt", 0.85);
    run(&["en", "de"], "typos_de.txt", "valid_de.txt", 0.85);
}

#[test]
fn accents_are_optional() {
    let mut e = Engine::empty();
    let (Some(en), Some(de)) = (data("en"), data("de")) else {
        return;
    };
    e.add_dictionary(en);
    e.add_dictionary(de);
    let c = e.suggest(
        &Input::from_word("cafe"),
        &Context::default(),
        Field::Normal,
    );
    assert!(c.iter().any(|c| c.word == "café"), "{c:?}");
    assert!(!c[0].autocorrect, "cafe is a word");
}

/// One random single error of a common word: adjacent-key slip, swap,
/// missing letter or doubled letter (QWERTY / QWERTZ neighbours).
fn synthetic(lang: &str, rows: &[&str], min_top1: f64) {
    let Some(d) = data(lang) else { return };
    let mut words: Vec<(&str, f32)> = d
        .words()
        .filter(|(w, _)| w.chars().count() >= 4 && w.chars().all(|c| c.is_lowercase()))
        .collect();
    words.sort_by(|a, b| a.1.total_cmp(&b.1));
    words.truncate(3000);
    let pos = |c: char| {
        rows.iter().enumerate().find_map(|(r, row)| {
            row.chars()
                .position(|x| x == c)
                .map(|i| (r as i32, i as i32))
        })
    };
    let neighbours = |c: char| -> Vec<char> {
        let Some((r, i)) = pos(c) else {
            return Vec::new();
        };
        let mut v = Vec::new();
        for (dr, di) in [(0, -1), (0, 1), (-1, 0), (-1, 1), (1, 0), (1, -1)] {
            if let Some(row) = rows.get((r + dr) as usize)
                && let Some(x) = row.chars().nth((i + di).max(0) as usize)
                && (i + di) >= 0
                && x != c
            {
                v.push(x);
            }
        }
        v
    };
    let mut e = Engine::empty();
    e.set_params(params());
    e.add_dictionary(d.clone());
    let mut seed = 0x9e3779b97f4a7c15u64;
    let mut rnd = |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % n as u64) as usize
    };
    let (mut total, mut top1, mut top3, mut ac_right, mut ac_wrong) = (0, 0, 0, 0, 0);
    for (w, _) in &words {
        let chars: Vec<char> = w.chars().collect();
        let i = rnd(chars.len());
        let mut t = chars.clone();
        match rnd(4) {
            0 => {
                let n = neighbours(chars[i]);
                if n.is_empty() {
                    continue;
                }
                t[i] = n[rnd(n.len())];
            }
            1 if i + 1 < t.len() && t[i] != t[i + 1] => t.swap(i, i + 1),
            2 if i > 0 => {
                t.remove(i);
            }
            _ => t.insert(i, chars[i]),
        }
        let typo: String = t.into_iter().collect();
        if e.is_known(&typo) {
            continue; // a real-word error cannot be told apart
        }
        let c = e.suggest(&Input::from_word(&typo), &Context::default(), Field::Normal);
        total += 1;
        if c.first().is_some_and(|c| c.word == *w) {
            top1 += 1;
        }
        if c.iter()
            .filter(|c| c.kind != CandidateKind::Typed)
            .take(3)
            .any(|c| c.word == *w)
        {
            top3 += 1;
        }
        if let Some(a) = c.iter().find(|c| c.autocorrect) {
            if a.word == *w {
                ac_right += 1
            } else {
                ac_wrong += 1
            }
        }
    }
    let pct = |n: usize| 100.0 * n as f64 / total.max(1) as f64;
    println!(
        "{lang} synthetic single errors of the 3000 most common words: {total} typos, top-1 {:.1}%, top-3 {:.1}%, \
         autocorrected right {:.1}%, autocorrected wrong {:.1}%",
        pct(top1),
        pct(top3),
        pct(ac_right),
        pct(ac_wrong)
    );
    assert!(top1 as f64 / total as f64 >= min_top1);
}

#[test]
fn synthetic_english() {
    synthetic("en", &["qwertyuiop", "asdfghjkl", "zxcvbnm"], 0.8);
}

#[test]
fn synthetic_german() {
    synthetic("de", &["qwertzuiopü", "asdfghjklöä", "yxcvbnm"], 0.8);
}

/// A typo that is itself a word: corrected only when the context is sure, offered when it leans,
/// and correct text left alone
#[test]
fn real_words() {
    let Some(en) = data("en") else { return };
    let mut e = Engine::empty();
    e.add_dictionary(en);
    let first = |phrase: &str| {
        let (ctx, word) = Context::split(phrase);
        let c = e.suggest(&Input::from_word(word), &ctx, Field::Normal);
        c.first().map(|c| (c.word.clone(), c.autocorrect)).unwrap_or_default()
    };
    assert_eq!(first("I want to go hone"), ("home".into(), true));
    assert_eq!(first("call me when you get hone"), ("home".into(), true));
    assert_eq!(first("all of out"), ("our".into(), false));
    for ok in ["I went out", "find out", "let me know", "it was fun", "he is fine", "I think so", "in the house", "we fixed a bug", "the HDR"] {
        let (ctx, word) = Context::split(ok);
        let c = e.suggest(&Input::from_word(word), &ctx, Field::Normal);
        assert!(!c.first().is_some_and(|c| c.autocorrect && c.word != word), "{ok:?} changed to {:?}", c[0].word);
    }
}
