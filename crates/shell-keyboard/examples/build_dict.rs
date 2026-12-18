//! Converts an AOSP LatinIME word list (`*_wordlist.combined[.gz]`) and,
//! optionally, a Tatoeba sentence export (`<lang>_sentences.tsv`, decompressed)
//! into an shell-keyboard `.dict` file.
//!
//! ```text
//! cargo run --release -p shell-keyboard --example build_dict -- \
//!     --wordlist en_wordlist.combined.gz --locale en --out data/en.dict \
//!     [--sentences eng_sentences.tsv] [--max-words 200000]
//! ```
//!
//! Unigram costs come from the word list's frequency rank (Zipf: p ≈ 0.1 / rank).
//! Next-word lists come from the sentences: for each word, the most frequent
//! followers with p(next | word); the sentence-start list likewise.

use std::collections::HashMap;
use std::io::BufRead;

use shell_keyboard::{DictionaryBuilder, WordFlags, is_word_char};

struct Entry {
    word: String,
    f: u32,
    flags: WordFlags,
    whitelist: Option<String>,
}

fn arg(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

/// Inflates a gzip file (single member).
fn gunzip(data: &[u8]) -> Result<Vec<u8>, String> {
    if data.len() < 18 || data[0] != 0x1f || data[1] != 0x8b || data[2] != 8 {
        return Err("not a gzip file".into());
    }
    let flg = data[3];
    let mut pos = 10;
    if flg & 4 != 0 {
        let xlen = u16::from_le_bytes([data[pos], data[pos + 1]]) as usize;
        pos += 2 + xlen;
    }
    for bit in [8u8, 16] {
        if flg & bit != 0 {
            while *data.get(pos).ok_or("truncated header")? != 0 {
                pos += 1;
            }
            pos += 1;
        }
    }
    if flg & 2 != 0 {
        pos += 2;
    }
    miniz_oxide::inflate::decompress_to_vec_with_limit(
        data.get(pos..).ok_or("truncated")?,
        512 << 20,
    )
    .map_err(|e| format!("inflate: {e:?}"))
}

fn parse_wordlist(text: &str) -> (String, Vec<Entry>) {
    let mut description = String::new();
    let mut out: Vec<Entry> = Vec::new();
    for line in text.lines() {
        if line.starts_with("dictionary=") {
            for f in line.split(',') {
                if let Some(d) = f.strip_prefix("description=") {
                    description = d.to_string();
                }
            }
        } else if let Some(rest) = line.strip_prefix(" word=") {
            let mut fields = rest.split(',');
            let word = fields.next().unwrap_or("").to_string();
            let mut e = Entry {
                word,
                f: 0,
                flags: WordFlags::default(),
                whitelist: None,
            };
            for kv in fields {
                let (k, v) = kv.split_once('=').unwrap_or((kv, ""));
                match k {
                    "f" => e.f = v.parse().unwrap_or(0),
                    "flags" => {
                        if v.contains("nonword") {
                            e.flags.not_a_word = true;
                        }
                        if v.contains("offensive") {
                            e.flags.offensive = true;
                        }
                    }
                    "not_a_word" => e.flags.not_a_word |= v == "true",
                    "possibly_offensive" => e.flags.offensive |= v == "true",
                    "whitelist" => e.whitelist = Some(v.to_string()),
                    _ => {}
                }
            }
            if e.f == 0 && !e.flags.not_a_word {
                e.flags.offensive = true; // f=0 marks profanity in these lists
            }
            out.push(e);
        } else if let Some(rest) = line.strip_prefix("  shortcut=")
            && let Some((target, f)) = rest.rsplit_once(",f=")
            && f == "whitelist"
            && let Some(e) = out.last_mut()
        {
            e.whitelist = Some(target.to_string());
        }
    }
    (description, out)
}

fn valid_word(w: &str) -> bool {
    !w.is_empty()
        && w.chars().count() <= 48
        && w.chars().all(is_word_char)
        && w.chars().any(char::is_alphabetic)
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let (Some(wordlist), Some(locale), Some(out)) = (
        arg(&args, "--wordlist"),
        arg(&args, "--locale"),
        arg(&args, "--out"),
    ) else {
        eprintln!(
            "usage: build_dict --wordlist FILE[.gz] --locale CODE --out FILE [--sentences TSV] [--max-words N]"
        );
        std::process::exit(2);
    };
    let max_words: usize = arg(&args, "--max-words")
        .and_then(|v| v.parse().ok())
        .unwrap_or(200_000);
    let raw = std::fs::read(&wordlist).expect("read word list");
    let raw = if wordlist.ends_with(".gz") {
        gunzip(&raw).expect("gunzip")
    } else {
        raw
    };
    let text = String::from_utf8_lossy(&raw);
    let (description, mut entries) = parse_wordlist(&text);
    entries.retain(|e| valid_word(&e.word));
    // keep one entry per word (highest frequency)
    entries.sort_by(|a, b| b.f.cmp(&a.f).then(a.word.cmp(&b.word)));
    let mut seen = std::collections::HashSet::new();
    entries.retain(|e| seen.insert(e.word.clone()));
    // cap: the most frequent real words, plus shortcut-only entries
    let mut real = 0usize;
    entries.retain(|e| {
        if e.flags.not_a_word {
            return e.whitelist.is_some();
        }
        real += 1;
        real <= max_words
    });

    // Zipf costs by rank among real words; ties share their average rank
    let reals: Vec<&Entry> = entries.iter().filter(|e| !e.flags.not_a_word).collect();
    let mut zipf = vec![0f32; reals.len()];
    let mut i = 0;
    while i < reals.len() {
        let mut j = i;
        while j < reals.len() && reals[j].f == reals[i].f {
            j += 1;
        }
        let rank = (i + j + 1) as f32 / 2.0;
        zipf[i..j].fill(rank.ln() + 10f32.ln());
        i = j;
    }
    let mut b = DictionaryBuilder::new(&locale);
    b.description(&description);

    let (mut heads, mut pairs, mut tri_heads) = (0, 0, 0);
    let mut unigram_counts: Option<(Vec<u32>, u64)> = None;
    if let Some(sent) = arg(&args, "--sentences") {
        let exact: HashMap<&str, usize> = reals
            .iter()
            .enumerate()
            .map(|(i, e)| (e.word.as_str(), i))
            .collect();
        let mut lower: HashMap<String, usize> = HashMap::new();
        for (i, e) in reals.iter().enumerate() {
            lower.entry(e.word.to_lowercase()).or_insert(i);
        }
        // the corpus' stock characters would otherwise dominate predictions
        let damped = ["Tom", "Mary", "Tom's", "Mary's", "Tomás", "Tomás's"];
        let resolve = |tok: &str| -> Option<usize> {
            if damped.contains(&tok) {
                return None;
            }
            exact
                .get(tok)
                .copied()
                .or_else(|| lower.get(&tok.to_lowercase()).copied())
        };
        const START: usize = (1 << 20) - 1;
        const NONE: usize = (1 << 20) - 2;
        assert!(reals.len() < NONE);
        let pack =
            |a: usize, b: usize, c: usize| ((a as u64) << 40) | ((b as u64) << 20) | c as u64;
        let mut counts: HashMap<u64, u32> = HashMap::new();
        let mut uni = vec![0u32; reals.len()];
        let mut uni_total = 0u64;
        let f = std::fs::File::open(&sent).expect("open sentences");
        let mut sentences = 0u64;
        for line in std::io::BufReader::new(f).lines() {
            let Ok(line) = line else { continue };
            let text = line
                .splitn(3, '\t')
                .nth(2)
                .unwrap_or(&line)
                .replace('\u{2019}', "'");
            sentences += 1;
            // (prev2, prev): None = unknown word in between
            let mut hist: (Option<usize>, Option<usize>) = (Some(NONE), Some(START));
            let mut tok = String::new();
            let mut flush = |tok: &mut String, hist: &mut (Option<usize>, Option<usize>)| {
                let t = tok.trim_matches(|c| c == '\'' || c == '-');
                if !t.is_empty() {
                    let id = resolve(t);
                    if let Some(n) = id {
                        uni[n] += 1;
                        uni_total += 1;
                        if let Some(p) = hist.1 {
                            *counts.entry(pack(NONE, p, n)).or_default() += 1;
                            if let Some(p2) = hist.0
                                && p2 != NONE
                            {
                                *counts.entry(pack(p2, p, n)).or_default() += 1;
                            }
                        }
                    }
                    *hist = if id.is_some() {
                        (hist.1, id)
                    } else {
                        (None, None)
                    };
                }
                tok.clear();
            };
            for c in text.chars() {
                if is_word_char(c) {
                    tok.push(c);
                } else {
                    flush(&mut tok, &mut hist);
                    if matches!(c, '.' | '!' | '?' | '…' | ';' | ':') {
                        hist = (Some(NONE), Some(START));
                    } else if matches!(c, '"' | '(' | ')' | '«' | '»' | '„' | '“' | '”') {
                        hist = (None, None);
                    }
                }
            }
            flush(&mut tok, &mut hist);
        }
        eprintln!(
            "{locale}: {sentences} sentences, {} n-gram keys",
            counts.len()
        );
        let mut by_head: HashMap<(usize, usize), Vec<(u32, usize)>> = HashMap::new();
        let mut totals: HashMap<(usize, usize), u32> = HashMap::new();
        for (&k, &c) in &counts {
            let (p2, p, n) = (
                (k >> 40) as usize,
                ((k >> 20) & 0xfffff) as usize,
                (k & 0xfffff) as usize,
            );
            *totals.entry((p2, p)).or_default() += c;
            if c >= 2 {
                by_head.entry((p2, p)).or_default().push((c, n));
            }
        }
        drop(counts);
        // trigram contexts: only the most frequent ones
        let mut tri_keys: Vec<((usize, usize), u32)> = totals
            .iter()
            .filter(|(k, t)| k.0 != NONE && **t >= 6)
            .map(|(k, t)| (*k, *t))
            .collect();
        tri_keys.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        tri_keys.truncate(80_000);
        let tri_keep: std::collections::HashSet<(usize, usize)> =
            tri_keys.into_iter().map(|e| e.0).collect();
        let name = |i: usize| {
            if i == START {
                None
            } else {
                Some(reals[i].word.as_str())
            }
        };
        let mut keys: Vec<(usize, usize)> = by_head.keys().copied().collect();
        keys.sort();
        for key in keys {
            let mut list = by_head.remove(&key).unwrap();
            let total = totals[&key] as f32;
            let (p2, p) = key;
            let trigram = p2 != NONE;
            if total < 4.0 || (trigram && !tri_keep.contains(&key)) {
                continue;
            }
            list.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
            // (long enough lists that a real-word typo's intended word is among them: "of our")
            list.truncate(if p == START {
                48
            } else if trigram {
                16
            } else {
                40
            });
            for (c, n) in list {
                let cost = -((c as f32 - 0.5) / total).ln();
                if trigram {
                    b.add_trigram(name(p2), &reals[p].word, &reals[n].word, cost);
                } else {
                    b.add_bigram(name(p), &reals[n].word, cost);
                }
                pairs += 1;
            }
            if trigram {
                tri_heads += 1;
            } else {
                heads += 1;
            }
        }
        unigram_counts = Some((uni, uni_total));
    }

    // unigram cost: the word list's rank mixed with the sentences' frequency
    for (i, e) in reals.iter().enumerate() {
        let p_list = (-zipf[i]).exp();
        let cost = match &unigram_counts {
            Some((uni, total)) => {
                let p_corpus = uni[i] as f32 / (*total as f32).max(1.0);
                -(0.5 * p_list + 0.5 * p_corpus).ln()
            }
            None => zipf[i],
        };
        b.add_word(&e.word, cost, e.flags);
    }
    let mut shortcuts = 0;
    // German: umlauts may be typed as ae/oe/ue ("fuer" → "für")
    if locale == "de" {
        let known: std::collections::HashSet<String> =
            reals.iter().map(|e| e.word.to_lowercase()).collect();
        for e in reals.iter().take(60_000) {
            if !e.word.contains(['ä', 'ö', 'ü', 'Ä', 'Ö', 'Ü']) {
                continue;
            }
            let t: String = e
                .word
                .chars()
                .flat_map(|c| match c {
                    'ä' => vec!['a', 'e'],
                    'ö' => vec!['o', 'e'],
                    'ü' => vec!['u', 'e'],
                    'Ä' => vec!['A', 'e'],
                    'Ö' => vec!['O', 'e'],
                    'Ü' => vec!['U', 'e'],
                    c => vec![c],
                })
                .collect();
            if !known.contains(&t.to_lowercase()) {
                b.add_shortcut(&t, &e.word);
                shortcuts += 1;
            }
        }
    }
    for e in &entries {
        if e.flags.not_a_word {
            b.add_word(&e.word, 25.5, e.flags);
        }
        if let Some(t) = &e.whitelist {
            b.add_shortcut(&e.word, t);
            shortcuts += 1;
        }
    }

    let bytes = b.to_bytes();
    std::fs::write(&out, &bytes).expect("write");
    eprintln!(
        "{locale}: {} words, {shortcuts} shortcuts, {heads}+{tri_heads} next-word lists ({pairs} entries), {} bytes",
        reals.len(),
        bytes.len()
    );
}
