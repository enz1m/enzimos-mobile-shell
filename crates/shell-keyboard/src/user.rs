//! The user model: words and word sequences the user typed, with counts that
//! fade over time, blocked words and reverted corrections. Saved to a small
//! checksummed file, written atomically.

use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::path::Path;

use crate::bytes::{Reader, crc32, put_str, put_varint};

const MAGIC: &[u8; 8] = b"ENZKBUS1";
/// Counts halve after this many committed words.
const HALF_LIFE: f64 = 4000.0;
/// Uses after which a typed word counts as known (blocks autocorrection, gets suggested).
const KNOWN_USES: u32 = 2;

const MAX_WORDS: usize = 30_000;
const MAX_BIGRAM_HEADS: usize = 20_000;
const MAX_TRIGRAM_HEADS: usize = 20_000;

/// Explicitly added or kept after a reverted correction: known at once.
pub(crate) const U_EXPLICIT: u8 = 1;
/// Never suggest.
pub(crate) const U_BLOCKED: u8 = 2;

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Entry {
    pub count: f32,
    pub last: u64,
    pub uses: u32,
    pub flags: u8,
}

fn decay(dt: u64) -> f32 {
    (0.5f64).powf(dt as f64 / HALF_LIFE) as f32
}

impl Entry {
    fn eff(&self, now: u64) -> f32 {
        self.count * decay(now.saturating_sub(self.last))
    }

    fn bump(&mut self, now: u64) {
        self.count = self.eff(now) + 1.0;
        self.last = now;
        self.uses = self.uses.saturating_add(1);
    }
}

#[derive(Default)]
pub(crate) struct UserModel {
    pub tick: u64,
    total: f32,
    total_last: u64,
    pub words: HashMap<String, Entry>,
    /// Lower-cased previous word → next word → entry.
    bigrams: HashMap<String, HashMap<String, Entry>>,
    trigrams: HashMap<(String, String), HashMap<String, Entry>>,
    /// (typed, correction), both lower-cased.
    reverted: HashSet<(String, String)>,
    pub lang_counts: HashMap<String, f32>,
}

impl UserModel {
    pub(crate) fn is_known(&self, word: &str) -> bool {
        self.words.get(word).is_some_and(|e| {
            e.flags & U_BLOCKED == 0 && (e.flags & U_EXPLICIT != 0 || e.uses >= KNOWN_USES)
        })
    }

    pub(crate) fn is_blocked(&self, word: &str) -> bool {
        self.words
            .get(word)
            .is_some_and(|e| e.flags & U_BLOCKED != 0)
            || self
                .words
                .get(&word.to_lowercase())
                .is_some_and(|e| e.flags & U_BLOCKED != 0)
    }

    /// Words that may be suggested, with their effective counts.
    pub(crate) fn known_words(&self) -> impl Iterator<Item = (&str, f32)> {
        self.words
            .iter()
            .filter(|(w, _)| self.is_known(w))
            .map(|(w, e)| (w.as_str(), e.eff(self.tick)))
    }

    fn total(&self) -> f32 {
        self.total * decay(self.tick.saturating_sub(self.total_last))
    }

    /// Records a committed word with its two previous words (lower-cased).
    /// Returns whether the word just became known.
    pub(crate) fn commit(&mut self, prev2: Option<&str>, prev: Option<&str>, word: &str) -> bool {
        self.tick += 1;
        let now = self.tick;
        self.total = self.total() + 1.0;
        self.total_last = now;
        let e = self.words.entry(word.to_string()).or_default();
        let was = e.flags & U_EXPLICIT != 0 || e.uses >= KNOWN_USES;
        e.bump(now);
        let became = !was && e.uses >= KNOWN_USES && e.flags & U_BLOCKED == 0;
        if let Some(p) = prev {
            self.bigrams
                .entry(p.to_string())
                .or_default()
                .entry(word.to_string())
                .or_default()
                .bump(now);
            if let Some(p2) = prev2 {
                self.trigrams
                    .entry((p2.to_string(), p.to_string()))
                    .or_default()
                    .entry(word.to_string())
                    .or_default()
                    .bump(now);
            }
        }
        if now.is_multiple_of(256) {
            self.prune();
        }
        became
    }

