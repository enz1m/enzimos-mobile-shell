//! Dictionaries: the `.dict` file format, its builder, and the in-memory trie.
//!
//! A `.dict` file is the 8-byte magic `ENZKBD01` followed by a zlib stream.
//! The stream holds the locale, the words in folded-key order (front-coded,
//! each with a quantised unigram cost and flags), whitelisted shortcuts
//! (`im` → `I'm`) and next-word lists after one or two words (with sentence
//! start as a pseudo-word).
//! The trie is built at load time from the sorted word list.

use std::collections::HashMap;
use std::sync::OnceLock;

use crate::bytes::{Reader, put_str, put_varint};
use crate::fold::{Folded, fold, fold_char, same_word_typed};

const MAGIC: &[u8; 8] = b"ENZKBD01";

/// Word is not a real word (only a shortcut source like `alot`): never valid, never suggested.
pub(crate) const F_NOT_A_WORD: u8 = 1;
/// Word is valid but only shown when typed exactly or learned.
pub(crate) const F_OFFENSIVE: u8 = 2;

/// Longest key the trie holds; longer words are kept for lookups only.
pub(crate) const MAX_KEY: usize = 48;

/// Marker for "sentence start" in next-word lists.
pub(crate) const START: u32 = u32::MAX;
/// Marker for "no word" (the first word of a bigram key).
pub(crate) const NONE: u32 = u32::MAX - 1;

fn key(prev2: u32, prev: u32) -> u64 {
    (u64::from(prev2) << 32) | u64::from(prev)
}

/// Errors from reading a dictionary.
#[derive(Debug)]
pub enum DictError {
    /// The file could not be read.
    Io(std::io::Error),
    /// The data is not a valid `.dict` file.
    Format(&'static str),
}

impl std::fmt::Display for DictError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DictError::Io(e) => write!(f, "dictionary I/O error: {e}"),
            DictError::Format(m) => write!(f, "bad dictionary: {m}"),
        }
    }
}

impl std::error::Error for DictError {}

/// Flags of a dictionary word.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WordFlags {
    /// Not a word, only a shortcut source (`alot` → `a lot`).
    pub not_a_word: bool,
    /// A valid word that is never suggested unless typed exactly.
    pub offensive: bool,
}

impl WordFlags {
    fn bits(self) -> u8 {
        (if self.not_a_word { F_NOT_A_WORD } else { 0 })
            | (if self.offensive { F_OFFENSIVE } else { 0 })
    }
}

/// Builds a `.dict` file from words, shortcuts and next-word lists.
///
/// Costs are negative natural-log probabilities (smaller is more likely),
/// stored with 0.1 precision up to 25.5.
#[derive(Default)]
pub struct DictionaryBuilder {
    locale: String,
    description: String,
    words: HashMap<String, (f32, u8)>,
    shortcuts: Vec<(String, String)>,
    bigrams: Vec<(Option<String>, String, f32)>,
    trigrams: Vec<(Option<String>, String, String, f32)>,
}

fn quantize(cost: f32) -> u8 {
    (cost * 10.0).round().clamp(0.0, 255.0) as u8
}

pub(crate) fn dequantize(q: u8) -> f32 {
    f32::from(q) * 0.1
}

impl DictionaryBuilder {
    /// A builder for `locale` (e.g. `en`, `pt_BR`).
    pub fn new(locale: &str) -> Self {
        Self {
            locale: locale.to_string(),
            ..Default::default()
        }
    }

    /// Sets the human-readable name.
    pub fn description(&mut self, d: &str) -> &mut Self {
        self.description = d.to_string();
        self
    }

    /// Adds a word with its unigram cost (-ln p). A repeated word keeps the lower cost.
    pub fn add_word(&mut self, surface: &str, cost: f32, flags: WordFlags) -> &mut Self {
        if surface.is_empty() {
            return self;
        }
        let e = self
            .words
            .entry(surface.to_string())
            .or_insert((cost, flags.bits()));
        if cost < e.0 {
            e.0 = cost;
        }
        e.1 &= flags.bits() | !F_NOT_A_WORD; // a real occurrence makes it a word
        e.1 |= flags.bits() & F_OFFENSIVE;
        self
    }

