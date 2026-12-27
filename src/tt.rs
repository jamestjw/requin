use std::alloc::{Layout, alloc_zeroed, handle_alloc_error};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::Relaxed};

use crate::types::Move;

pub const DEFAULT_MEGABYTES: usize = 24;
pub const MAX_MEGABYTES: usize = 32768;

const CLUSTER_SIZE: usize = 4;
const SCORE_OFFSET: i32 = 32768;
const NO_EVAL: i32 = 32002;
const GENERATION_MASK: u32 = 31;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Bound {
    Upper = 1,
    Lower = 2,
    Exact = 3,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Entry {
    pub depth: i32,
    pub bound: Bound,
    pub best_move: Option<Move>,
    pub score: i32,
    pub eval: Option<i32>,
}

// Bits 0-15 hold the move, 16-31 the score, 32-47 the evaluation, 48-55 the depth,
// 56-57 the bound and 58-62 the generation. Zero means empty, because every stored
// entry has a bound.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Word(u64);

impl Word {
    fn new(entry: Entry, generation: u32) -> Word {
        let score = (entry.score + SCORE_OFFSET) as u16;
        let eval = (entry.eval.unwrap_or(NO_EVAL) + SCORE_OFFSET) as u16;
        Word(
            u64::from(entry.best_move.map_or(0, Move::bits))
                | u64::from(score) << 16
                | u64::from(eval) << 32
                | (entry.depth as u64) << 48
                | (entry.bound as u64) << 56
                | u64::from(generation) << 58,
        )
    }

    fn is_empty(self) -> bool {
        self.0 == 0
    }

    fn best_move(self) -> Option<Move> {
        Move::from_bits(self.0 as u16)
    }

    fn depth(self) -> i32 {
        (self.0 >> 48) as i32 & 0xff
    }

    fn bound(self) -> Bound {
        match (self.0 >> 56) & 3 {
            1 => Bound::Upper,
            2 => Bound::Lower,
            _ => Bound::Exact,
        }
    }

    fn generation(self) -> u32 {
        (self.0 >> 58) as u32 & GENERATION_MASK
    }

    fn entry(self) -> Entry {
        let field = |shift| i32::from((self.0 >> shift) as u16) - SCORE_OFFSET;
        Entry {
            depth: self.depth(),
            bound: self.bound(),
            best_move: self.best_move(),
            score: field(16),
            eval: Some(field(32)).filter(|&eval| eval != NO_EVAL),
        }
    }
}

// Threads share slots without a lock. The first field is the key XOR the word, so
// a reader that sees halves of two writes finds a key that does not match.
#[derive(Default)]
struct Slot {
    check: AtomicU64,
    word: AtomicU64,
}

impl Slot {
    fn word(&self) -> Word {
        Word(self.word.load(Relaxed))
    }

    fn matches(&self, key: u64, word: Word) -> bool {
        self.check.load(Relaxed) == key ^ word.0
    }

    fn set(&self, key: u64, word: Word) {
        self.check.store(key ^ word.0, Relaxed);
        self.word.store(word.0, Relaxed);
    }
}

#[repr(C, align(64))]
struct Cluster([Slot; CLUSTER_SIZE]);

pub struct TranspositionTable {
    clusters: Box<[Cluster]>,
    generation: AtomicU32,
}

impl Default for TranspositionTable {
    fn default() -> Self {
        TranspositionTable::new(DEFAULT_MEGABYTES)
            .unwrap_or_else(|| handle_alloc_error(Layout::new::<Cluster>()))
    }
}

impl TranspositionTable {
    pub fn new(megabytes: usize) -> Option<TranspositionTable> {
        let count = megabytes * 1024 * 1024 / size_of::<Cluster>();
        assert!(count > 0);
        let layout = Layout::array::<Cluster>(count).ok()?;
        // SAFETY: the layout is not empty, zeroed atomics are valid clusters, and the
        // box frees the memory with the same layout.
        let clusters = unsafe {
            let memory = alloc_zeroed(layout).cast::<Cluster>();
            if memory.is_null() {
                return None;
            }
            Box::from_raw(std::ptr::slice_from_raw_parts_mut(memory, count))
        };
        Some(TranspositionTable {
            clusters,
            generation: AtomicU32::new(0),
        })
    }

    pub fn clear(&self) {
        for slot in self.clusters.iter().flat_map(|cluster| &cluster.0) {
            slot.check.store(0, Relaxed);
            slot.word.store(0, Relaxed);
        }
    }

    pub fn new_search(&self) {
        self.generation.fetch_add(1, Relaxed);
    }

    fn cluster(&self, key: u64) -> &Cluster {
        let index = (key & 0xffff_ffff) * self.clusters.len() as u64;
        &self.clusters[(index >> 32) as usize]
    }

    pub fn prefetch(&self, key: u64) {
        #[cfg(target_arch = "x86_64")]
        {
            use std::arch::x86_64::{_MM_HINT_T0, _mm_prefetch};
            // SAFETY: a prefetch has no effect on memory, and SSE is always present.
            unsafe { _mm_prefetch::<_MM_HINT_T0>(std::ptr::from_ref(self.cluster(key)).cast()) }
        }
        #[cfg(not(target_arch = "x86_64"))]
        let _ = key;
    }

    pub fn probe(&self, key: u64) -> Option<Entry> {
        for slot in &self.cluster(key).0 {
            let word = slot.word();
            if word.is_empty() {
                return None;
            }
            if slot.matches(key, word) {
                return Some(word.entry());
            }
        }
        None
    }

    // Keeps the known move if the new entry has none. Otherwise it replaces an entry
    // from an older search first, then a shallow one.
    pub fn store(&self, key: u64, mut entry: Entry) {
        debug_assert!((0..=0xff).contains(&entry.depth));
        let generation = self.generation.load(Relaxed) & GENERATION_MASK;
        let slots = &self.cluster(key).0;
        let mut replaced = &slots[0];
        for slot in slots {
            let word = slot.word();
            if word.is_empty() || slot.matches(key, word) {
                entry.best_move = entry.best_move.or(word.best_move());
                replaced = slot;
                break;
            }
            let candidate = replaced.word();
            let candidate_is_current = candidate.generation() == generation;
            let is_valuable = word.generation() == generation || word.bound() == Bound::Exact;
            let is_shallower = word.depth() < candidate.depth();
            let preference = 2 * i32::from(candidate_is_current) - 2 * i32::from(is_valuable)
                + i32::from(is_shallower);
            if preference > 0 {
                replaced = slot;
            }
        }
        replaced.set(key, Word::new(entry, generation));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::Square;

    fn entry(score: i32) -> Entry {
        Entry {
            depth: 3,
            bound: Bound::Exact,
            best_move: None,
            score,
            eval: Some(-score),
        }
    }

    #[test]
    fn stores_every_field() {
        let table = TranspositionTable::new(1).unwrap();
        let best_move = Some(Move::normal(Square::new(4, 1), Square::new(4, 3)));
        for (key, eval) in [(0, None), (1 << 32, Some(-31000))] {
            assert_eq!(table.probe(key), None);
            let entry = Entry {
                depth: 128,
                bound: Bound::Lower,
                best_move,
                score: -32000,
                eval,
            };
            table.store(key, entry);
            assert_eq!(table.probe(key), Some(entry));
        }
        table.clear();
        assert_eq!(table.probe(0), None);
    }

    #[test]
    fn updates_keep_the_move_when_the_generation_wraps() {
        let table = TranspositionTable::new(1).unwrap();
        let best_move = Some(Move::normal(Square::new(4, 1), Square::new(4, 3)));
        for i in 0..40 {
            table.new_search();
            table.store(
                7,
                Entry {
                    best_move: best_move.filter(|_| i == 0),
                    ..entry(i)
                },
            );
            let found = table.probe(7).unwrap();
            assert_eq!((found.best_move, found.score), (best_move, i));
        }
    }

    #[test]
    fn halves_of_two_writes_match_neither_key() {
        let table = TranspositionTable::new(1).unwrap();
        let (a, b) = (0, 1 << 63);
        let slot = &table.clusters[0].0[0];
        let word = |score| Word::new(entry(score), 0).0;
        slot.check.store(a ^ word(17), Relaxed);
        slot.word.store(word(42), Relaxed);
        assert_eq!((table.probe(a), table.probe(b)), (None, None));
        slot.word.store(word(17), Relaxed);
        assert_eq!(table.probe(a), Some(entry(17)));
    }

    #[test]
    fn threads_never_read_the_score_of_another_key() {
        let table = TranspositionTable::new(1).unwrap();
        std::thread::scope(|scope| {
            for id in 0..3 {
                let table = &table;
                scope.spawn(move || {
                    for round in 0..20_000 {
                        let score = id * 4 + round % 4;
                        let key = (score as u64) << 32;
                        table.store(key, entry(score));
                        if let Some(found) = table.probe(key) {
                            assert_eq!(found, entry(score));
                        }
                    }
                });
            }
        });
    }
}
