//! The index as a file, so that a start does not have to read the drive.
use super::index::*;
use std::io::{self, Write};

const MAGIC: &[u8; 8] = b"SMNAMES1";
const HEADER: usize = 8 + 3 * 8;

impl Index {
    /// Header, then the slots, then the name arena.
    pub(super) fn write_to(&self, w: &mut impl Write) -> io::Result<()> {
        w.write_all(MAGIC)?;
        for v in [self.ents.len(), self.arena.len(), self.live] {
            w.write_all(&(v as u64).to_le_bytes())?;
        }
        for e in &self.ents {
            w.write_all(&{ e.parent }.to_le_bytes())?;
            w.write_all(&{ e.off }.to_le_bytes())?;
            w.write_all(&{ e.len }.to_le_bytes())?;
        }
        w.write_all(&self.arena)
    }

    /// Inverse of write_to. None for anything that is not a fully consistent snapshot: the arena is read
    /// back through `from_utf8_unchecked`, so every live name is re-validated here.
    pub(super) fn read_from(b: &[u8]) -> Option<Index> {
        if b.len() < HEADER || &b[..8] != MAGIC {
            return None;
        }
        let num = |i: usize| usize::try_from(u64::from_le_bytes(b[8 + i * 8..16 + i * 8].try_into().unwrap())).ok();
        let (n_ents, arena_len, live) = (num(0)?, num(1)?, num(2)?);
        if n_ents > MAX_SLOTS || arena_len > MAX_ARENA {
            return None;
        }
        let table_end = HEADER.checked_add(n_ents.checked_mul(10)?)?;
        if table_end.checked_add(arena_len) != Some(b.len()) {
            return None;
        }
        let arena = b[table_end..].to_vec();
        let (mut ents, mut used) = (Vec::with_capacity(n_ents), 0usize);
        let int = |c: &[u8]| u32::from_le_bytes(c.try_into().unwrap());
        for c in b[HEADER..table_end].as_chunks::<10>().0 {
            let e = Ent { parent: int(&c[0..4]), off: int(&c[4..8]), len: u16::from_le_bytes([c[8], c[9]]) };
            if e.len > 0 {
                std::str::from_utf8(arena.get(e.off as usize..(e.off as usize).checked_add(e.len as usize)?)?).ok()?;
            }
            used = used.checked_add(e.len as usize)?;
            ents.push(e);
        }
        let garbage = arena_len.checked_sub(used)?;
        (ents.iter().filter(|e| e.len > 0).count() == live).then_some(Index { ents, arena, live, garbage, settled: true })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raw(n_ents: u64, arena_len: u64, live: u64, ents: &[(u32, u32, u16)], arena: &[u8]) -> Vec<u8> {
        let mut b = MAGIC.to_vec();
        for v in [n_ents, arena_len, live] {
            b.extend_from_slice(&v.to_le_bytes());
        }
        for &(parent, off, len) in ents {
            b.extend_from_slice(&parent.to_le_bytes());
            b.extend_from_slice(&off.to_le_bytes());
            b.extend_from_slice(&len.to_le_bytes());
        }
        b.extend_from_slice(arena);
        b
    }

    #[test]
    fn a_broken_file_is_refused() {
        assert!(Index::read_from(&raw(1, 4, 1, &[(0, 0, 4)], b"name")).is_some());
        assert!(Index::read_from(&raw(0, u64::MAX, 0, &[], &[])).is_none());
        assert!(Index::read_from(&raw(0, (usize::MAX - HEADER + 1) as u64, 0, &[], &[])).is_none());
        assert!(Index::read_from(&raw(0, u32::MAX as u64 + 1, 0, &[], &[])).is_none());
        assert!(Index::read_from(&raw(1, 16, 1, &[(0, u32::MAX, 10)], b"0123456789abcdef")).is_none());
        assert!(Index::read_from(&raw(2, 10, 2, &[(0, 0, 10), (0, 0, 10)], b"0123456789")).is_none(), "two names in one place");
        assert!(Index::read_from(&raw(1, 2, 1, &[(0, 0, 2)], &[0xff, 0xfe])).is_none(), "not a text");
        assert!(Index::read_from(&raw(1, 4, 2, &[(0, 0, 4)], b"name")).is_none());
    }
}