    /// Adds an always-correct mapping (`im` → `I'm`, `alot` → `a lot`).
    pub fn add_shortcut(&mut self, from: &str, to: &str) -> &mut Self {
        self.shortcuts.push((from.to_string(), to.to_string()));
        self
    }

    /// Adds a next-word entry: `next` follows `prev` (or starts a sentence when `None`)
    /// with conditional cost -ln p(next | prev).
    pub fn add_bigram(&mut self, prev: Option<&str>, next: &str, cost: f32) -> &mut Self {
        self.bigrams
            .push((prev.map(str::to_string), next.to_string(), cost));
        self
    }

    /// Adds a next-word entry after two words: `next` follows `prev2 prev`
    /// (`prev2` is `None` when `prev` starts a sentence), cost -ln p(next | prev2 prev).
    pub fn add_trigram(
        &mut self,
        prev2: Option<&str>,
        prev: &str,
        next: &str,
        cost: f32,
    ) -> &mut Self {
        self.trigrams.push((
            prev2.map(str::to_string),
            prev.to_string(),
            next.to_string(),
            cost,
        ));
        self
    }

    /// Serialises to the `.dict` format.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = MAGIC.to_vec();
        out.extend(miniz_oxide::deflate::compress_to_vec_zlib(
            &self.payload(),
            9,
        ));
        out
    }

    /// Builds the in-memory dictionary directly.
    pub fn build(&self) -> Dictionary {
        Dictionary::parse(&self.payload()).expect("builder output is valid")
    }

    fn payload(&self) -> Vec<u8> {
        let mut shortcut_sources: Vec<&str> = self
            .shortcuts
            .iter()
            .map(|(f, _)| f.as_str())
            .filter(|f| !self.words.contains_key(*f))
            .collect();
        shortcut_sources.sort();
        shortcut_sources.dedup();
        let mut words: Vec<(String, &str, f32, u8)> = self
            .words
            .iter()
            .map(|(w, &(c, f))| (fold(w), w.as_str(), c, f))
            .chain(
                shortcut_sources
                    .iter()
                    .map(|w| (fold(w), *w, 25.5, F_NOT_A_WORD)),
            )
            .collect();
        words.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(b.1)));
        let ids: HashMap<&str, u32> = words
            .iter()
            .enumerate()
            .map(|(i, w)| (w.1, i as u32))
            .collect();

        let mut p = Vec::new();
        put_str(&mut p, &self.locale);
        put_str(&mut p, &self.description);
        put_varint(&mut p, words.len() as u64);
        let mut prev: &[u8] = &[];
        for (_, w, c, f) in &words {
            let b = w.as_bytes();
            let mut shared = prev.iter().zip(b).take_while(|(x, y)| x == y).count();
            while !w.is_char_boundary(shared) {
                shared -= 1;
            }
            put_varint(&mut p, shared as u64);
            put_varint(&mut p, (b.len() - shared) as u64);
            p.extend_from_slice(&b[shared..]);
            p.push(quantize(*c));
            p.push(*f);
            prev = b;
        }

        let sc: Vec<(u32, &str)> = self
            .shortcuts
            .iter()
            .filter_map(|(f, t)| Some((*ids.get(f.as_str())?, t.as_str())))
            .collect();
        put_varint(&mut p, sc.len() as u64);
        for (id, t) in sc {
            put_varint(&mut p, u64::from(id));
            put_str(&mut p, t);
        }

        // next-word lists keyed by (prev2, prev); prev2 = NONE for bigrams
        let id_of = |w: &Option<String>| -> Option<u32> {
            match w {
                None => Some(START),
                Some(p) => ids.get(p.as_str()).copied(),
            }
        };
        let mut heads: HashMap<(u32, u32), Vec<(u32, u8)>> = HashMap::new();
        for (prev, next, cost) in &self.bigrams {
            if let (Some(pid), Some(&nid)) = (id_of(prev), ids.get(next.as_str())) {
                heads
                    .entry((NONE, pid))
                    .or_default()
                    .push((nid, quantize(*cost)));
            }
        }
        for (prev2, prev, next, cost) in &self.trigrams {
            if let (Some(p2), Some(&p1), Some(&nid)) =
                (id_of(prev2), ids.get(prev.as_str()), ids.get(next.as_str()))
            {
                heads
                    .entry((p2, p1))
                    .or_default()
                    .push((nid, quantize(*cost)));
            }
        }
        let mut keys: Vec<(u32, u32)> = heads.keys().copied().collect();
        keys.sort();
        put_varint(&mut p, keys.len() as u64);
        let code = |id: u32| match id {
            NONE => 0,
            START => 1,
            i => u64::from(i) + 2,
        };
        for k in keys {
            let list = heads.get_mut(&k).unwrap();
            list.sort_by_key(|e| (e.1, e.0));
            list.dedup_by_key(|e| e.0);
            put_varint(&mut p, code(k.0));
            put_varint(&mut p, code(k.1));
            put_varint(&mut p, list.len() as u64);
            for (n, c) in list.iter() {
                put_varint(&mut p, u64::from(*n));
                p.push(*c);
            }
        }
        p
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Node {
    pub first_child: u32,
    pub term_start: u32,
    pub n_children: u8,
    pub term_len: u8,
    pub sym: u8,
    /// Lowest quantised cost of a suggestible word in this subtree (255: none).
    pub best: u8,
}

