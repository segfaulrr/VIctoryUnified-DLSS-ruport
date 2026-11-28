use std::collections::BTreeMap;

// Each entry holds the complete page number. A collision simply goes back
// to the journal. 8192 pairs occupy 128 KiB on a 64-bit host.
const ENTRIES: usize = 8192;

pub(super) struct RecentWrites {
    slots: Vec<(usize, u64)>,
}

impl RecentWrites {
    pub(super) const EMPTY: Self = Self { slots: Vec::new() };

    fn slot(page: usize) -> usize {
        (page ^ (page >> 13) ^ (page >> 26)) & (ENTRIES - 1)
    }

    // Called under the same exclusive lock as the authoritative insert.
    pub(super) fn note(&mut self, page: usize, write: u64) {
        if self.slots.is_empty() {
            self.slots.resize(ENTRIES, (usize::MAX, 0));
        }
        self.slots[Self::slot(page)] = (page, write);
    }

    pub(super) fn up_to_date(&self, journal: &BTreeMap<usize, u64>, first: usize, last: usize, taken: &[u64], ranged: u64) -> bool {
        if !self.slots.is_empty() && taken.len() <= 8 {
            for (offset, &copied) in taken.iter().enumerate() {
                let page = first + offset;
                let (tag, recent) = self.slots[Self::slot(page)];
                if tag != page || recent == 0 {
                    if taken.len() == 1 {
                        return journal.get(&page).is_none_or(|&write| write <= copied.max(ranged));
                    }
                    return journal.range(first..last).all(|(&p, &write)| write <= taken[p - first].max(ranged));
                }
                if taken.len() == 1 {
                    static FIRST: std::sync::Once = std::sync::Once::new();
                    FIRST.call_once(|| {
                        if std::env::var_os("VICTORY_RECENT_TRACE").is_some_and(|v| v == "1") {
                            eprintln!("VICTORY_RECENT_TRACE: matched a one-page query in the write journal cache");
                        }
                    });
                }
                if recent > copied.max(ranged) {
                    return false;
                }
            }
            return true;
        }
        journal.range(first..last).all(|(&p, &write)| write <= taken[p - first].max(ranged))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_the_journal_with_evictions_unseen_pages_and_overwritten_versions() {
        let mut writes = BTreeMap::new();
        let mut recent = RecentWrites::EMPTY;
        let collides = (1..ENTRIES * 3).find(|&page| RecentWrites::slot(page) == RecentWrites::slot(0)).unwrap();
        for (page, version) in [(0, 5), (1, 13), (6, 77), (collides, 81), (1, 11), (8, 15)] {
            writes.insert(page, version);
            recent.note(page, version);
            for first in [0, 1, 2, 6, collides.saturating_sub(2), collides] {
                for len in 0..18 {
                    let last = first + len;
                    let taken: Vec<_> = (0..len).map(|i| 4 + 3 * i as u64).collect();
                    for ranged in [0, 4, 5, 11, 13, 77, 85] {
                        let expected = writes.range(first..last).all(|(&p, &v)| v <= taken[p - first].max(ranged));
                        assert_eq!(recent.up_to_date(&writes, first, last, &taken, ranged), expected);
                    }
                }
            }
        }
    }
}
