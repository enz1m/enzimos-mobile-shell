//! Real-word false positives on correct text: every word typed with its preceding context; prints
//! the ones autocorrect would change. `fp_scan LANGS FILE...`
use shell_keyboard::{Context, Engine, Field, Input};
use std::path::Path;
fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let mut e = Engine::new(Path::new(env!("CARGO_MANIFEST_DIR")).join("data"));
    e.set_languages(&a[0].split(',').collect::<Vec<_>>()).unwrap();
    let (mut n, mut fp) = (0, 0);
    for f in &a[1..] {
        let text = std::fs::read_to_string(f).unwrap();
        let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        let mut start = 0;
        for (i, c) in text.char_indices() {
            if c == ' ' || i + c.len_utf8() == text.len() {
                let end = if c == ' ' { i } else { text.len() };
                let w = &text[start..end];
                let core = w.trim_matches(|c: char| !c.is_alphabetic());
                if core.len() >= 3 && core.chars().all(char::is_alphabetic) && e.is_known(core) {
                    let off = start + w.find(core).unwrap();
                    let ctx = Context::from_text(&text[..off]);
                    let c = e.suggest(&Input::from_word(core), &ctx, Field::Normal);
                    n += 1;
                    if let Some(x) = c.first().filter(|x| x.autocorrect && x.word != core) {
                        fp += 1;
                        let mut from = off.saturating_sub(30);
                        while !text.is_char_boundary(from) {
                            from += 1;
                        }
                        println!("  ...{} [{}→{}]", &text[from..off], core, x.word);
                    }
                }
                start = end + 1;
            }
        }
    }
    println!("{n} known words, {fp} changed ({:.3}%)", 100.0 * fp as f64 / n.max(1) as f64);
}