/// A word list for one language with its trie, shortcuts and next-word lists.
///
/// Load it with [`Dictionary::load`] or [`Dictionary::from_bytes`], or make one with
/// [`DictionaryBuilder`]. Immutable once loaded; `Send + Sync`.
pub struct Dictionary {
    locale: String,
    description: String,
    text: String,
    offs: Vec<u32>,
    pub(crate) cost: Vec<u8>,
    pub(crate) flags: Vec<u8>,
    /// Symbol → folded character.
    pub(crate) alphabet: Vec<char>,
    /// Symbol of each character in the Basic Multilingual Plane (`NO_SYM`: none).
    bmp_sym: Box<[u8]>,
    sym_map: HashMap<char, u8>,
    pub(crate) nodes: Vec<Node>,
    shortcuts: HashMap<u32, String>,
    heads: HashMap<u64, (u32, u32)>,
    nexts: Vec<(u32, u8)>,
    gesture: OnceLock<Vec<GestureWord>>,
}

/// A word prepared for glide matching: its folded characters.
pub(crate) struct GestureWord {
    pub id: u32,
    pub chars: Box<[char]>,
}

const NO_SYM: u8 = 255;

impl Dictionary {
    /// Reads a `.dict` file.
    pub fn load(path: &std::path::Path) -> Result<Self, DictError> {
        let data = std::fs::read(path).map_err(DictError::Io)?;
        Self::from_bytes(&data)
    }

    /// Parses `.dict` data.
    pub fn from_bytes(data: &[u8]) -> Result<Self, DictError> {
        if data.len() < MAGIC.len() || &data[..MAGIC.len()] != MAGIC {
            return Err(DictError::Format("missing magic"));
        }
        let payload = miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(
            &data[MAGIC.len()..],
            256 << 20,
        )
        .map_err(|_| DictError::Format("bad compressed data"))?;
        Self::parse(&payload).ok_or(DictError::Format("truncated or inconsistent data"))
    }

