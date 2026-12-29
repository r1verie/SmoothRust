//! Compact file index. Names live in one byte arena instead of one String each: 10 bytes per slot + the name bytes.
//! WinRust's, without what only the journal of NTFS needs: record numbers and further names of a file.

#[derive(Clone, Copy, Default)]
#[repr(C, packed(2))]
pub(super) struct Ent {
    pub(super) parent: u32, // slot of its folder, 0 = the drive
    pub(super) off: u32,    // name offset in the arena
    pub(super) len: u16,    // name length in bytes; 0 = slot unused
}

const _: () = assert!(size_of::<Ent>() == 10);

#[derive(Default)]
pub(super) struct Index {
    pub(super) ents: Vec<Ent>,
    pub(super) arena: Vec<u8>,
    pub(super) live: usize,
    pub(super) garbage: usize, // arena bytes owned by deleted/renamed entries
    pub(super) settled: bool,  // after shrink() or a snapshot load: grow in fixed chunks, not by half
}

pub(super) const MAX_SLOTS: usize = 1 << 28;
pub(super) const MAX_ARENA: usize = u32::MAX as usize;

fn arena_fits(arena_len: usize, name_len: usize, limit: usize) -> bool {
    arena_len.checked_add(name_len).is_some_and(|end| end <= limit)
}

impl Index {
    pub(super) fn len(&self) -> usize {
        self.live
    }

    pub(super) fn slots(&self) -> usize {
        self.ents.len()
    }

    pub(super) fn insert(&mut self, slot: u32, parent: u32, name: &str) {
        self.insert_with_limit(slot, parent, name, MAX_ARENA);
    }

    fn push_name(&mut self, name: &str) -> u32 {
        if self.arena.capacity() - self.arena.len() < name.len() {
            self.arena.reserve_exact(self.slack(1 << 20, self.arena.len()));
        }
        let off = self.arena.len() as u32; // the callers checked MAX_ARENA
        self.arena.extend_from_slice(name.as_bytes());
        off
    }

    fn insert_with_limit(&mut self, slot: u32, parent: u32, name: &str, arena_limit: usize) {
        let rec = slot as usize;
        if rec >= MAX_SLOTS || name.len() > u16::MAX as usize {
            return;
        }
        let limit = arena_limit.min(MAX_ARENA);
        let old = self.ents.get(rec).map_or(0, |e| e.len as usize);
        if !arena_fits(self.arena.len(), name.len(), limit) {
            if self.garbage == 0 && old == 0 {
                return;
            }
            let live_after = self.arena.len().saturating_sub(self.garbage).saturating_sub(old);
            if !arena_fits(live_after, name.len(), limit) {
                return;
            }
            if old > 0 {
                self.ents[rec].len = 0;
                self.garbage += old;
                self.live -= 1;
            }
            self.compact();
            if !arena_fits(self.arena.len(), name.len(), limit) {
                return;
            }
        }
        if rec >= self.ents.len() {
            if rec >= self.ents.capacity() {
                self.ents.reserve_exact(rec + 1 - self.ents.len() + self.slack(1 << 16, self.ents.len()));
            }
            self.ents.resize(rec + 1, Ent::default());
        }
        let cur = self.ents[rec].len as usize;
        if cur > 0 {
            self.garbage += cur;
        } else {
            self.live += 1;
        }
        let off = self.push_name(name);
        self.ents[rec] = Ent { parent, off, len: name.len() as u16 };
        // a dead name is kept until it is an eighth of the arena
        if self.garbage > (2 << 20) && self.garbage * 8 > self.arena.len() {
            self.compact();
        }
    }

    /// Room to add when a Vec is full. The first scan grows by half, as each growth copies the whole Vec.
    /// Once settled, a doubling Vec would double the whole index.
    fn slack(&self, chunk: usize, len: usize) -> usize {
        if self.settled { chunk } else { chunk.max(len / 2) }
    }

