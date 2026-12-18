//! Simulated typing session: timings and accuracy.
//!
//! Types built-in sentences on a phone-sized QWERTY(Z) layout with Gaussian
//! touch noise, calls `suggest` on every key and `predict_next` after every
//! word, commits the autocorrection (or the typed word) on space, and reports
//! p50/p99 latencies, load times, memory and word accuracy. Also decodes
//! noisy glide gestures.
//!
//! ```text
//! cargo run --release -p shell-keyboard --example bench -- [--langs en,de] [--noise 0.25] [--rounds 3] [--learn]
//! ```

use std::path::Path;
use std::time::{Duration, Instant};

use shell_keyboard::{Context, Engine, Field, Input, Key, Layout, Rect, ideal_path};

const EN: &str = "Hey, are you coming to the party tonight? I think it starts at eight. \
Thanks for your message, I will call you back as soon as possible. \
Can you send me the address of the restaurant? We are already on our way. \
I don't know what happened, but the meeting was moved to tomorrow morning. \
Please let me know if you need anything else from the store. \
It was really nice to see you yesterday, we should do that again soon. \
My phone battery is almost empty, so I might not answer for a while. \
The weather is beautiful today, let's go for a walk in the park after work. \
Did you finish the report? The deadline is on Friday afternoon. \
I'm sorry I'm late, the train was delayed because of the weather. \
Remember to buy milk, bread and some vegetables for dinner. \
What time does the movie start? I would like to get there early. \
Happy birthday! I hope you have a wonderful day with your family. \
Could you please check whether the document was signed by everyone? \
The children are playing in the garden while we are cooking. \
I have been thinking about our conversation and I believe you are right. \
We need to discuss the budget before the end of the month. \
Unfortunately the restaurant is closed on Mondays, maybe another day. \
Good morning, did you sleep well? Breakfast is ready in the kitchen. \
I just arrived at the airport, the flight was comfortable and quiet.";

const DE: &str = "Hallo, kommst du heute Abend auch zu der Feier? Ich glaube sie beginnt um acht. \
Danke für deine Nachricht, ich rufe dich so schnell wie möglich zurück. \
Kannst du mir bitte die Adresse vom Restaurant schicken? Wir sind schon unterwegs. \
Ich weiß nicht was passiert ist, aber das Treffen wurde auf morgen verschoben. \
Sag mir bitte Bescheid, wenn du noch etwas aus dem Laden brauchst. \
Es war wirklich schön dich gestern zu sehen, das sollten wir bald wiederholen. \
Das Wetter ist heute wunderbar, lass uns nach der Arbeit spazieren gehen. \
Hast du den Bericht fertig? Die Frist endet am Freitag Nachmittag. \
Entschuldigung für die Verspätung, der Zug hatte leider Verspätung. \
Vergiss nicht Milch, Brot und etwas Gemüse für das Abendessen zu kaufen.";

/// A phone-sized layout: 1080 px wide, keys 108×160 px.
fn layout(rows: &[&str], offsets: &[f32]) -> Layout {
    let (kw, kh) = (108.0, 160.0);
    let mut keys = Vec::new();
    for (r, row) in rows.iter().enumerate() {
        for (i, ch) in row.chars().enumerate() {
            let x = (offsets[r] + i as f32) * kw;
            keys.push(Key {
                ch,
                rect: Rect::new(x, r as f32 * kh, kw, kh),
            });
        }
    }
    Layout::new(keys)
}

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }

    fn gauss(&mut self) -> f32 {
        let (u, v) = (self.next().max(1e-12), self.next());
        ((-2.0 * u.ln()).sqrt() * (2.0 * std::f64::consts::PI * v).cos()) as f32
    }
}

fn pct(v: &mut [Duration], p: f64) -> Duration {
    if v.is_empty() {
        return Duration::ZERO;
    }
    v.sort();
    v[((v.len() as f64 - 1.0) * p).round() as usize]
}

fn rss_kb() -> u64 {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|s| {
            s.lines()
                .find(|l| l.starts_with("VmRSS:"))
                .and_then(|l| l.split_whitespace().nth(1)?.parse().ok())
        })
        .unwrap_or(0)
}