    fn parse(p: &[u8]) -> Option<Self> {
        let mut r = Reader::new(p);
        let locale = r.str()?.to_string();
        let description = r.str()?.to_string();
        let n = r.len(8 << 20)?;
        let mut text = String::with_capacity(n * 9);
        let mut offs = Vec::with_capacity(n + 1);
        let mut cost = Vec::with_capacity(n);
        let mut flags = Vec::with_capacity(n);
        offs.push(0u32);
        let mut prev_start = 0usize;
        for _ in 0..n {
            let shared = r.len(1 << 16)?;
            let rest = r.len(1 << 16)?;
            let start = text.len();
            if shared > start - prev_start {
                return None;
            }
            let prefix_end = prev_start + shared;
            if !text.is_char_boundary(prefix_end) {
                return None;
            }
            text.extend_from_within(prev_start..prefix_end);
            text.push_str(std::str::from_utf8(r.bytes(rest)?).ok()?);
            if text.len() > u32::MAX as usize {
                return None;
            }
            offs.push(text.len() as u32);
            cost.push(r.u8()?);
            flags.push(r.u8()?);
            prev_start = start;
        }

        let nsc = r.len(n)?;
        let mut shortcuts = HashMap::with_capacity(nsc);
        for _ in 0..nsc {
            let id = r.len(n.saturating_sub(1))? as u32;
            shortcuts.insert(id, r.str()?.to_string());
        }

        let nheads = r.len(8 << 20)?;
        let mut heads = HashMap::with_capacity(nheads);
        let mut nexts = Vec::new();
        let decode = |c: usize| -> Option<u32> {
            match c {
                0 => Some(NONE),
                1 => Some(START),
                c if c - 2 < n => Some((c - 2) as u32),
                _ => None,
            }
        };
        for _ in 0..nheads {
            let p2 = decode(r.len(n + 1)?)?;
            let p1 = decode(r.len(n + 1)?)?;
            if p1 == NONE {
                return None;
            }
            let k = r.len(1 << 16)?;
            if n == 0 && k > 0 {
                return None;
            }
            let start = nexts.len() as u32;
            for _ in 0..k {
                let id = r.len(n.saturating_sub(1))? as u32;
                nexts.push((id, r.u8()?));
            }
            heads.insert(key(p2, p1), (start, k as u32));
        }

        let mut d = Dictionary {
            locale,
            description,
            text,
            offs,
            cost,
            flags,
            alphabet: Vec::new(),
            bmp_sym: vec![NO_SYM; 0x10000].into_boxed_slice(),
            sym_map: HashMap::new(),
            nodes: Vec::new(),
            shortcuts,
            heads,
            nexts,
            gesture: OnceLock::new(),
        };
        d.build_trie()?;
        Some(d)
    }

