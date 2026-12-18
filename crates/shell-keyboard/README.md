# shell-keyboard

Text prediction for the enzUI on-screen keyboard: word lists for 24 languages,
a touch model, typo correction, autocorrect decisions, next-word prediction,
learning from the user, and glide typing. Pure Rust; the only dependency is
`miniz_oxide`. Code comments and docs: `cargo doc -p shell-keyboard --open`.

## Using it

```rust
use shell_keyboard::{strip, Context, Engine, Field, Input, Key, Layout, Rect};

let mut engine = Engine::new("/usr/share/enzimos-mobile/keyboard");   // holds <lang>.dict
engine.set_languages(&["en", "de"])?;                        // ~40-60 ms per language
engine.load_user_model(&user_path);                          // false: missing/damaged, starts empty
engine.set_layout(Some(Layout::new(keys)));                  // letter keys + rects, once per layout

// per text field
let mut input = Input::new();

// on each letter key
input.push(ch, Some((x, y)));
let (ctx, _partial) = Context::split(text_before_cursor);   // context + word being typed
let cands = engine.suggest(&input, &ctx, field);
let [left, middle, right] = strip(&cands);                   // middle = best / autocorrection

// on backspace: input.pop() and suggest again

// on space / punctuation
let commit = match cands.first() {
    Some(c) if c.autocorrect => c.word.clone(),              // delete input.len() chars, commit this
    _ => input.text(),
};
if field.learns() { engine.learn_commit(&ctx, &commit); }
input.clear();
let next = engine.predict_next(&Context::from_text(text_before_cursor), field);

// backspace right after an autocorrection: restore the typed word, then
engine.reverted(&typed, &corrected);

// tapping a suggestion: replace the current word, then learn_commit(&ctx, &word)
// cursor placed inside a word: engine.corrections(word, &ctx)
// glide: engine.decode_gesture(&points, &ctx) -> first candidate has autocorrect = true
// "remove suggestion": engine.block(word); "add to dictionary": engine.learn_word(word)

engine.save_user_model(&user_path)?;                         // atomic; call on hide / every N commits
```

- `Context::split(before)` returns the context and the partial word at the end;
  `Context::from_text(before)` takes text that ends before the word being typed.
  `sentence_start` capitalises predictions; auto-capitalising taps is the UI's job,
  and the engine keeps the typed case pattern (`Hello` → `Hello`, `HELO` → `HELLO`).
- `Field::Password`, `Number`, `Email`, `Url` give no suggestions; `Name` and
  `Terminal` give suggestions without autocorrection. Only call `learn_*` where
  `Field::learns()` is true.
- `Input::from_word` (no touch points) works too; taps are then judged on built-in
  QWERTY / QWERTZ / AZERTY / Russian / Greek grids.
- `Engine` is `Send + Sync`; queries take `&self`, learning `&mut self`. One
  `suggest` costs well under a millisecond (numbers below), so the UI thread can
  call it directly; an `RwLock` on a worker thread works as well.

## How it works

- **Dictionaries** (`src/dict.rs`): words sorted by folded key (lower case, no
  accents, no apostrophes/hyphens: `Café`, `cafe` → `cafe`; `don't` → `dont`),
  front-coded and deflated; the trie is built at load time. Each word has a
  unigram cost; next-word lists after one word and after the most frequent
  two-word contexts; whitelisted shortcuts (`im` → `I'm`, `alot` → `a lot`,
  German `fuer` → `für`).
