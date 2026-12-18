//! Key geometry and typed input.

use crate::fold::{Folded, fold_char};

/// An axis-aligned rectangle in any unit (pixels, logical points).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    /// Left edge.
    pub x: f32,
    /// Top edge.
    pub y: f32,
    /// Width.
    pub w: f32,
    /// Height.
    pub h: f32,
}

impl Rect {
    /// A rectangle from its left/top corner and size.
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    /// The centre point.
    pub fn center(&self) -> (f32, f32) {
        (self.x + self.w / 2.0, self.y + self.h / 2.0)
    }

    /// Whether the point lies inside.
    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }
}

/// One letter key: the character it types and where it is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Key {
    /// The character the key types (case does not matter).
    pub ch: char,
    /// Where the key is drawn.
    pub rect: Rect,
}

#[derive(Clone, Debug)]
struct LKey {
    /// Folded character; `None` for keys like `æ` that fold to two letters.
    folded: Option<char>,
    ch: char,
    cx: f32,
    cy: f32,
    rect: Rect,
}

/// The letter keys of a keyboard layout, used by the touch model and glide typing.
///
/// Only keys that type letters (or other word characters) need to be included;
/// leave out shift, space, backspace and the like.
#[derive(Clone, Debug)]
pub struct Layout {
    keys: Vec<LKey>,
    key_w: f32,
    key_h: f32,
    sigma: f32,
}

/// Default spread of taps around a key centre, in key widths.
pub const DEFAULT_SIGMA: f32 = 0.5;

impl Layout {
    /// A layout from its letter keys.
    pub fn new(keys: impl IntoIterator<Item = Key>) -> Self {
        let keys: Vec<LKey> = keys
            .into_iter()
            .map(|k| {
                let lc = k.ch.to_lowercase().next().unwrap_or(k.ch);
                let folded = match fold_char(lc) {
                    Folded::One(c) => Some(c),
                    _ => None,
                };
                let (cx, cy) = k.rect.center();
                LKey {
                    folded,
                    ch: lc,
                    cx,
                    cy,
                    rect: k.rect,
                }
            })
            .collect();
        let median = |mut v: Vec<f32>| {
            if v.is_empty() {
                return 1.0;
            }
            v.sort_by(f32::total_cmp);
            v[v.len() / 2].max(1e-3)
        };
        let key_w = median(keys.iter().map(|k| k.rect.w).collect());
        let key_h = median(keys.iter().map(|k| k.rect.h).collect());
        Self {
            keys,
            key_w,
            key_h,
            sigma: DEFAULT_SIGMA,
        }
    }

    /// A unit-grid layout from rows of characters: each key is 1×1, row `i`
    /// starts at `offsets[i]` key widths (missing offsets are 0).
    pub fn from_rows(rows: &[&str], offsets: &[f32]) -> Self {
        let mut keys = Vec::new();
        for (r, row) in rows.iter().enumerate() {
            let off = offsets.get(r).copied().unwrap_or(0.0);
            for (i, ch) in row.chars().enumerate() {
                keys.push(Key {
                    ch,
                    rect: Rect::new(off + i as f32, r as f32, 1.0, 1.0),
                });
            }
        }
        Self::new(keys)
    }

    /// English QWERTY on a unit grid.
    pub fn qwerty() -> Self {
        Self::from_rows(&["qwertyuiop", "asdfghjkl", "zxcvbnm"], &[0.0, 0.5, 1.5])
    }

    /// German QWERTZ on a unit grid.
    pub fn qwertz() -> Self {
        Self::from_rows(&["qwertzuiopü", "asdfghjklöä", "yxcvbnm"], &[0.0, 0.0, 1.5])
    }

    /// French AZERTY on a unit grid.
    pub fn azerty() -> Self {
        Self::from_rows(&["azertyuiop", "qsdfghjklm", "wxcvbn"], &[0.0, 0.0, 1.5])
    }