    pub(crate) fn add_explicit(&mut self, word: &str) {
        let now = self.tick;
        let e = self.words.entry(word.to_string()).or_default();
        e.flags = (e.flags | U_EXPLICIT) & !U_BLOCKED;
        if e.count < 1.0 {
            e.count = 1.0;
            e.last = now;
        }
    }

    pub(crate) fn block(&mut self, word: &str) {
        let e = self.words.entry(word.to_string()).or_default();
        e.flags = (e.flags | U_BLOCKED) & !U_EXPLICIT;
        e.last = self.tick;
        self.bigrams.values_mut().for_each(|m| {
            m.remove(word);
        });
        self.trigrams.values_mut().for_each(|m| {
            m.remove(word);
        });
    }

    pub(crate) fn forget(&mut self, word: &str) {
        self.words.remove(word);
        let lw = word.to_lowercase();
        self.bigrams.remove(&lw);
        self.bigrams.values_mut().for_each(|m| {
            m.remove(word);
        });
        self.trigrams.retain(|k, _| k.0 != lw && k.1 != lw);
        self.trigrams.values_mut().for_each(|m| {
            m.remove(word);
        });
        self.reverted.retain(|(t, c)| *t != lw && *c != lw);
    }

    pub(crate) fn add_reverted(&mut self, typed: &str, correction: &str) {
        self.reverted
            .insert((typed.to_lowercase(), correction.to_lowercase()));
    }

    pub(crate) fn is_reverted(&self, typed: &str, correction: &str) -> bool {
        !self.reverted.is_empty()
            && self
                .reverted
                .contains(&(typed.to_lowercase(), correction.to_lowercase()))
    }

    /// p(word | prev2, prev) from the user's history (0 when unseen).
    pub(crate) fn prob(&self, prev2: Option<&str>, prev: Option<&str>, word: &str) -> f32 {
        let now = self.tick;
        let Some(e) = self.words.get(word) else {
            return 0.0;
        };
        if e.flags & U_BLOCKED != 0 {
            return 0.0;
        }
        let mut p = e
            .eff(now)
            .max(if e.flags & U_EXPLICIT != 0 { 1.0 } else { 0.0 })
            / (self.total() + 50.0);
        if let Some(p1) = prev
            && let Some(m) = self.bigrams.get(p1)
        {
            let tot: f32 = m.values().map(|e| e.eff(now)).sum();
            if let Some(b) = m.get(word) {
                p = 0.3 * p + 0.7 * b.eff(now) / (tot + 1.0);
            }
            if let Some(p2) = prev2
                && let Some(m) = self.trigrams.get(&(p2.to_string(), p1.to_string()))
            {
                let tot: f32 = m.values().map(|e| e.eff(now)).sum();
                if let Some(t) = m.get(word) {
                    p = 0.3 * p + 0.7 * t.eff(now) / (tot + 0.5);
                }
            }
        }
        p
    }

    /// Words the user typed after this context, most likely first.
    pub(crate) fn followers(
        &self,
        prev2: Option<&str>,
        prev: Option<&str>,
        k: usize,
    ) -> Vec<String> {
        let now = self.tick;
        let mut out: Vec<(f32, &str)> = Vec::new();
        if let (Some(p2), Some(p1)) = (prev2, prev)
            && let Some(m) = self.trigrams.get(&(p2.to_string(), p1.to_string()))
        {
            out.extend(m.iter().map(|(w, e)| (e.eff(now) * 4.0, w.as_str())));
        }
        if let Some(p1) = prev
            && let Some(m) = self.bigrams.get(p1)
        {
            out.extend(m.iter().map(|(w, e)| (e.eff(now), w.as_str())));
        }
        out.sort_by(|a, b| b.0.total_cmp(&a.0));
        let mut seen = HashSet::new();
        out.into_iter()
            .filter(|(_, w)| !self.is_blocked(w) && seen.insert(*w))
            .take(k)
            .map(|(_, w)| w.to_string())
            .collect()
    }