- **Touch model** (`src/layout.rs`, `src/search.rs`): a tap's cost for a letter is a
  Gaussian on the distance to that letter's key centre (σ = 0.5 key, relative to the
  nearest key). Weighted edit distance over the trie adds extra taps (cheaper next
  to the neighbouring keys or repeated), skipped letters (cheaper in double letters),
  swaps, and completions. Two passes (a tight one, then the full one bounded by the
  first's results), a beam around the best word, and a limit on errors per prefix
  keep it fast.
- **Ranking** (`src/engine.rs`): spatial cost + language-model cost. The language
  model mixes the unigram, the dictionary's next-word lists (one and two words back)
  and the user's history (fading counts of words, pairs and triples). Several
  languages are ranked together; a language gains weight as the user types it, and
  a language that does not know the previous word loses weight in that context.
- **Autocorrect**: only when the typed word is in no active dictionary and not in
  the user's words, does not look like a URL / e-mail / number / @mention / #tag /
  code, was not reverted to before, the correction is a full alignment within a
  spatial limit, and it beats the cost of an unknown word by a margin that grows
  for short words (1 letter: only case/shortcut fixes like `i` → `I`).
- **Learning** (`src/user.rs`): a typed word becomes known after two uses (or at
  once via `learn_word` / `reverted`). Counts halve every 4000 committed words;
  sizes are capped. The file is checksummed and written via temp file + rename;
  a damaged file is ignored.
- **Glide** (`src/gesture.rs`): SHARK²-style location + shape channels plus a path
  length term, against the 30,000 most frequent words of each language that start
  near the first touch and end near the last.

## Data

`data/<lang>.dict`, each loadable on its own:

| lang | MB | lang | MB | lang | MB | lang | MB |
|---|---|---|---|---|---|---|---|
| en | 1.58 | de | 1.74 | fr | 1.51 | es | 1.17 |
| it | 1.38 | pt_BR | 1.20 | pt_PT | 1.34 | nl | 0.99 |
| sv | 0.83 | da | 0.84 | nb | 0.65 | fi | 0.89 |
| pl | 0.83 | cs | 0.70 | ru | 1.68 | el | 0.88 |
| tr | 1.25 | ro | 0.47 | hr | 0.60 | lt | 0.81 |
| lv | 0.68 | sl | 0.19 | sr | 0.65 | he | 0.53 |

Total 23.4 MiB. `en` is AOSP's merged English list (US + GB). AOSP has no
Ukrainian or Hungarian list, so those are missing. Next-word data comes from
Tatoeba, whose coverage varies a lot (English, German, French, Italian, Russian,
Turkish, Spanish, Portuguese are good; Croatian, Slovenian, Latvian, Norwegian
are thin).

Regenerate (downloads into the given work directory, then rebuilds all files):

```sh
crates/shell-keyboard/build-dicts.sh ~/.cache/shell-keyboard-src
```

One language by hand:

```sh
cargo run --release -p shell-keyboard --example build_dict -- \
    --wordlist en_wordlist.combined.gz --locale en --out crates/shell-keyboard/data/en.dict \
    --sentences eng_sentences.tsv [--max-words 200000]
```

Licences (see `NOTICE`): AOSP LatinIME word lists, Apache-2.0; Tatoeba sentence
statistics, CC BY 2.0 FR (attribution in `NOTICE`; only counts are shipped).

## Checking

```sh
cargo test -p shell-keyboard                                    # unit + behaviour tests
cargo test -p shell-keyboard --release --test quality -- --nocapture   # hit rates
cargo run --release -p shell-keyboard --example bench -- --langs en,de [--noise 0.35] [--learn] [--slowest]
cargo run --release -p shell-keyboard --example demo -- en,de "see you tomorow" "I love "
```

Host numbers (x86-64 desktop, release build):

- `suggest` per key, simulated typing with touch noise σ = 0.25 key: en+de p50 54 µs,
  p99 0.63 ms, max 1.3 ms; en alone p50 28 µs, p99 0.17 ms.
- `predict_next` p99 < 30 µs; `decode_gesture` en+de p50 0.55 ms, p99 1.6 ms.
- Load: 37-72 ms per language (en 38, de 56, ru 68, el 72).
- Memory: en 11.6 MB, de 17.1 MB, ru 19.3 MB; en+de process RSS +16 MB after load.

Quality (`tests/quality`):

- Hand-written typo lists: en 98.1 % top-1 (155 typos), de 100 % (60);
  with en+de active together 97.4 % / 100 %. Zero autocorrections of the
  valid-word and literal lists (76 en, 53 de entries).
- Synthetic single errors of the 3000 most common words (adjacent slip, swap,
  missing or doubled letter, no touch points): en 94.1 % top-1 / 98.1 % top-3,
  de 93.2 % / 97.1 %; wrong autocorrections 4.3 % (mostly ambiguous cases).
- Simulated typing (bench, σ = 0.25 key, 27 % of words mistyped): word accuracy
  after autocorrect 96.4 % (en, with de active) / 98.1 % (en alone), 96.7 % (de);
  no correctly typed word was changed. Glide top-1 97-98 % en, 93 % de.

## Known weaknesses

- Real-word errors are never corrected (`out` for `our`), by design.
- Words missing from the AOSP lists are treated as unknown and may be corrected
  (`fir` → `for`); the lists also miss some common German nouns (`Mahl`).
- Phonetic misspellings that are not keyboard slips (`definately`, Russian
  `превет` → `привет`) are only found when cheap enough.
- No space-key slips other than missed spaces between two common words (`ofthe`).
- Next-word lists come from a small, stylised corpus (Tatoeba; the stock names
  Tom and Mary are filtered out).
- The glide decoder is a plain template matcher, tuned on synthetic paths only.
- Layout keys that fold to the same letter (QWERTZ `ü` and `u`) are not told apart
  by the touch model.