    /// Russian ЙЦУКЕН on a unit grid.
    pub fn russian() -> Self {
        Self::from_rows(
            &["йцукенгшщзхъ", "фывапролджэ", "ячсмитьбю"],
            &[0.0, 0.5, 1.5],
        )
    }

    /// Greek on a unit grid.
    pub fn greek() -> Self {
        Self::from_rows(&["ςερτυθιοπ", "ασδφγηξκλ", "ζχψωβνμ"], &[1.0, 0.5, 1.5])
    }

    /// Sets the tap spread in key widths (default [`DEFAULT_SIGMA`]). Larger values
    /// trust the touched key less.
    pub fn with_sigma(mut self, sigma: f32) -> Self {
        self.sigma = sigma.clamp(0.1, 3.0);
        self
    }

    /// The typical key width.
    pub fn key_width(&self) -> f32 {
        self.key_w
    }

    /// The typical key height.
    pub fn key_height(&self) -> f32 {
        self.key_h
    }

    /// The key under a point, or the nearest one.
    pub fn key_at(&self, x: f32, y: f32) -> Option<char> {
        if let Some(k) = self.keys.iter().find(|k| k.rect.contains(x, y)) {
            return Some(k.ch);
        }
        self.keys
            .iter()
            .min_by(|a, b| self.dist2(a, x, y).total_cmp(&self.dist2(b, x, y)))
            .map(|k| k.ch)
    }

    /// The centre of the key typing `ch` (case and accents ignored).
    pub fn center(&self, ch: char) -> Option<(f32, f32)> {
        self.find(ch).map(|k| (k.cx, k.cy))
    }

    fn find(&self, ch: char) -> Option<&LKey> {
        let lc = ch.to_lowercase().next().unwrap_or(ch);
        if let Some(k) = self.keys.iter().find(|k| k.ch == lc) {
            return Some(k);
        }
        let f = match fold_char(lc) {
            Folded::One(c) => c,
            _ => return None,
        };
        self.keys.iter().find(|k| k.folded == Some(f))
    }

    /// The keys touching `ch`'s key (left, right, and the row above and below): what a tap meant
    /// for `ch` lands on when it misses
    pub(crate) fn neighbours(&self, ch: char) -> Vec<char> {
        let Some(k) = self.find(ch) else { return Vec::new() };
        let (x, y) = (k.cx, k.cy);
        self.keys
            .iter()
            .filter(|o| o.ch != k.ch)
            // (key widths and heights: the gaps between keys make the next one ~1.1 away, the one after ≥ 2)
            .filter(|o| ((o.cx - x) / self.key_w).abs() <= 1.6 && ((o.cy - y) / self.key_h).abs() <= 1.6)
            .map(|o| o.ch)
            .collect()
    }

    /// Whether a key types exactly `c` (lower-case).
    pub(crate) fn has_char(&self, c: char) -> bool {
        self.keys.iter().any(|k| k.ch == c)
    }

    pub(crate) fn has_folded(&self, f: char) -> bool {
        self.keys.iter().any(|k| k.folded == Some(f))
    }

    pub(crate) fn folded_center(&self, f: char) -> Option<(f32, f32)> {
        self.keys
            .iter()
            .find(|k| k.folded == Some(f))
            .map(|k| (k.cx, k.cy))
    }

    /// Squared distance in sigma units.
    fn dist2(&self, k: &LKey, x: f32, y: f32) -> f32 {
        let dx = (x - k.cx) / (self.key_w * self.sigma);
        let dy = (y - k.cy) / (self.key_h * self.sigma);
        dx * dx + dy * dy
    }

    /// Costs (-ln p, relative to the nearest key) of each folded key letter for a
    /// touch at (x, y); letters costing more than `max` are left out.
    pub(crate) fn proximity(&self, x: f32, y: f32, max: f32, out: &mut Vec<(char, f32)>) {
        out.clear();
        let min = self
            .keys
            .iter()
            .map(|k| self.dist2(k, x, y))
            .fold(f32::INFINITY, f32::min);
        for k in &self.keys {
            let Some(f) = k.folded else { continue };
            let c = (self.dist2(k, x, y) - min) * 0.5;
            if c <= max && !out.iter().any(|e| e.0 == f) {
                out.push((f, c));
            }
        }
    }