    /// Drops the weakest entries when over the size limits.
    fn prune(&mut self) {
        let now = self.tick;
        if self.words.len() > MAX_WORDS {
            let mut v: Vec<(f32, String)> = self
                .words
                .iter()
                .filter(|(_, e)| e.flags == 0)
                .map(|(w, e)| (e.eff(now), w.clone()))
                .collect();
            v.sort_by(|a, b| a.0.total_cmp(&b.0));
            for (_, w) in v.into_iter().take(self.words.len() - MAX_WORDS * 9 / 10) {
                self.words.remove(&w);
            }
        }
        fn prune_map<K: Clone + Eq + std::hash::Hash>(
            m: &mut HashMap<K, HashMap<String, Entry>>,
            max: usize,
            now: u64,
        ) {
            for inner in m.values_mut() {
                if inner.len() > 32 {
                    let mut v: Vec<(f32, String)> =
                        inner.iter().map(|(w, e)| (e.eff(now), w.clone())).collect();
                    v.sort_by(|a, b| b.0.total_cmp(&a.0));
                    for (_, w) in v.into_iter().skip(32) {
                        inner.remove(&w);
                    }
                }
            }
            if m.len() > max {
                let mut v: Vec<(f32, K)> = m
                    .iter()
                    .map(|(k, inner)| (inner.values().map(|e| e.eff(now)).sum(), k.clone()))
                    .collect();
                v.sort_by(|a, b| a.0.total_cmp(&b.0));
                let drop = m.len() - max * 9 / 10;
                for (_, k) in v.into_iter().take(drop) {
                    m.remove(&k);
                }
            }
        }
        prune_map(&mut self.bigrams, MAX_BIGRAM_HEADS, now);
        prune_map(&mut self.trigrams, MAX_TRIGRAM_HEADS, now);
        if self.reverted.len() > 5000 {
            self.reverted.clear();
        }
    }

    pub(crate) fn to_bytes(&self) -> Vec<u8> {
        fn entry(p: &mut Vec<u8>, e: &Entry) {
            p.extend_from_slice(&e.count.to_le_bytes());
            put_varint(p, e.last);
            put_varint(p, u64::from(e.uses));
            p.push(e.flags);
        }
        let mut p = Vec::new();
        put_varint(&mut p, self.tick);
        p.extend_from_slice(&self.total.to_le_bytes());
        put_varint(&mut p, self.total_last);
        put_varint(&mut p, self.words.len() as u64);
        for (w, e) in &self.words {
            put_str(&mut p, w);
            entry(&mut p, e);
        }
        put_varint(&mut p, self.bigrams.len() as u64);
        for (k, m) in &self.bigrams {
            put_str(&mut p, k);
            put_varint(&mut p, m.len() as u64);
            for (w, e) in m {
                put_str(&mut p, w);
                entry(&mut p, e);
            }
        }
        put_varint(&mut p, self.trigrams.len() as u64);
        for ((a, b), m) in &self.trigrams {
            put_str(&mut p, a);
            put_str(&mut p, b);
            put_varint(&mut p, m.len() as u64);
            for (w, e) in m {
                put_str(&mut p, w);
                entry(&mut p, e);
            }
        }
        put_varint(&mut p, self.reverted.len() as u64);
        for (a, b) in &self.reverted {
            put_str(&mut p, a);
            put_str(&mut p, b);
        }
        put_varint(&mut p, self.lang_counts.len() as u64);
        for (l, c) in &self.lang_counts {
            put_str(&mut p, l);
            p.extend_from_slice(&c.to_le_bytes());
        }
        let mut out = MAGIC.to_vec();
        out.extend_from_slice(&(p.len() as u32).to_le_bytes());
        out.extend_from_slice(&crc32(&p).to_le_bytes());
        out.extend(p);
        out
    }

