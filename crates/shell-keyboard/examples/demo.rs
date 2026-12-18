//! Prints suggestions for typed words and next-word predictions.
//!
//! ```text
//! cargo run --release -p shell-keyboard --example demo -- en,de "I am going to teh" "Ich hab"
//! ```
//! The last word of each phrase is treated as being typed (no trailing space);
//! with a trailing space the next word is predicted.

use std::path::Path;

use shell_keyboard::{Context, Engine, Field, Input, strip};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(langs) = args.first() else {
        eprintln!("usage: demo LANGS PHRASE...");
        return;
    };
    let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("data");
    let mut e = Engine::new(&data);
    let codes: Vec<&str> = langs.split(',').collect();
    let t = std::time::Instant::now();
    e.set_languages(&codes).expect("load languages");
    println!(
        "loaded {codes:?} in {:?}, {} MB",
        t.elapsed(),
        e.memory_bytes() / (1 << 20)
    );
    for phrase in &args[1..] {
        let (ctx, word) = Context::split(phrase);
        let t = std::time::Instant::now();
        let cands = if word.is_empty() {
            e.predict_next(&ctx, Field::Normal)
        } else {
            e.suggest(&Input::from_word(word), &ctx, Field::Normal)
        };
        let dt = t.elapsed();
        println!("{phrase:?} ({dt:?})");
        for c in &cands {
            println!(
                "    {:<20} {:>7.2} {:?}{}",
                c.word,
                c.score,
                c.kind,
                if c.autocorrect { " AUTOCORRECT" } else { "" }
            );
        }
        let s = strip(&cands);
        println!(
            "    strip: {:?}",
            s.map(|c| c.map(|c| c.word.as_str()).unwrap_or(""))
        );
    }
}
