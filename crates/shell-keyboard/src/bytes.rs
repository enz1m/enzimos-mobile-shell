//! Little helpers for the binary formats: varints, strings, CRC-32.

pub(crate) fn put_varint(out: &mut Vec<u8>, mut v: u64) {
    while v >= 0x80 {
        out.push((v as u8) | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
}

pub(crate) fn put_str(out: &mut Vec<u8>, s: &str) {
    put_varint(out, s.len() as u64);
    out.extend_from_slice(s.as_bytes());
}

/// A bounds-checked reader; every getter returns `None` past the end.
pub(crate) struct Reader<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    pub(crate) fn new(buf: &'a [u8]) -> Self {
        Self { buf, pos: 0 }
    }

    pub(crate) fn at_end(&self) -> bool {
        self.pos >= self.buf.len()
    }

    pub(crate) fn u8(&mut self) -> Option<u8> {
        let b = *self.buf.get(self.pos)?;
        self.pos += 1;
        Some(b)
    }

    pub(crate) fn f32(&mut self) -> Option<f32> {
        let b = self.bytes(4)?;
        Some(f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    pub(crate) fn varint(&mut self) -> Option<u64> {
        let mut v = 0u64;
        let mut shift = 0;
        loop {
            let b = self.u8()?;
            if shift > 63 {
                return None;
            }
            v |= u64::from(b & 0x7f) << shift;
            if b & 0x80 == 0 {
                return Some(v);
            }
            shift += 7;
        }
    }

    /// A varint that must fit `usize` and stay below `max`.
    pub(crate) fn len(&mut self, max: usize) -> Option<usize> {
        let v = self.varint()?;
        if v > max as u64 {
            None
        } else {
            Some(v as usize)
        }
    }

    pub(crate) fn bytes(&mut self, n: usize) -> Option<&'a [u8]> {
        let end = self.pos.checked_add(n)?;
        let s = self.buf.get(self.pos..end)?;
        self.pos = end;
        Some(s)
    }

    pub(crate) fn str(&mut self) -> Option<&'a str> {
        let n = self.len(1 << 20)?;
        std::str::from_utf8(self.bytes(n)?).ok()
    }
}

/// CRC-32 (IEEE), bitwise with a small nibble table: fast enough for the user model.
pub(crate) fn crc32(data: &[u8]) -> u32 {
    const T: [u32; 16] = [
        0x00000000, 0x1db71064, 0x3b6e20c8, 0x26d930ac, 0x76dc4190, 0x6b6b51f4, 0x4db26158,
        0x5005713c, 0xedb88320, 0xf00f9344, 0xd6d6a3e8, 0xcb61b38c, 0x9b64c2b0, 0x86d3d2d4,
        0xa00ae278, 0xbdbdf21c,
    ];
    let mut crc = !0u32;
    for &b in data {
        crc = T[((crc ^ u32::from(b)) & 0x0f) as usize] ^ (crc >> 4);
        crc = T[((crc ^ (u32::from(b) >> 4)) & 0x0f) as usize] ^ (crc >> 4);
    }
    !crc
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn varint_roundtrip() {
        let mut v = Vec::new();
        for n in [0u64, 1, 127, 128, 300, 1 << 40] {
            put_varint(&mut v, n);
        }
        put_str(&mut v, "héllo");
        let mut r = Reader::new(&v);
        for n in [0u64, 1, 127, 128, 300, 1 << 40] {
            assert_eq!(r.varint(), Some(n));
        }
        assert_eq!(r.str(), Some("héllo"));
        assert!(r.at_end());
        assert_eq!(r.u8(), None);
    }

    #[test]
    fn crc() {
        assert_eq!(crc32(b"123456789"), 0xcbf43926);
    }
}