    fn build_trie(&mut self) -> Option<()> {
        let n = self.cost.len();
        // fold every word once into a flat buffer
        let mut keys: Vec<char> = Vec::with_capacity(self.text.len());
        let mut koffs: Vec<u32> = Vec::with_capacity(n + 1);
        koffs.push(0);
        let mut counts: HashMap<char, u32> = HashMap::new();
        let mut bmp_counts = vec![0u32; 0x10000];
        for i in 0..n {
            let w = &self.text[self.offs[i] as usize..self.offs[i + 1] as usize];
            for c in w.chars() {
                match fold_char(c) {
                    Folded::Skip => {}
                    Folded::One(a) => keys.push(a),
                    Folded::Two(a, b) => {
                        keys.push(a);
                        keys.push(b);
                    }
                }
            }
            koffs.push(keys.len() as u32);
        }
        for &c in &keys {
            if (c as u32) < 0x10000 {
                bmp_counts[c as usize] += 1;
            } else {
                *counts.entry(c).or_default() += 1;
            }
        }
        let mut by_count: Vec<(u32, char)> = counts.into_iter().map(|(c, k)| (k, c)).collect();
        by_count.extend(
            bmp_counts
                .iter()
                .enumerate()
                .filter(|(_, k)| **k > 0)
                .filter_map(|(c, k)| Some((*k, char::from_u32(c as u32)?))),
        );
        by_count.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
        by_count.truncate(NO_SYM as usize);
        for (i, &(_, c)) in by_count.iter().enumerate() {
            self.alphabet.push(c);
            if (c as u32) < 0x10000 {
                self.bmp_sym[c as usize] = i as u8;
            } else {
                self.sym_map.insert(c, i as u8);
            }
        }
        let syms: Vec<u8> = keys
            .iter()
            .map(|&c| self.sym_of(c).unwrap_or(NO_SYM))
            .collect();
        let key = |i: usize| &syms[koffs[i] as usize..koffs[i + 1] as usize];
        let chars = |i: usize| &keys[koffs[i] as usize..koffs[i + 1] as usize];

        // words must come in folded-key order; ids are positions
        for i in 1..n {
            if chars(i - 1) > chars(i) {
                return None;
            }
        }
        // words whose key cannot go in the trie (too long, empty, rare symbol)
        let in_trie = |i: usize| {
            let k = key(i);
            !k.is_empty() && k.len() <= MAX_KEY && !k.contains(&NO_SYM)
        };
        let suggestible = |i: usize| self.flags[i] & (F_NOT_A_WORD | F_OFFENSIVE) == 0;

        let order: Vec<u32> = (0..n as u32).filter(|&i| in_trie(i as usize)).collect();
        let mut nodes = vec![Node {
            first_child: 0,
            term_start: 0,
            n_children: 0,
            term_len: 0,
            sym: 0,
            best: 255,
        }];
        // explicit stack: (node index, range in `order`, depth)
        let mut stack: Vec<(u32, usize, usize, usize)> = vec![(0, 0, order.len(), 0)];
        let mut groups: Vec<(u8, usize, usize, u8)> = Vec::new();
        while let Some((node, lo, hi, depth)) = stack.pop() {
            let mut i = lo;
            while i < hi && key(order[i] as usize).len() == depth {
                i += 1;
            }
            if i > lo {
                let nd = &mut nodes[node as usize];
                nd.term_start = order[lo];
                nd.term_len = (i - lo).min(255) as u8;
                // terms of one key are consecutive ids since `order` skips none inside a key
            }
            groups.clear();
            let mut g = i;
            while g < hi {
                let s = key(order[g] as usize)[depth];
                let mut e = g;
                let mut best = 255u8;
                while e < hi && key(order[e] as usize)[depth] == s {
                    let id = order[e] as usize;
                    if suggestible(id) {
                        best = best.min(self.cost[id]);
                    }
                    e += 1;
                }
                groups.push((s, g, e, best));
                g = e;
            }
            if groups.is_empty() {
                continue;
            }
            groups.sort_by_key(|g| g.3);
            let first = nodes.len() as u32;
            {
                let nd = &mut nodes[node as usize];
                nd.first_child = first;
                nd.n_children = groups.len() as u8; // at most 255 symbols
            }
            for &(s, glo, ghi, best) in groups.iter() {
                let idx = nodes.len() as u32;
                nodes.push(Node {
                    first_child: 0,
                    term_start: 0,
                    n_children: 0,
                    term_len: 0,
                    sym: s,
                    best,
                });
                stack.push((idx, glo, ghi, depth + 1));
            }
        }
        // the root's best covers everything
        nodes[0].best = nodes[1..]
            .iter()
            .take(nodes[0].n_children as usize)
            .map(|n| n.best)
            .min()
            .unwrap_or(255);
        nodes.shrink_to_fit();
        self.nodes = nodes;
        Some(())
    }

    /// The locale code, e.g. `en` or `pt_BR`.
    pub fn locale(&self) -> &str {
        &self.locale
    }

    /// The human-readable language name.
    pub fn description(&self) -> &str {
        &self.description
    }

    /// Number of words (including shortcut-only entries).
    pub fn len(&self) -> usize {
        self.cost.len()
    }

    /// Whether the dictionary has no words.
    pub fn is_empty(&self) -> bool {
        self.cost.is_empty()
    }

    /// Approximate heap memory in bytes.
    pub fn memory_bytes(&self) -> usize {
        self.text.capacity()
            + self.offs.capacity() * 4
            + self.cost.capacity() * 2
            + self.bmp_sym.len()
            + self.nodes.capacity() * std::mem::size_of::<Node>()
            + self.nexts.capacity() * 8
            + self.heads.capacity() * 16
            + self
                .shortcuts
                .values()
                .map(|s| s.capacity() + 40)
                .sum::<usize>()
    }