    /// Parses a saved model; `None` for anything damaged.
    pub(crate) fn from_bytes(data: &[u8]) -> Option<Self> {
        if data.len() < 16 || &data[..8] != MAGIC {
            return None;
        }
        let len = u32::from_le_bytes(data[8..12].try_into().ok()?) as usize;
        let crc = u32::from_le_bytes(data[12..16].try_into().ok()?);
        let p = data.get(16..16 + len)?;
        if crc32(p) != crc || data.len() != 16 + len {
            return None;
        }
        fn entry(r: &mut Reader) -> Option<Entry> {
            let count = r.f32()?;
            if !count.is_finite() || count < 0.0 {
                return None;
            }
            Some(Entry {
                count,
                last: r.varint()?,
                uses: r.varint()?.min(u64::from(u32::MAX)) as u32,
                flags: r.u8()?,
            })
        }
        let mut r = Reader::new(p);
        let mut m = UserModel {
            tick: r.varint()?,
            ..Default::default()
        };
        m.total = r.f32()?;
        m.total_last = r.varint()?;
        if !m.total.is_finite() || m.total < 0.0 {
            return None;
        }
        for _ in 0..r.len(1 << 22)? {
            let w = r.str()?.to_string();
            m.words.insert(w, entry(&mut r)?);
        }
        for _ in 0..r.len(1 << 22)? {
            let k = r.str()?.to_string();
            let mut inner = HashMap::new();
            for _ in 0..r.len(1 << 16)? {
                let w = r.str()?.to_string();
                inner.insert(w, entry(&mut r)?);
            }
            m.bigrams.insert(k, inner);
        }
        for _ in 0..r.len(1 << 22)? {
            let a = r.str()?.to_string();
            let b = r.str()?.to_string();
            let mut inner = HashMap::new();
            for _ in 0..r.len(1 << 16)? {
                let w = r.str()?.to_string();
                inner.insert(w, entry(&mut r)?);
            }
            m.trigrams.insert((a, b), inner);
        }
        for _ in 0..r.len(1 << 22)? {
            let a = r.str()?.to_string();
            let b = r.str()?.to_string();
            m.reverted.insert((a, b));
        }
        for _ in 0..r.len(1 << 10)? {
            let l = r.str()?.to_string();
            let c = r.f32()?;
            if c.is_finite() {
                m.lang_counts.insert(l, c);
            }
        }
        r.at_end().then_some(m)
    }

    /// Writes the model to `path` atomically (temporary file, fsync, rename).
    pub(crate) fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(dir) = path.parent()
            && !dir.as_os_str().is_empty()
        {
            std::fs::create_dir_all(dir)?;
        }
        let mut tmp = path.as_os_str().to_owned();
        tmp.push(".tmp");
        let tmp = std::path::PathBuf::from(tmp);
        let data = self.to_bytes();
        {
            let mut f = std::fs::File::create(&tmp)?;
            f.write_all(&data)?;
            f.sync_all()?;
        }
        std::fs::rename(&tmp, path)?;
        if let Some(dir) = path.parent()
            && let Ok(d) = std::fs::File::open(if dir.as_os_str().is_empty() {
                Path::new(".")
            } else {
                dir
            })
        {
            let _ = d.sync_all();
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_and_corruption() {
        let mut m = UserModel::default();
        m.commit(None, None, "hello");
        m.commit(None, Some("hello"), "world");
        m.commit(Some("hello"), Some("world"), "again");
        m.add_reverted("teh", "the");
        m.lang_counts.insert("en".into(), 3.0);
        m.block("bad");
        let bytes = m.to_bytes();
        let m2 = UserModel::from_bytes(&bytes).unwrap();
        assert_eq!(m2.tick, 3);
        assert!(m2.is_reverted("TEH", "the"));
        assert!(m2.is_blocked("bad"));
        assert!(m2.prob(None, Some("hello"), "world") > m2.prob(None, None, "world"));
        assert_eq!(
            m2.followers(Some("hello"), Some("world"), 3),
            vec!["again".to_string()]
        );
        for i in 0..bytes.len() {
            let mut b = bytes.clone();
            b[i] ^= 0x40;
            assert!(UserModel::from_bytes(&b).is_none(), "byte {i}");
        }
        assert!(UserModel::from_bytes(&bytes[..bytes.len() - 1]).is_none());
    }

    #[test]
    fn known_after_two_uses() {
        let mut m = UserModel::default();
        assert!(!m.commit(None, None, "zorp"));
        assert!(!m.is_known("zorp"));
        assert!(m.commit(None, None, "zorp"));
        assert!(m.is_known("zorp"));
        m.block("zorp");
        assert!(!m.is_known("zorp"));
        m.forget("zorp");
        assert!(!m.is_blocked("zorp"));
    }
}