fn arg(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let langs = arg(&args, "--langs").unwrap_or_else(|| "en,de".into());
    let noise: f32 = arg(&args, "--noise")
        .and_then(|v| v.parse().ok())
        .unwrap_or(0.25);
    let rounds: usize = arg(&args, "--rounds")
        .and_then(|v| v.parse().ok())
        .unwrap_or(3);
    let learn = args.iter().any(|a| a == "--learn");
    let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("data");

    let codes: Vec<&str> = langs.split(',').collect();
    for c in &codes {
        let t = Instant::now();
        let d = shell_keyboard::Dictionary::load(&data.join(format!("{c}.dict"))).expect("load");
        println!(
            "load {c}: {:?} ({} words, {:.1} MB in memory)",
            t.elapsed(),
            d.len(),
            d.memory_bytes() as f64 / 1e6
        );
    }
    let rss0 = rss_kb();
    let mut e = Engine::new(&data);
    let t = Instant::now();
    e.set_languages(&codes).expect("languages");
    println!(
        "engine with {codes:?}: loaded in {:?}, RSS +{:.1} MB, dictionaries {:.1} MB",
        t.elapsed(),
        (rss_kb() - rss0) as f64 / 1024.0,
        e.memory_bytes() as f64 / 1e6
    );

    let mut texts = vec![(
        "en",
        EN,
        layout(&["qwertyuiop", "asdfghjkl", "zxcvbnm"], &[0.0, 0.5, 1.5]),
    )];
    if codes.contains(&"de") {
        texts.push((
            "de",
            DE,
            layout(&["qwertzuiopü", "asdfghjklöä", "yxcvbnm"], &[0.0, 0.0, 1.5]),
        ));
    }
    let mut rng = Rng(0x2545f4914f6cdd1d);
    let (mut sug, mut pred, mut glide) = (Vec::new(), Vec::new(), Vec::new());
    let mut slow: Vec<(Duration, String)> = Vec::new();
    for (lang, text, lay) in &texts {
        if !codes.contains(lang) {
            continue;
        }
        e.set_layout(Some(lay.clone()));
        let kw = lay.key_width();
        let (mut words, mut typed_ok, mut final_ok, mut damaged, mut fixed, mut predicted) =
            (0, 0, 0, 0, 0, 0);
        let mut misses: Vec<String> = Vec::new();
        let (mut glide_n, mut glide_ok) = (0, 0);
        for _ in 0..rounds {
            let mut before = String::new();
            for raw in text.split_whitespace() {
                let word: String = raw
                    .trim_matches(|c: char| !c.is_alphanumeric() && c != '\'')
                    .to_string();
                let punct = &raw[raw.find(&word).map_or(raw.len(), |i| i + word.len())..];
                let (ctx, _) = Context::split(&before);
                // next-word prediction before typing
                let t = Instant::now();
                let p = e.predict_next(&ctx, Field::Normal);
                pred.push(t.elapsed());
                if p.iter().any(|c| c.word == word) {
                    predicted += 1;
                }
                // type it with noisy taps
                let mut input = Input::new();
                let mut letters = 0;
                for ch in word.chars() {
                    if let Some((cx, cy)) = lay.center(ch) {
                        let (x, y) = (
                            cx + rng.gauss() * noise * kw,
                            cy + rng.gauss() * noise * lay.key_height(),
                        );
                        let hit = lay.key_at(x, y).unwrap_or(ch);
                        let hit = if ch.is_uppercase() {
                            hit.to_uppercase().next().unwrap_or(hit)
                        } else {
                            hit
                        };
                        input.push(hit, Some((x, y)));
                        letters += 1;
                    } else {
                        input.push(ch, None);
                    }
                    let t = Instant::now();
                    let _ = e.suggest(&input, &ctx, Field::Normal);
                    sug.push(t.elapsed());
                    slow.push((
                        t.elapsed(),
                        format!("{:?} after {:?}", input.text(), ctx.prev),
                    ));
                }
                let c = e.suggest(&input, &ctx, Field::Normal);
                let typed = input.text();
                let committed = match c.first() {
                    Some(c) if c.autocorrect => c.word.clone(),
                    _ => typed.clone(),
                };
                words += 1;
                let tok = typed == word;
                let fok = committed == word;
                typed_ok += tok as usize;
                final_ok += fok as usize;
                damaged += (tok && !fok) as usize;
                fixed += (!tok && fok) as usize;
                if !fok && misses.len() < 25 {
                    misses.push(format!("{word}: typed {typed} → {committed}"));
                }
                if learn {
                    e.learn_commit(&ctx, &committed);
                }
                // glide the same word (letters only, 2+ keys)
                if letters >= 2 && letters == word.chars().count() {
                    let path = ideal_path(lay, &word);
                    let mut pts = Vec::new();
                    for w in path.windows(2) {
                        for s in 0..6 {
                            let t = s as f32 / 6.0;
                            pts.push((
                                w[0].0 + (w[1].0 - w[0].0) * t + rng.gauss() * 0.15 * kw,
                                w[0].1 + (w[1].1 - w[0].1) * t + rng.gauss() * 0.15 * kw,
                            ));
                        }
                    }
                    pts.push(*path.last().unwrap());
                    let t = Instant::now();
                    let g = e.decode_gesture(&pts, &ctx);
                    glide.push(t.elapsed());
                    glide_n += 1;
                    if g.first()
                        .is_some_and(|c| c.word.to_lowercase() == word.to_lowercase())
                    {
                        glide_ok += 1;
                    }
                }
                before.push_str(&committed);
                before.push_str(punct);
                before.push(' ');
            }
        }
        let pc = |n: usize| 100.0 * n as f64 / words.max(1) as f64;
        println!(
            "{lang}: {words} words, noise σ={noise} key: typed correctly {:.1}%, after autocorrect {:.1}% \
             (fixed {fixed}, damaged {damaged}); next word predicted in top 3: {:.1}%; glide top-1 {:.1}% of {glide_n}",
            pc(typed_ok),
            pc(final_ok),
            pc(predicted),
            100.0 * glide_ok as f64 / glide_n.max(1) as f64
        );
        for m in &misses {
            println!("    {m}");
        }
    }
    println!(
        "suggest per key: n={} p50 {:?} p99 {:?} max {:?}",
        sug.len(),
        pct(&mut sug, 0.5),
        pct(&mut sug, 0.99),
        pct(&mut sug, 1.0)
    );
    slow.sort_by_key(|e| std::cmp::Reverse(e.0));
    if args.iter().any(|a| a == "--slowest") {
        for (d, t) in slow.iter().take(12) {
            println!("    slow: {d:?} {t}");
        }
    }
    println!(
        "predict_next: n={} p50 {:?} p99 {:?}",
        pred.len(),
        pct(&mut pred, 0.5),
        pct(&mut pred, 0.99)
    );
    if !glide.is_empty() {
        println!(
            "decode_gesture: n={} p50 {:?} p99 {:?}",
            glide.len(),
            pct(&mut glide, 0.5),
            pct(&mut glide, 0.99)
        );
    }
}