    pub(super) fn remove(&mut self, slot: u32) {
        if let Some(e) = self.ents.get_mut(slot as usize) {
            if e.len > 0 {
                self.garbage += e.len as usize;
                e.len = 0;
                self.live -= 1;
            }
        }
    }

    fn name(&self, e: &Ent) -> &str {
        // SAFETY: the arena only ever receives bytes of a &str, and (off, len) always span one whole name.
        unsafe { std::str::from_utf8_unchecked(&self.arena[e.off as usize..e.off as usize + e.len as usize]) }
    }

    /// (its folder, name) of a live slot.
    pub(super) fn get(&self, slot: u32) -> Option<(u32, &str)> {
        self.ents.get(slot as usize).filter(|e| e.len > 0).map(|e| (e.parent, self.name(e)))
    }

    /// `f(slot, folder, name)` over every live name, split across up to eight cores; results keep the order of the slots.
    pub(super) fn par_filter_map<T: Send>(&self, f: impl Fn(u32, u32, &str) -> Option<T> + Sync) -> Vec<T> {
        let threads = std::thread::available_parallelism().map_or(1, |n| n.get()).min(8);
        let chunk = self.ents.len().div_ceil(threads).max(1);
        std::thread::scope(|s| {
            let f = &f;
            let jobs: Vec<_> = self
                .ents
                .chunks(chunk)
                .enumerate()
                .map(|(ci, c)| {
                    s.spawn(move || {
                        let live = c.iter().enumerate().filter(|(_, e)| e.len > 0);
                        live.filter_map(|(i, e)| f((ci * chunk + i) as u32, e.parent, self.name(e))).collect::<Vec<T>>()
                    })
                })
                .collect();
            jobs.into_iter().flat_map(|j| j.join().unwrap_or_default()).collect()
        })
    }

    fn compact(&mut self) {
        let mut arena = Vec::with_capacity(self.arena.len().saturating_sub(self.garbage));
        for e in self.ents.iter_mut().filter(|e| e.len > 0) {
            let s = e.off as usize;
            let off = arena.len() as u32;
            arena.extend_from_slice(&self.arena[s..s + e.len as usize]);
            e.off = off;
        }
        self.arena = arena;
        self.garbage = 0;
    }

    /// Drop the slack left by growth; call once after the initial scan.
    pub(super) fn shrink(&mut self) {
        self.compact();
        self.ents.shrink_to_fit();
        self.arena.shrink_to_fit();
        self.settled = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn insert_respects_arena_limit_and_reclaims_garbage() {
        let mut idx = Index::default();
        idx.insert_with_limit(1, 0, "aaaa", 10);
        idx.insert_with_limit(2, 0, "bbbb", 10);
        assert_eq!((idx.len(), idx.garbage, idx.arena.len()), (2, 0, 8));
        // exceeds limit with no garbage: must not mutate ents, live, or garbage
        idx.insert_with_limit(3, 0, "ccc", 10);
        assert_eq!((idx.len(), idx.garbage, idx.ents.len()), (2, 0, 3));
        // replacing 1 with 7 bytes still exceeds limit (4 + 7 > 10): 1 stays intact
        idx.insert_with_limit(1, 0, "ddddddd", 10);
        assert_eq!((idx.len(), idx.garbage, idx.get(1)), (2, 0, Some((0, "aaaa"))));
        // replacing 1 with 6 bytes fits once its old 4 bytes are compacted away
        idx.insert_with_limit(1, 0, "dddddd", 10);
        assert_eq!((idx.len(), idx.garbage, idx.arena.len()), (2, 0, 10));
        idx.remove(2);
        assert_eq!((idx.len(), idx.garbage, idx.arena.len()), (1, 4, 10));
        idx.insert_with_limit(3, 0, "eeeee", 10);
        assert_eq!((idx.len(), idx.garbage, idx.get(3)), (1, 4, None));
        idx.insert_with_limit(3, 0, "eeee", 10);
        assert_eq!((idx.get(1), idx.get(2), idx.get(3)), (Some((0, "dddddd")), None, Some((0, "eeee"))));
    }
}