    /// The real words (not shortcut-only entries) with their unigram cost (-ln p).
    pub fn words(&self) -> impl Iterator<Item = (&str, f32)> + '_ {
        (0..self.len() as u32)
            .filter(|&i| self.is_word(i))
            .map(|i| (self.word(i), self.unigram(i)))
    }

    pub(crate) fn word(&self, id: u32) -> &str {
        &self.text[self.offs[id as usize] as usize..self.offs[id as usize + 1] as usize]
    }

    pub(crate) fn unigram(&self, id: u32) -> f32 {
        dequantize(self.cost[id as usize])
    }

    pub(crate) fn sym_of(&self, c: char) -> Option<u8> {
        if (c as u32) < 0x10000 {
            let s = self.bmp_sym[c as usize];
            (s != NO_SYM).then_some(s)
        } else {
            self.sym_map.get(&c).copied()
        }
    }

    pub(crate) fn children(&self, node: u32) -> std::ops::Range<u32> {
        let n = &self.nodes[node as usize];
        n.first_child..n.first_child + u32::from(n.n_children)
    }

    pub(crate) fn terms(&self, node: u32) -> std::ops::Range<u32> {
        let n = &self.nodes[node as usize];
        n.term_start..n.term_start + u32::from(n.term_len)
    }

    /// Folded key of `word` as symbols; `None` if a character is not in this alphabet.
    pub(crate) fn key_syms(&self, word: &str, out: &mut Vec<u8>) -> bool {
        out.clear();
        for c in word.chars() {
            let (a, b) = match fold_char(c) {
                Folded::Skip => continue,
                Folded::One(a) => (a, None),
                Folded::Two(a, b) => (a, Some(b)),
            };
            for c in std::iter::once(a).chain(b) {
                match self.sym_of(c) {
                    Some(s) => out.push(s),
                    None => return false,
                }
            }
        }
        !out.is_empty()
    }

    /// The trie node for a folded key.
    pub(crate) fn find_node(&self, word: &str) -> Option<u32> {
        let mut syms = Vec::with_capacity(word.len());
        if !self.key_syms(word, &mut syms) || syms.len() > MAX_KEY {
            return None;
        }
        let mut node = 0u32;
        'outer: for &s in &syms {
            for c in self.children(node) {
                if self.nodes[c as usize].sym == s {
                    node = c;
                    continue 'outer;
                }
            }
            return None;
        }
        Some(node)
    }

    /// Word ids sharing the folded key of `word`.
    pub(crate) fn same_key(&self, word: &str) -> std::ops::Range<u32> {
        match self.find_node(word) {
            Some(n) => self.terms(n),
            None => 0..0,
        }
    }

    /// Exact surface lookup.
    pub(crate) fn lookup(&self, word: &str) -> Option<u32> {
        self.same_key(word).find(|&i| self.word(i) == word)
    }

    /// Case-insensitive lookup preferring the exact form (for context words).
    pub(crate) fn lookup_ci(&self, word: &str) -> Option<u32> {
        let ids = self.same_key(word);
        if let Some(i) = ids.clone().find(|&i| self.word(i) == word) {
            return Some(i);
        }
        let lw = word.to_lowercase();
        ids.filter(|&i| self.flags[i as usize] & F_NOT_A_WORD == 0)
            .find(|&i| self.word(i).to_lowercase() == lw)
    }

    /// Whether `typed` is a valid word here (capitals a user may add are allowed).
    pub fn is_valid(&self, typed: &str) -> bool {
        self.same_key(typed).any(|i| {
            self.flags[i as usize] & F_NOT_A_WORD == 0 && same_word_typed(typed, self.word(i))
        })
    }

    pub(crate) fn is_suggestible(&self, id: u32) -> bool {
        self.flags[id as usize] & (F_NOT_A_WORD | F_OFFENSIVE) == 0
    }

    pub(crate) fn is_word(&self, id: u32) -> bool {
        self.flags[id as usize] & F_NOT_A_WORD == 0
    }

    pub(crate) fn shortcut(&self, id: u32) -> Option<&str> {
        self.shortcuts.get(&id).map(String::as_str)
    }

    /// Next-word list for `prev` (`START` for a sentence start), best first.
    pub(crate) fn nexts(&self, prev: u32) -> &[(u32, u8)] {
        self.nexts2(NONE, prev)
    }

    /// Next-word list after `prev2 prev` (`prev2` may be `START`), best first.
    pub(crate) fn nexts2(&self, prev2: u32, prev: u32) -> &[(u32, u8)] {
        match self.heads.get(&key(prev2, prev)) {
            Some(&(s, k)) => &self.nexts[s as usize..(s + k) as usize],
            None => &[],
        }
    }

    /// The most frequent suggestible words, for glide typing.
    pub(crate) fn gesture_words(&self) -> &[GestureWord] {
        self.gesture.get_or_init(|| {
            let mut ids: Vec<u32> = (0..self.len() as u32)
                .filter(|&i| self.is_suggestible(i) && self.word(i).chars().count() >= 2)
                .collect();
            ids.sort_by_key(|&i| self.cost[i as usize]);
            ids.truncate(30_000);
            ids.into_iter()
                .map(|id| GestureWord {
                    id,
                    chars: fold(self.word(id)).chars().collect(),
                })
                .collect()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Dictionary {
        let mut b = DictionaryBuilder::new("xx");
        b.add_word("the", 2.0, WordFlags::default())
            .add_word("there", 5.0, WordFlags::default())
            .add_word("café", 8.0, WordFlags::default())
            .add_word("cafe", 9.0, WordFlags::default())
            .add_word("I'm", 6.0, WordFlags::default())
            .add_word("Paris", 9.0, WordFlags::default())
            .add_word(
                "damn",
                9.0,
                WordFlags {
                    offensive: true,
                    ..Default::default()
                },
            )
            .add_shortcut("alot", "a lot")
            .add_bigram(Some("the"), "there", 1.0)
            .add_bigram(None, "the", 0.5)
            .add_trigram(None, "the", "there", 0.2);
        b.build()
    }

    #[test]
    fn roundtrip_and_lookup() {
        let d = sample();
        assert_eq!(d.len(), 8);
        assert!(d.lookup("café").is_some());
        assert!(d.lookup("cafe").is_some());
        assert_eq!(d.same_key("CAFE").len(), 2);
        assert!(d.is_valid("I'm"));
        assert!(!d.is_valid("im"));
        assert!(d.is_valid("The"));
        assert!(!d.is_valid("paris"));
        assert!(d.is_valid("damn"));
        assert!(!d.is_valid("alot"));
        let alot = d.lookup("alot").unwrap();
        assert_eq!(d.shortcut(alot), Some("a lot"));
        let the = d.lookup("the").unwrap();
        assert_eq!(d.nexts(the).len(), 1);
        assert_eq!(d.word(d.nexts(START)[0].0), "the");
        assert_eq!(d.word(d.nexts2(START, the)[0].0), "there");
        assert_eq!(d.lookup_ci("THE"), Some(the));
    }

    #[test]
    fn rejects_garbage() {
        assert!(Dictionary::from_bytes(b"nope").is_err());
        let mut bytes = DictionaryBuilder::new("xx").to_bytes();
        bytes.truncate(bytes.len() - 3);
        assert!(Dictionary::from_bytes(&bytes).is_err());
        let mut bytes = sample_bytes();
        let n = bytes.len();
        bytes[n / 2] ^= 0x55;
        let _ = Dictionary::from_bytes(&bytes); // must not panic
    }

    fn sample_bytes() -> Vec<u8> {
        let mut b = DictionaryBuilder::new("xx");
        for i in 0..200 {
            b.add_word(&format!("word{i}"), 5.0, WordFlags::default());
        }
        b.to_bytes()
    }
}