    /// Unit-distance between two key centres in key widths (for glide typing).
    pub(crate) fn scale(&self) -> f32 {
        self.key_w
    }
}

/// One tap: the character the keyboard resolved and where the finger landed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tap {
    /// The character typed (with case and accent as entered).
    pub ch: char,
    /// The touch point in layout coordinates, if known.
    pub pos: Option<(f32, f32)>,
}

/// The current word being typed, tap by tap.
///
/// Keep one per text field: [`push`](Input::push) on each letter key,
/// [`pop`](Input::pop) on backspace, [`clear`](Input::clear) after a commit.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Input {
    taps: Vec<Tap>,
}

impl Input {
    /// An empty input.
    pub fn new() -> Self {
        Self::default()
    }

    /// An input from plain text with no touch points (e.g. a word under the cursor).
    pub fn from_word(word: &str) -> Self {
        Self {
            taps: word.chars().map(|ch| Tap { ch, pos: None }).collect(),
        }
    }

    /// Adds a tap.
    pub fn push(&mut self, ch: char, pos: Option<(f32, f32)>) {
        self.taps.push(Tap { ch, pos });
    }

    /// Removes the last tap (backspace).
    pub fn pop(&mut self) -> Option<Tap> {
        self.taps.pop()
    }

    /// Removes all taps.
    pub fn clear(&mut self) {
        self.taps.clear();
    }

    /// Number of taps.
    pub fn len(&self) -> usize {
        self.taps.len()
    }

    /// Whether nothing was typed.
    pub fn is_empty(&self) -> bool {
        self.taps.is_empty()
    }

    /// The taps.
    pub fn taps(&self) -> &[Tap] {
        &self.taps
    }

    /// The literal typed text.
    pub fn text(&self) -> String {
        self.taps.iter().map(|t| t.ch).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn proximity_prefers_touched_key() {
        let l = Layout::qwerty();
        let (x, y) = l.center('g').unwrap();
        let mut v = Vec::new();
        l.proximity(x, y, 10.0, &mut v);
        let cost = |c| v.iter().find(|e| e.0 == c).map(|e| e.1);
        assert_eq!(cost('g'), Some(0.0));
        assert!(cost('h').unwrap() > 1.5 && cost('h').unwrap() < 2.5);
        assert!(cost('p').is_none());
        // a touch on the g/h border costs both about the same
        l.proximity(x + 0.5, y, 10.0, &mut v);
        assert!(
            (v.iter().find(|e| e.0 == 'g').unwrap().1 - v.iter().find(|e| e.0 == 'h').unwrap().1)
                .abs()
                < 0.01
        );
        assert_eq!(l.key_at(x, y), Some('g'));
    }
}

#[cfg(test)]
mod neighbour_tests {
    use super::*;

    #[test]
    fn neighbours_with_gaps() {
        // keys 90 wide on a 100 pitch, rows 110 apart (a phone's gaps)
        let rows = ["qwertyuiop", "asdfghjkl", "zxcvbnm"];
        let mut keys = Vec::new();
        for (r, row) in rows.iter().enumerate() {
            for (i, ch) in row.chars().enumerate() {
                let x = i as f32 * 100.0 + [0.0, 50.0, 150.0][r];
                keys.push(Key { ch, rect: Rect::new(x, r as f32 * 110.0, 90.0, 100.0) });
            }
        }
        let l = Layout::new(keys);
        let mut n = l.neighbours('n');
        n.sort();
        assert_eq!(n, vec!['b', 'h', 'j', 'k', 'm']);
        let mut t = l.neighbours('t');
        t.sort();
        assert_eq!(t, vec!['f', 'g', 'r', 'y']);
    }
}
