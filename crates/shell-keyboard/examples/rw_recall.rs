//! Real-word recall: each known word of correct text replaced by a known word one adjacent key away
//! (qwerty), typed with its context; counts how often autocorrect restores it. `rw_recall LANGS FILE...`
use shell_keyboard::{Context, Engine, Field, Input};
use std::path::Path;
const ROWS: [&str; 3] = ["qwertyuiop", "asdfghjkl", "zxcvbnm"];
fn pos(c: char) -> Option<(f32, f32)> {
    for (r, row) in ROWS.iter().enumerate() {
        if let Some(i) = row.find(c) { return Some((i as f32 + [0.0, 0.5, 1.5][r], r as f32)); }
    }
    None
}
fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let mut e = Engine::new(Path::new(env!("CARGO_MANIFEST_DIR")).join("data"));
    e.set_languages(&a[0].split(',').collect::<Vec<_>>()).unwrap();
    let (mut n, mut ok, mut wrong) = (0, 0, 0);
    for f in &a[1..] {
        let text = std::fs::read_to_string(f).unwrap();
        let words: Vec<&str> = text.split_whitespace().collect();
        for i in 1..words.len() {
            let w = words[i];
            if w.len() < 3 || !w.chars().all(|c| c.is_ascii_lowercase()) || !e.is_known(w) { continue; }
            let ctx_text = words[i.saturating_sub(6)..i].join(" ") + " ";
            let ctx = Context::from_text(&ctx_text);
            let cs: Vec<char> = w.chars().collect();
            for (j, &c) in cs.iter().enumerate() {
                let Some((x, y)) = pos(c) else { continue };
                for row in ROWS { for n2 in row.chars() {
                    let Some((x2, y2)) = pos(n2) else { continue };
                    if n2 == c || (x2 - x).abs() > 1.05 || (y2 - y).abs() > 1.05 { continue; }
                    let mut v = cs.clone(); v[j] = n2; let v: String = v.into_iter().collect();
                    if !e.is_known(&v) { continue; }
                    let c = e.suggest(&Input::from_word(&v), &ctx, Field::Normal);
                    n += 1;
                    match c.first().filter(|x| x.autocorrect) {
                        Some(x) if x.word == w => ok += 1,
                        Some(_) => wrong += 1,
                        None => {}
                    }
                }}
            }
        }
    }
    println!("{n} real-word errors: restored {ok} ({:.1}%), changed to another word {wrong}", 100.0 * ok as f64 / n.max(1) as f64);
}
