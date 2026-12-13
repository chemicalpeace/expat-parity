//! The allocation tracker (`MALLOC_TRACKER`, `expat_heap_increase_tolerable`,
//! `XML_SetAllocTrackerMaximumAmplification`,
//! `XML_SetAllocTrackerActivationThreshold`; `xmlparse.c` 860-1060,
//! 3150-3200).
//!
//! libexpat counts every byte its parser allocates through `MALLOC` and
//! `REALLOC` (`sizeof(size_t) + EXPAT_MALLOC_PADDING + size` each, minus
//! what it frees; the input buffer and the content models handed to the
//! element declaration handler are allocated outside the tracker) and refuses an allocation, reporting `XML_ERROR_NO_MEMORY`, when
//! the new total is at or above the activation threshold (64 MiB) *and*
//! `total / countBytesDirect` exceeds the maximum amplification (100.0).
//!
//! The port does not allocate the C data structures, so it cannot count
//! C's allocations directly. Instead it *charges* the tracker with C's
//! allocations, one event per C `MALLOC`, `REALLOC` and `FREE`, at the
//! same point of the parse and with this target's C sizes (decision
//! D-034, replacing D-030's upper bound; `docs/DTD-SECURITY.md` section 5):
//!
//! - the parser's creation and `XML_ParserFree` as C's individual
//!   allocations ([`CREATION_CHARGE`] is their sum);
//! - the attribute array and the hash tables (through [`Heap`]);
//! - the string pools (simulated by [`PoolShadow`], which replays C's block
//!   strategy on lengths and where `XmlConvert` stops before a growth),
//!   tag buffers and their free list, namespace bindings, open-entity
//!   records, default-attribute arrays and their per-element hash tables,
//!   the content-model scaffold, external entity parsers.
//!
//! The differential tests compare the two event streams event by event
//! (direction, size, refusal, running total, peak) from creation through
//! `XML_ParserFree` (`tracker_events.rs`, `tracker_stages.rs`), and the
//! fuzz targets require the same traces and events under tight limits.
//!
//! ```
//! # #[cfg(feature = "internal-api")] {
//! use expat::internal::parse::AllocTracker;
//! let mut t = AllocTracker::default();
//! assert!(t.alloc(1 << 20, 1)); // below the 64 MiB activation threshold
//! t.set_activation_threshold(0);
//! assert!(!t.alloc(1 << 20, 1)); // now the amplification counts
//! # }
//! ```

use crate::fallible::TryGrow;
use super::c_layout;
use crate::heap::{BLOCK_HEADER_SIZE, Heap, NoMemory, POINTER_SIZE};

/// `sizeof(size_t) + EXPAT_MALLOC_PADDING`: the tracker's header per
/// allocation. `EXPAT_MALLOC_ALIGNMENT` is `sizeof(union { long long l;
/// void *p; })`, 8 on every supported target, and the padding fills the
/// header up to it.
pub const MALLOC_HEADER: u64 = c_layout::MALLOC_HEADER as u64;

/// `EXPAT_ALLOC_TRACKER_MAXIMUM_AMPLIFICATION_DEFAULT`.
pub const ALLOC_MAXIMUM_AMPLIFICATION_DEFAULT: f32 = 100.0;

/// `EXPAT_ALLOC_TRACKER_ACTIVATION_THRESHOLD_DEFAULT` (64 MiB).
pub const ALLOC_ACTIVATION_THRESHOLD_DEFAULT: u64 = 67_108_864;

/// What `parserCreate` allocates after the parser structure, in C's
/// order: `m_atts` (`INIT_ATTS_SIZE` `ATTRIBUTE`s, `xmlparse.c` 1405) and
/// `m_dataBuf` (`INIT_DATA_BUF_SIZE` characters, 1410).
const CREATION_ARRAYS: [usize; 2] = [
    super::INIT_ATTS_SIZE * c_layout::ATTRIBUTE,
    super::INIT_DATA_BUF_SIZE,
];

/// `dtdCreate`'s allocation (`xmlparse.c` 7865): the DTD structure. A
/// parameter entity parser shares its parent's DTD and allocates none.
const CREATION_DTD: usize = c_layout::DTD;

/// What `parserCreate` charges to the tracker for a parser with its own
/// DTD and no protocol encoding name: the parser structure (counted
/// directly, `xmlparse.c` 1304-1395), `m_atts`, `m_dataBuf` and the DTD,
/// each with its `MALLOC_HEADER`. Derived from the C layout of the
/// target ([`c_layout::PARSER`], [`c_layout::DTD`]): 3,040 bytes on 64-bit
/// Unix, 3,008 on 64-bit Windows (its parser structure is 32 bytes
/// smaller, four `unsigned long` members). Since stage 3 of D-034 it is
/// charged as C's four separate allocations; `tracker_sizes.rs` checks the
/// sizes against the C compiler and `tracker_events.rs` the events against
/// C's on every CI platform.
///
/// Rollback (D-034): setting this to 16,384 restores the old upper bound;
/// the excess is then charged with the parser structure.
pub const CREATION_CHARGE: u64 = (c_layout::PARSER + CREATION_ARRAYS[0] + CREATION_ARRAYS[1] + CREATION_DTD) as u64
    + 4 * MALLOC_HEADER;

/// The parser structure's charge: `CREATION_CHARGE` minus the arrays and
/// the DTD (exactly `sizeof(struct XML_ParserStruct)` plus the header
/// unless the rollback is in effect).
const PARSER_STRUCT_CHARGE: u64 =
    CREATION_CHARGE - (CREATION_ARRAYS[0] + CREATION_ARRAYS[1] + CREATION_DTD) as u64 - 3 * MALLOC_HEADER;

/// `INIT_BLOCK_SIZE` of the string pools.
const INIT_BLOCK_SIZE: i64 = 1024;


/// One change of the tracker's count, for the per-event comparison with
/// libexpat's tracker (D-034): what `expat_heap_stat` reports in C.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TrackerEvent {
    /// An increase (charge) rather than a decrease (release).
    pub increase: bool,
    /// The increase was refused; the count did not change.
    pub refused: bool,
    /// Bytes of the change.
    pub size: u64,
    /// `bytes_allocated` after the event.
    pub total: u64,
    /// `peak_bytes_allocated` after the event.
    pub peak: u64,
}

/// A parser's shared control as the tracker holds it: ignored by
/// comparisons, which are about the counts.
#[derive(Debug, Clone, Default)]
pub struct SharedControl(pub Option<alloc::sync::Arc<super::Control>>);

impl PartialEq for SharedControl {
    fn eq(&self, _other: &Self) -> bool {
        true
    }
}

/// The memory functions of a parser created with `XML_ParserCreate_MM`,
/// as the allocation tracker drives them: one call wherever libexpat
/// calls `malloc_fcn`, `realloc_fcn` or `free_fcn`, with libexpat's sizes
/// (an allocation's size includes the header `expat_malloc` adds). The
/// port keeps its data in Rust collections; a suite only sees the calls,
/// so that an allocator that fails, counts or limits behaves as with
/// libexpat. Sizes identify blocks: `realloc` and `free` name the size the
/// block was allocated with.
pub trait MemorySuite: Send + Sync {
    /// `malloc_fcn(size)`; `false` is `NULL` (out of memory).
    fn malloc(&self, size: usize) -> bool;
    /// `realloc_fcn` of a block of `old` bytes to `size` bytes; `false` is
    /// `NULL` (the block keeps its size).
    fn realloc(&self, old: usize, size: usize) -> bool;
    /// `free_fcn` of a block of `size` bytes.
    fn free(&self, size: usize);
    /// `malloc_fcn(size)` for a content model handed to the element
    /// declaration handler, which the application frees; `false` is
    /// `NULL`.
    fn content_model(&self, size: usize) -> bool {
        self.malloc(size)
    }
}

/// A parser's [`MemorySuite`] as the tracker holds it: ignored by
/// comparisons, which are about the counts.
#[derive(Clone, Default)]
pub struct SharedSuite(pub Option<alloc::sync::Arc<dyn MemorySuite>>);

impl core::fmt::Debug for SharedSuite {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(if self.0.is_some() { "SharedSuite(Some)" } else { "SharedSuite(None)" })
    }
}

impl PartialEq for SharedSuite {
    fn eq(&self, _other: &Self) -> bool {
        true
    }
}

/// `MALLOC_TRACKER` of the root parser.
#[derive(Debug, Clone, PartialEq)]
pub struct AllocTracker {
    /// `bytesAllocated`: what the port has charged and not released.
    pub bytes_allocated: u64,
    /// The highest `bytes_allocated` so far.
    pub peak_bytes_allocated: u64,
    /// The parser's shared control, where a handler leaves new limits
    /// (`XML_SetAllocTracker*` during a parse); they are applied before the
    /// next check, as libexpat applies them at once.
    pub control: SharedControl,
    /// `bytesAllocatedWhenLastReset`: the count when `XML_ParserReset`
    /// was last called; the limit applies to what was charged since.
    pub bytes_allocated_when_last_reset: u64,
    /// `maximumAmplificationFactor` (>= 1.0)
    pub maximum_amplification_factor: f32,
    /// `activationThresholdBytes`
    pub activation_threshold_bytes: u64,
    /// Every change of the count while enabled ([`AllocTracker::log_events`]),
    /// for the per-event comparison with C (tests only; `None` normally).
    pub events: Option<alloc::vec::Vec<TrackerEvent>>,
    /// The increases [`AllocTracker::charge_creation`] made, in order
    /// (the parser structure, `m_atts`, `m_dataBuf`, the DTD, the encoding
    /// name), so that [`AllocTracker::log_events`], switched on after the
    /// parser exists, can report them as C does: one event each.
    creation: [u64; 5],
    /// Allocation failure injection (tests only; `None` normally): the
    /// number of allocator calls still granted before every further one
    /// fails ([`AllocTracker::fail_allocations_after`]).
    fail_after: Option<u64>,
    /// The memory functions of `XML_ParserCreate_MM` (`None`: the port's
    /// own allocations only).
    pub suite: SharedSuite,
}

impl Default for AllocTracker {
    fn default() -> Self {
        AllocTracker {
            bytes_allocated: 0,
            peak_bytes_allocated: 0,
            bytes_allocated_when_last_reset: 0,
            control: SharedControl::default(),
            maximum_amplification_factor: ALLOC_MAXIMUM_AMPLIFICATION_DEFAULT,
            activation_threshold_bytes: ALLOC_ACTIVATION_THRESHOLD_DEFAULT,
            events: None,
            creation: [0; 5],
            fail_after: None,
            suite: SharedSuite::default(),
        }
    }
}

impl AllocTracker {
    /// Starts (or stops, discarding them) recording every change of the
    /// count as a [`TrackerEvent`].
    /// The parser's creation allocations are recorded first, one event
    /// each as [`AllocTracker::charge_creation`] charged them; anything
    /// charged after them and before this call as one more event.
    pub fn log_events(&mut self, on: bool) {
        self.events = on.then(alloc::vec::Vec::new);
        if !on {
            return;
        }
        let (now, peak) = (self.bytes_allocated, self.peak_bytes_allocated);
        let mut total = 0u64;
        let mut events = alloc::vec::Vec::new();
        for size in self.creation.into_iter().take_while(|&s| s > 0) {
            total = total.saturating_add(size);
            events.push(TrackerEvent {
                increase: true,
                refused: false,
                size,
                total,
                peak: total,
            });
        }
        if now > total {
            events.push(TrackerEvent {
                increase: true,
                refused: false,
                size: now - total,
                total: now,
                peak,
            });
        }
        self.events = Some(events);
    }

    /// Allocation failure injection for the differential tests: after
    /// `calls` more allocator calls every further one fails, as with a
    /// `malloc_fcn`/`realloc_fcn` passed to `XML_ParserCreate_MM` that
    /// starts returning `NULL` (`None` switches it off). An allocator call
    /// is what C passes to the memory suite after its own checks: a tracked
    /// `MALLOC` or growing `REALLOC` that the tracker allowed, the input
    /// buffer of `XML_GetBuffer` and the content models handed to the
    /// element declaration handler. A failed call is not recorded as a
    /// tracker event (C reports none).
    pub fn fail_allocations_after(&mut self, calls: Option<u64>) {
        self.fail_after = calls;
    }

    /// One allocator call (see [`AllocTracker::fail_allocations_after`]):
    /// `false` = it fails.
    pub fn allocator_call(&mut self) -> bool {
        match self.fail_after.as_mut() {
            None => true,
            Some(0) => false,
            Some(n) => {
                *n -= 1;
                true
            }
        }
    }

    /// `malloc_fcn(size)` outside the tracker (the input buffer): the
    /// failure injection, then the suite; `false` = it fails.
    pub fn untracked_malloc(&mut self, size: usize) -> bool {
        self.allocator_call() && self.suite.0.as_ref().is_none_or(|s| s.malloc(size))
    }

    /// `free_fcn` of a block from [`AllocTracker::untracked_malloc`].
    pub fn untracked_free(&mut self, size: usize) {
        if let Some(s) = &self.suite.0 {
            s.free(size);
        }
    }

    /// `malloc_fcn(size)` of a content model for the element declaration
    /// handler: the failure injection, then the suite.
    pub fn content_model_malloc(&mut self, size: usize) -> bool {
        self.allocator_call() && self.suite.0.as_ref().is_none_or(|s| s.content_model(size))
    }

    fn suite_malloc(&self, size: u64) -> bool {
        match &self.suite.0 {
            None => true,
            Some(s) => usize::try_from(size).is_ok_and(|n| s.malloc(n)),
        }
    }

    fn suite_realloc(&self, old: u64, size: u64) -> bool {
        match &self.suite.0 {
            None => true,
            Some(s) => match (usize::try_from(old), usize::try_from(size)) {
                (Ok(o), Ok(n)) => s.realloc(o, n),
                _ => false,
            },
        }
    }

    fn suite_free(&self, size: u64) {
        if let (Some(s), Ok(n)) = (&self.suite.0, usize::try_from(size)) {
            s.free(n);
        }
    }

    fn record(&mut self, increase: bool, refused: bool, size: u64) {
        let (total, peak) = (self.bytes_allocated, self.peak_bytes_allocated);
        if let Some(e) = self.events.as_mut() {
            e.push(TrackerEvent {
                increase,
                refused,
                size,
                total,
                peak,
            });
        }
    }

    /// Lowers the count by `size` (a release), recorded as an event.
    pub fn release(&mut self, size: u64) {
        self.bytes_allocated = self.bytes_allocated.saturating_sub(size);
        if size > 0 {
            self.record(false, false, size);
        }
    }

    /// `increase_tolerable` that records a refusal.
    fn tolerable(&mut self, increase: u64, direct: u64) -> bool {
        if let Some(c) = &self.control.0
            && let Some((maximum, threshold)) = c.take_tracker_pending()
        {
            if let Some(f) = maximum {
                let _ = self.set_maximum_amplification(f);
            }
            if let Some(b) = threshold {
                self.activation_threshold_bytes = b;
            }
        }
        let ok = self.increase_tolerable(increase, direct);
        if !ok {
            self.record(true, true, increase);
            return false;
        }
        // C asks the memory suite only after the tracker allowed it.
        self.allocator_call()
    }

    /// `setAllocTrackerMaximumAmplification` on a root parser: `false`,
    /// and no change, for NaN or a value below 1.0.
    pub fn set_maximum_amplification(&mut self, factor: f32) -> bool {
        if factor.is_nan() || factor < 1.0 {
            return false;
        }
        self.maximum_amplification_factor = factor;
        true
    }

    /// `setAllocTrackerActivationThreshold` on a root parser: any value.
    pub fn set_activation_threshold(&mut self, bytes: u64) -> bool {
        self.activation_threshold_bytes = bytes;
        true
    }

    /// `expat_heap_increase_tolerable` (`xmlparse.c` 860-894) with the root
    /// parser's direct byte count `direct`.
    pub fn increase_tolerable(&self, increase: u64, direct: u64) -> bool {
        let allocated = self
            .bytes_allocated
            .saturating_sub(self.bytes_allocated_when_last_reset);
        let Some(new_total) = allocated.checked_add(increase) else {
            return false;
        };
        if new_total >= self.activation_threshold_bytes {
            // Like C: `(float)newTotal / (float)countBytesDirect`, which is
            // +infinity when nothing was read directly.
            let amplification = new_total as f32 / direct as f32;
            if amplification > self.maximum_amplification_factor {
                return false;
            }
        }
        true
    }

    fn add(&mut self, increase: u64) {
        self.bytes_allocated = self.bytes_allocated.saturating_add(increase);
        if self.bytes_allocated > self.peak_bytes_allocated {
            self.peak_bytes_allocated = self.bytes_allocated;
        }
        self.record(true, false, increase);
    }

    /// Charges `MALLOC(size)`; `false` = C's `expat_malloc` returns
    /// `NULL` (nothing is charged).
    pub fn alloc(&mut self, size: usize, direct: u64) -> bool {
        let Some(increase) = u64::try_from(size)
            .ok()
            .and_then(|s| s.checked_add(MALLOC_HEADER))
        else {
            return false;
        };
        if !self.tolerable(increase, direct) || !self.suite_malloc(increase) {
            return false;
        }
        self.add(increase);
        true
    }

    /// Charges `REALLOC` of an allocation of `old` bytes to `size` bytes;
    /// `false` = refused (the allocation keeps its size). A decrease is
    /// always granted.
    pub fn realloc(&mut self, old: usize, size: usize, direct: u64) -> bool {
        let (old, size) = (old as u64, size as u64);
        let (old_block, new_block) = (old.saturating_add(MALLOC_HEADER), size.saturating_add(MALLOC_HEADER));
        if size > old {
            if !self.tolerable(size - old, direct) || !self.suite_realloc(old_block, new_block) {
                return false;
            }
            self.add(size - old);
        } else {
            // A shrinking `realloc_fcn` that fails leaves the block as it
            // was; libexpat's callers only shrink what they keep.
            let _ = self.suite_realloc(old_block, new_block);
            self.release(old - size);
        }
        true
    }

    /// Releases a charged allocation of `size` bytes (`FREE`).
    pub fn free(&mut self, size: usize) {
        let block = (size as u64).saturating_add(MALLOC_HEADER);
        self.suite_free(block);
        self.release(block);
    }

    /// `parserCreate` of an external entity parser (`xmlparse.c`
    /// 1298-1470), checked against the root parser's limits: the parser
    /// structure is checked before it is counted (1304-1311), then
    /// `m_atts`, `m_dataBuf`, the DTD of a general entity parser
    /// (`own_dtd`; a parameter entity parser shares its parent's) and the
    /// copy of the encoding name are allocated in this order. On a refusal
    /// C frees what it allocated (the arrays in reverse order, then the
    /// structure; after a refused encoding name `XML_ParserFree` releases
    /// the DTD, `m_atts`, `m_dataBuf` and the structure) and returns
    /// `NULL`: `false`, the count back where it was.
    pub fn charge_child_creation(&mut self, encoding_name_len: Option<usize>, own_dtd: bool, direct: u64) -> bool {
        if !self.tolerable(PARSER_STRUCT_CHARGE, direct) || !self.suite_malloc(PARSER_STRUCT_CHARGE) {
            return false;
        }
        self.add(PARSER_STRUCT_CHARGE);
        if !self.alloc(CREATION_ARRAYS[0], direct) {
            self.release_parser_struct();
            return false;
        }
        if !self.alloc(CREATION_ARRAYS[1], direct) {
            self.free(CREATION_ARRAYS[0]);
            self.release_parser_struct();
            return false;
        }
        if own_dtd && !self.alloc(CREATION_DTD, direct) {
            self.free(CREATION_ARRAYS[1]);
            self.free(CREATION_ARRAYS[0]);
            self.release_parser_struct();
            return false;
        }
        if let Some(n) = encoding_name_len
            && !self.alloc(n.saturating_add(1), direct)
        {
            // `XML_ParserFree` of the new parser (1925-1941): the DTD
            // (its tables have no slots yet), `m_atts`, `m_dataBuf`,
            // the structure.
            if own_dtd {
                self.free(CREATION_DTD);
            }
            self.free(CREATION_ARRAYS[0]);
            self.free(CREATION_ARRAYS[1]);
            self.release_parser_struct();
            return false;
        }
        true
    }

    /// `FREE(parser, p)` of `dtdDestroy`: the DTD structure.
    pub fn release_dtd(&mut self) {
        self.free(CREATION_DTD);
    }

    /// `FREE(parser, parser)` at the end of `XML_ParserFree`: the parser
    /// structure.
    pub fn release_parser_struct(&mut self) {
        self.suite_free(PARSER_STRUCT_CHARGE);
        self.release(PARSER_STRUCT_CHARGE);
    }

    /// `XML_ParserReset` with a memory suite: `FREE` of the protocol
    /// encoding name of the parser being reset (`name_block`, as
    /// [`AllocTracker::creation_name_block`] gave it) and `MALLOC` of the
    /// copy of the new one (`copyString` in `parserInit`). `false` when
    /// that copy fails (libexpat then returns `XML_FALSE`).
    pub fn reset_encoding_name(&self, name_block: Option<u64>, new_name_len: Option<usize>) -> bool {
        if let Some(b) = name_block {
            self.suite_free(b);
        }
        match new_name_len {
            Some(n) => self.suite_malloc((n as u64).saturating_add(1).saturating_add(MALLOC_HEADER)),
            None => true,
        }
    }

    /// Counts an allocation of `size` bytes that a reset parser keeps from
    /// before the reset (no suite call: the block exists already).
    pub fn keep(&mut self, size: usize) {
        self.add((size as u64).saturating_add(MALLOC_HEADER));
    }

    /// The block of the protocol encoding name charged at creation, if any.
    pub fn creation_name_block(&self) -> Option<u64> {
        self.creation.get(4).copied().filter(|&b| b > 0)
    }

    /// Attaches `suite` to a root parser just created and makes the calls
    /// `XML_ParserCreate_MM` makes for what [`AllocTracker::charge_creation`]
    /// charged: the parser structure, then `m_atts`, `m_dataBuf`, the DTD
    /// and the encoding name. `false` when one fails; the blocks allocated
    /// before it are freed in reverse order and the suite is detached, as
    /// libexpat frees them and returns `NULL`.
    pub fn attach_suite(&mut self, suite: alloc::sync::Arc<dyn MemorySuite>) -> bool {
        let sizes = self.creation.map(|c| usize::try_from(c).unwrap_or(usize::MAX));
        let n = self.creation.iter().take_while(|&&c| c > 0).count();
        for (i, &size) in sizes.iter().take(n).enumerate() {
            if !suite.malloc(size) {
                for &prev in sizes.iter().take(i).rev() {
                    suite.free(prev);
                }
                return false;
            }
        }
        self.suite = SharedSuite(Some(suite));
        true
    }

    /// `parserCreate` of a root parser: the parser structure (counted
    /// without a check, 1386-1395), then `m_atts`, `m_dataBuf`, the DTD
    /// and the copy of the protocol encoding name (`copyString` in
    /// `parserInit`) as separate allocations. Nothing can be refused: the
    /// count stays far below the activation threshold, which only the
    /// parser being created could lower.
    pub fn charge_creation(&mut self, encoding_name_len: Option<usize>) {
        self.add(PARSER_STRUCT_CHARGE);
        self.creation = [PARSER_STRUCT_CHARGE, 0, 0, 0, 0];
        let mut sizes = [Some(CREATION_ARRAYS[0]), Some(CREATION_ARRAYS[1]), Some(CREATION_DTD), None];
        sizes[3] = encoding_name_len.map(|n| n.saturating_add(1));
        for (k, size) in (1..).zip(sizes.into_iter().flatten()) {
            let before = self.bytes_allocated;
            let granted = self.alloc(size, 0);
            debug_assert!(granted, "parser creation refused");
            if let Some(slot) = self.creation.get_mut(k) {
                *slot = self.bytes_allocated - before;
            }
        }
    }
}

/// The tracker as a [`Heap`] for the port's hash tables and pool shadows:
/// every request is checked against the root parser's direct byte count.
#[derive(Debug)]
pub struct TrackerHeap<'a> {
    /// The tracker charged.
    pub tracker: &'a mut AllocTracker,
    /// `countBytesDirect` of the root parser at this point.
    pub direct: u64,
}

impl Heap for TrackerHeap<'_> {
    fn alloc(&mut self, size: usize) -> bool {
        self.tracker.alloc(size, self.direct)
    }
    fn realloc(&mut self, old: usize, size: usize) -> bool {
        self.tracker.realloc(old, size, self.direct)
    }
    fn free(&mut self, size: usize) {
        self.tracker.free(size);
    }
}

/// `poolBytesToAllocateFor`: `offsetof(BLOCK, s) + blockSize`.
fn block_bytes(size: i64) -> usize {
    usize::try_from(size).unwrap_or(0).saturating_add(BLOCK_HEADER_SIZE)
}

/// The block structure of one C `STRING_POOL` without its characters:
/// sizes of the blocks in use (newest last) and of the free blocks (C list
/// head last), and the current string as offsets into the newest block.
/// `grow` is `poolGrow` (`xmlparse.c` 8560-8662) on these numbers, so the
/// allocations it charges are C's (D-021 verifies the same strategy with
/// characters, `crate::pool::StringPool`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PoolShadow {
    blocks: alloc::vec::Vec<i64>,
    free_blocks: alloc::vec::Vec<i64>,
    /// `start - blocks->s` (meaningful when `blocks` is not empty).
    start: i64,
    /// `ptr - blocks->s`
    ptr: i64,
}

impl PoolShadow {
    fn end(&self) -> i64 {
        self.blocks.last().copied().unwrap_or(0)
    }

    /// Bytes of all blocks in use and free (for tests).
    pub fn total_block_bytes(&self) -> usize {
        self.blocks
            .iter()
            .chain(self.free_blocks.iter())
            .map(|&s| block_bytes(s))
            .sum()
    }

    /// Bytes charged for the blocks in use and free: each block's size
    /// plus its `MALLOC_HEADER` (what `poolDestroy` releases).
    pub fn charged_bytes(&self) -> u64 {
        let blocks = (self.blocks.len() + self.free_blocks.len()) as u64;
        (self.total_block_bytes() as u64).saturating_add(blocks.saturating_mul(MALLOC_HEADER))
    }

    /// `poolDestroy` (`xmlparse.c` 8433-8446) on the tracker: the blocks in
    /// use, newest (C's list head) first, then the free blocks, head first;
    /// the pool is empty afterwards.
    pub fn destroy(&mut self, t: &mut AllocTracker) {
        for size in core::mem::take(&mut self.blocks).into_iter().rev() {
            t.free(block_bytes(size));
        }
        for size in core::mem::take(&mut self.free_blocks).into_iter().rev() {
            t.free(block_bytes(size));
        }
        self.start = 0;
        self.ptr = 0;
    }

    /// `poolGrow`.
    fn grow<H: Heap + ?Sized>(&mut self, heap: &mut H) -> Result<(), NoMemory> {
        let used = self.end() - self.start;
        // Room for a block in use, and on the free list for every block so
        // that `clear` never allocates (D-061).
        self.blocks.try_room(1)?;
        self.free_blocks
            .try_room(self.blocks.len() + 1)?;
        if let Some(&free_size) = self.free_blocks.last() {
            if self.blocks.is_empty() {
                // `pool->start == NULL`
                self.free_blocks.pop();
                self.blocks.push(free_size);
                self.start = 0;
                self.ptr = 0;
                return Ok(());
            }
            if used < free_size {
                self.free_blocks.pop();
                self.blocks.push(free_size);
                self.ptr -= self.start;
                self.start = 0;
                return Ok(());
            }
        }
        if !self.blocks.is_empty() && self.start == 0 {
            let block_size = used.checked_mul(2).ok_or(NoMemory)?;
            let old = self.end();
            if !heap.realloc(block_bytes(old), block_bytes(block_size)) {
                return Err(NoMemory);
            }
            if let Some(b) = self.blocks.last_mut() {
                *b = block_size;
            }
        } else {
            let block_size = if used < INIT_BLOCK_SIZE {
                INIT_BLOCK_SIZE
            } else {
                used.checked_mul(2).ok_or(NoMemory)?
            };
            if !heap.alloc(block_bytes(block_size)) {
                return Err(NoMemory);
            }
            self.ptr -= self.start;
            self.start = 0;
            self.blocks.push(block_size);
        }
        Ok(())
    }

    /// `poolAppend` of a converted text of `text.len()` UTF-8 bytes: an
    /// empty pool grows first, even for an empty text (`! pool->ptr`), then
    /// the pool grows while the rest of the text does not fit.
    ///
    /// `XmlConvert` writes whole characters only and stops up to three
    /// bytes before the end of a block when the next character does not
    /// fit, but that changes no allocation: it reports
    /// `XML_CONVERT_OUTPUT_EXHAUSTED` exactly when the rest of the text is
    /// longer than the room left (`utf8_toUtf8` compares the lengths; the
    /// Latin-1, ASCII and UTF-16 converters stop at the first character
    /// that does not fit, which exists exactly then), and `poolGrow` sizes
    /// the new block from `end - start`, not from where the conversion
    /// stopped; the characters left over are written after the growth.
    /// The shadow therefore needs only the length (D-034 stage 2; the unit
    /// test checks it against the character-level pool on multi-byte
    /// texts).
    ///
    /// Before each growth the shadow advances over the whole characters
    /// `XmlConvert` wrote into the room left, so that after a refused
    /// growth the current string is as long as C's (`storeEntityValue`'s
    /// caller hands it to the entity declaration handler before returning
    /// the error, `xmlparse.c` 5929-5958).
    pub fn append_text<H: Heap + ?Sized>(&mut self, heap: &mut H, text: &[u8]) -> Result<(), NoMemory> {
        if self.blocks.is_empty() {
            self.grow(heap)?;
        }
        let mut rest = text;
        loop {
            let room = usize::try_from(self.end() - self.ptr).unwrap_or(0);
            if rest.len() <= room {
                self.ptr += i64::try_from(rest.len()).map_err(|_| NoMemory)?;
                return Ok(());
            }
            // The longest prefix of whole UTF-8 characters that fits.
            let mut k = room;
            while k > 0 && rest.get(k).is_some_and(|&b| b & 0xC0 == 0x80) {
                k -= 1;
            }
            self.ptr += i64::try_from(k).map_err(|_| NoMemory)?;
            rest = rest.get(k..).unwrap_or_default();
            self.grow(heap)?;
        }
    }

    /// Whether the pool has a block in use (`poolStart(pool) != NULL`).
    pub fn has_block(&self) -> bool {
        !self.blocks.is_empty()
    }

    /// `poolLength`: characters of the current string.
    pub fn current_len(&self) -> usize {
        usize::try_from(self.ptr - self.start).unwrap_or(0)
    }

    /// `if (! pool->blocks) poolGrow(pool)`: a block for a pool that has
    /// none in use.
    pub fn ensure_block<H: Heap + ?Sized>(&mut self, heap: &mut H) -> Result<(), NoMemory> {
        if self.blocks.is_empty() {
            self.grow(heap)?;
        }
        Ok(())
    }

    /// `poolAppendChars` (`poolGrowUntil`, then the copy) of `n`
    /// characters; the same allocations as `n` calls of `poolAppendChar`.
    /// Nothing is written when a growth is refused (character references
    /// in entity and attribute values, `xmlparse.c` 6970, 7257).
    pub fn append_chars<H: Heap + ?Sized>(&mut self, heap: &mut H, n: usize) -> Result<(), NoMemory> {
        let n = i64::try_from(n).map_err(|_| NoMemory)?;
        while self.end() - self.ptr < n {
            self.grow(heap)?;
        }
        self.ptr += n;
        Ok(())
    }

    /// `poolChop`: drops the last character of the current string.
    pub fn chop(&mut self) {
        if self.ptr > self.start {
            self.ptr -= 1;
        }
    }

    /// `poolFinish`.
    pub fn finish(&mut self) {
        self.start = self.ptr;
    }

    /// `poolDiscard`.
    pub fn discard(&mut self) {
        self.ptr = self.start;
    }

    /// `poolStoreString` + `poolFinish`: the converted `text`, then its NUL.
    pub fn store_text<H: Heap + ?Sized>(&mut self, heap: &mut H, text: &[u8]) -> Result<(), NoMemory> {
        self.append_text(heap, text)?;
        self.append_chars(heap, 1)?;
        self.finish();
        Ok(())
    }

    /// `poolStoreString` + `poolDiscard` (a name looked up in a table and
    /// found there, or not kept).
    pub fn store_text_discard<H: Heap + ?Sized>(&mut self, heap: &mut H, text: &[u8]) -> Result<(), NoMemory> {
        self.append_text(heap, text)?;
        self.append_chars(heap, 1)?;
        self.discard();
        Ok(())
    }

    /// `poolCopyString`: `n` characters and a NUL, finished.
    pub fn copy<H: Heap + ?Sized>(&mut self, heap: &mut H, n: usize) -> Result<(), NoMemory> {
        self.append_chars(heap, n.saturating_add(1))?;
        self.finish();
        Ok(())
    }

    /// `poolCopyStringNoFinish` (or `n` characters and a NUL appended one
    /// by one) + `poolDiscard`.
    pub fn copy_discard<H: Heap + ?Sized>(&mut self, heap: &mut H, n: usize) -> Result<(), NoMemory> {
        self.append_chars(heap, n.saturating_add(1))?;
        self.discard();
        Ok(())
    }

    /// `poolCopyStringN`: `n` characters without a NUL, finished; an empty
    /// pool grows first even for `n == 0`.
    pub fn copy_n<H: Heap + ?Sized>(&mut self, heap: &mut H, n: usize) -> Result<(), NoMemory> {
        if self.blocks.is_empty() {
            self.grow(heap)?;
        }
        self.append_chars(heap, n)?;
        self.finish();
        Ok(())
    }

    /// `poolClear`: every block goes to the free list (the newest first, so
    /// the oldest ends up at the head), nothing is freed.
    pub fn clear(&mut self) {
        if self.free_blocks.is_empty() {
            // C: `pool->freeBlocks = pool->blocks` (list order kept).
            self.free_blocks = core::mem::take(&mut self.blocks);
        } else {
            // C moves the blocks in use onto the free list from the newest:
            // the oldest ends up at the head (vectors keep the head last).
            self.free_blocks.extend(self.blocks.drain(..).rev());
        }
        self.start = 0;
        self.ptr = 0;
    }
}

/// A C `HASH_TABLE`'s allocations without its entries: `power` and
/// `used` (`lookup`, `xmlparse.c` 8248-8335).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TableShadow {
    power: u32,
    used: usize,
}

impl TableShadow {
    /// `hashTableDestroy` on the tracker: each of the `used` entries of
    /// `create_size` bytes, then the slot array.
    pub fn destroy(&mut self, t: &mut AllocTracker, create_size: usize) {
        for _ in 0..self.used {
            t.free(create_size);
        }
        if self.power > 0 {
            t.free((1usize << self.power) * POINTER_SIZE);
        }
        *self = TableShadow::default();
    }

    /// Charges the insertion of a new entry of `create_size` bytes.
    pub fn insert<H: Heap + ?Sized>(&mut self, heap: &mut H, create_size: usize) -> Result<(), NoMemory> {
        if self.power == 0 {
            if !heap.alloc((1usize << 6) * POINTER_SIZE) {
                return Err(NoMemory);
            }
            self.power = 6;
        } else if self.used >> (self.power - 1) != 0 {
            let new_power = self.power + 1;
            if !heap.alloc((1usize << new_power) * POINTER_SIZE) {
                return Err(NoMemory);
            }
            heap.free((1usize << self.power) * POINTER_SIZE);
            self.power = new_power;
        }
        if !heap.alloc(create_size) {
            return Err(NoMemory);
        }
        self.used += 1;
        Ok(())
    }
}

/// `sizeof(TAG)` ([`c_layout::TAG`]).
pub const TAG_SIZE: usize = c_layout::TAG;
/// `INIT_TAG_BUF_SIZE`
pub const INIT_TAG_BUF_SIZE: usize = 32;
/// `sizeof(BINDING)` ([`c_layout::BINDING`]: five pointers and two
/// `size_t`; 56 bytes on 64-bit targets). Before D-034 the port charged
/// six pointers, 8 bytes less than C per binding (DIVERGENCES.md R1).
pub const BINDING_SIZE: usize = c_layout::BINDING;
/// `EXPAND_SPARE`
pub const EXPAND_SPARE: usize = 24;
/// `sizeof(OPEN_INTERNAL_ENTITY)` ([`c_layout::OPEN_INTERNAL_ENTITY`]).
pub const OPEN_ENTITY_SIZE: usize = c_layout::OPEN_INTERNAL_ENTITY;
/// `sizeof(ATTRIBUTE)` ([`c_layout::ATTRIBUTE`]).
pub const ATTRIBUTE_SIZE: usize = c_layout::ATTRIBUTE;
/// `sizeof(NS_ATT)` ([`c_layout::NS_ATT`]: two `unsigned long`s and a
/// pointer; 24 bytes on 64-bit Unix, 16 on Windows x64). Before stage 6 of
/// D-034 the port charged three 8-byte words everywhere.
pub const NS_ATT_SIZE: usize = c_layout::NS_ATT;
/// `sizeof(DEFAULT_ATTRIBUTE)` ([`c_layout::DEFAULT_ATTRIBUTE`]).
pub const DEFAULT_ATTRIBUTE_SIZE: usize = c_layout::DEFAULT_ATTRIBUTE;
/// `sizeof(NAME_AND_DEFAULT_ATTRIBUTE)`
/// ([`c_layout::NAME_AND_DEFAULT_ATTRIBUTE`]: a pointer, `size_t attIndex`
/// and `bool initialized`; 24 bytes on 64-bit targets). Before D-034 the
/// port charged two pointers, 8 bytes less than C per entry
/// (DIVERGENCES.md R1).
pub const NAME_AND_DEFAULT_ATTRIBUTE_SIZE: usize = c_layout::NAME_AND_DEFAULT_ATTRIBUTE;
/// `sizeof(CONTENT_SCAFFOLD)` ([`c_layout::CONTENT_SCAFFOLD`]).
pub const CONTENT_SCAFFOLD_SIZE: usize = c_layout::CONTENT_SCAFFOLD;
/// `INIT_SCAFFOLD_ELEMENTS`
pub const INIT_SCAFFOLD_ELEMENTS: usize = 32;
/// `sizeof(*dtd->scaffIndex)`: a `size_t` since libexpat 2.11.0 (an `int`
/// before).
pub const SCAFF_INDEX_ELEMENT_SIZE: usize = core::mem::size_of::<usize>();

/// Every structure size the tracker charges, by C name, for the
/// comparison with the C compiler's `sizeof` / `offsetof`
/// (`tests/tests/tracker_sizes.rs`, on every CI platform).
pub const TRACKER_SIZES: &[(&str, usize)] = &[
    ("TAG", TAG_SIZE),
    ("UNKNOWN_ENCODING", super::c_layout::UNKNOWN_ENCODING),
    ("BINDING", BINDING_SIZE),
    ("PREFIX", super::dtd::PREFIX_SIZE),
    ("ENTITY", super::dtd::ENTITY_SIZE),
    ("CONTENT_SCAFFOLD", CONTENT_SCAFFOLD_SIZE),
    ("BLOCK_HEADER", BLOCK_HEADER_SIZE),
    ("ATTRIBUTE_ID", super::dtd::ATTRIBUTE_ID_SIZE),
    ("DEFAULT_ATTRIBUTE", DEFAULT_ATTRIBUTE_SIZE),
    ("NAME_AND_DEFAULT_ATTRIBUTE", NAME_AND_DEFAULT_ATTRIBUTE_SIZE),
    ("NS_ATT", NS_ATT_SIZE),
    ("ELEMENT_TYPE", super::dtd::ELEMENT_TYPE_SIZE),
    ("OPEN_INTERNAL_ENTITY", OPEN_ENTITY_SIZE),
    ("ATTRIBUTE", ATTRIBUTE_SIZE),
    ("NAMED_PTR", POINTER_SIZE),
    ("MALLOC_HEADER", MALLOC_HEADER as usize),
    ("SCAFF_INDEX_ELEMENT", SCAFF_INDEX_ELEMENT_SIZE),
    ("PARSER", c_layout::PARSER),
    ("DTD", c_layout::DTD),
    ("PARSER_M_POSITION", c_layout::PARSER_M_POSITION),
    ("ACCOUNTING", c_layout::ACCOUNTING),
    ("MALLOC_TRACKER", c_layout::MALLOC_TRACKER),
    ("ENTITY_STATS", c_layout::ENTITY_STATS),
    ("ENTITY_ANALYSIS_TASK", c_layout::ENTITY_ANALYSIS_TASK),
];

/// A `TAG` of `m_tagStack` as far as its allocations go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OpenTag {
    /// Bytes of `buf` (`bufEnd - buf.raw`).
    pub size: usize,
    /// Bytes of the converted name (`name.strLen`).
    pub name_len: usize,
    /// Bytes of the raw name in the input encoding (`rawNameLength`).
    pub raw_len: usize,
    /// The raw name is in `buf` (`rawName == buf.raw + nameLen`).
    pub raw_stored: bool,
}

/// The tracker with the shadows of C's structures whose allocations depend
/// on the input.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Tracker {
    /// The byte count and the limits.
    pub t: AllocTracker,
    /// `m_tempPool`
    pub temp_pool: PoolShadow,
    /// `m_temp2Pool`
    pub temp2_pool: PoolShadow,
    /// `dtd->pool`
    pub dtd_pool: PoolShadow,
    /// `dtd->entityValuePool`
    pub entity_value_pool: PoolShadow,
    /// The open tags (`m_tagStack`), innermost last.
    pub open_tags: alloc::vec::Vec<OpenTag>,
    /// Buffer sizes of `m_freeTagList`, head last.
    pub free_tags: alloc::vec::Vec<usize>,
    /// `uriAlloc` of each binding, by binding id.
    pub binding_alloc: alloc::vec::Vec<usize>,
    /// `m_nsAttsPower`
    pub ns_atts_power: u32,
    /// Allocated `CONTENT_SCAFFOLD` elements (`dtd->scaffSize`).
    pub scaff_size: usize,
    /// Allocated `dtd->scaffIndex` elements (`dtd->scaffIndexSize`).
    pub scaff_index_size: usize,
    /// `m_groupSize`
    pub group_size: usize,
}

impl Tracker {
    /// A [`Heap`] over the tracker for the direct byte count `direct`.
    pub fn heap(&mut self, direct: u64) -> TrackerHeap<'_> {
        TrackerHeap {
            tracker: &mut self.t,
            direct,
        }
    }

    /// A pool shadow and a heap over the tracker at the same time.
    pub fn pool(&mut self, which: Pool, direct: u64) -> (&mut PoolShadow, TrackerHeap<'_>) {
        let p = match which {
            Pool::Temp => &mut self.temp_pool,
            Pool::Temp2 => &mut self.temp2_pool,
            Pool::Dtd => &mut self.dtd_pool,
            Pool::EntityValue => &mut self.entity_value_pool,
        };
        (
            p,
            TrackerHeap {
                tracker: &mut self.t,
                direct,
            },
        )
    }

    /// `poolStoreString` + `poolFinish` of the converted `text` in `which`.
    pub fn store_text(&mut self, which: Pool, text: &[u8], direct: u64) -> Result<(), NoMemory> {
        let (p, mut h) = self.pool(which, direct);
        p.store_text(&mut h, text)
    }

    /// `poolStoreString` + `poolDiscard` of the converted `text` in `which`.
    pub fn store_text_discard(&mut self, which: Pool, text: &[u8], direct: u64) -> Result<(), NoMemory> {
        let (p, mut h) = self.pool(which, direct);
        p.store_text_discard(&mut h, text)
    }

    /// `poolCopyString` of `n` characters in `which`.
    pub fn copy(&mut self, which: Pool, n: usize, direct: u64) -> Result<(), NoMemory> {
        let (p, mut h) = self.pool(which, direct);
        p.copy(&mut h, n)
    }

    /// `n` characters and a NUL appended to `which`, then discarded.
    pub fn copy_discard(&mut self, which: Pool, n: usize, direct: u64) -> Result<(), NoMemory> {
        let (p, mut h) = self.pool(which, direct);
        p.copy_discard(&mut h, n)
    }

    /// Bytes charged for the structures a parser owns itself and C's
    /// `XML_ParserFree` releases, beyond its creation charge: `m_tempPool`,
    /// `m_temp2Pool`, the tag stack and free tag list, the bindings,
    /// `m_nsAtts` and `m_groupConnector`. Not included: the DTD's pools,
    /// tables and scaffold, which an external parameter entity parser
    /// shares with its parent (D-032).
    pub fn own_bytes(&self) -> u64 {
        let h = MALLOC_HEADER;
        let sz = |n: usize| n as u64;
        let tags = self
            .open_tags
            .iter()
            .map(|t| t.size)
            .chain(self.free_tags.iter().copied())
            .map(|b| sz(TAG_SIZE) + h + sz(b) + h)
            .sum::<u64>();
        let bindings = self
            .binding_alloc
            .iter()
            .filter(|&&a| a > 0)
            .map(|&a| sz(BINDING_SIZE) + h + sz(a) + h)
            .sum::<u64>();
        let ns_atts = if self.ns_atts_power == 0 {
            0
        } else {
            sz((1usize << self.ns_atts_power) * NS_ATT_SIZE) + h
        };
        let group = if self.group_size == 0 { 0 } else { sz(self.group_size) + h };
        self.temp_pool
            .charged_bytes()
            .saturating_add(self.temp2_pool.charged_bytes())
            .saturating_add(tags)
            .saturating_add(bindings)
            .saturating_add(ns_atts)
            .saturating_add(group)
    }

    /// The start tag of an element with a converted name of `name_len`
    /// bytes and a raw name of `raw_len` bytes: a `TAG` from the free list
    /// or a new one, its buffer doubled while the name does not fit before
    /// `bufEnd - 1` (`doContent`, `xmlparse.c` 3750-3800; where
    /// `XmlConvert` stops inside the buffer changes no allocation, see
    /// [`PoolShadow::append_text`]). The raw name is copied into the buffer
    /// later, by [`Tracker::store_raw_names`] (D-034 stage 5; the port
    /// charged it here before).
    pub fn open_tag(&mut self, name_len: usize, raw_len: usize, direct: u64) -> Result<(), NoMemory> {
        // Room for the tag, and on the free list for every tag so that
        // `close_tag` never allocates (D-061).
        self.open_tags.try_room(1)?;
        self.free_tags
            .try_room(self.open_tags.len() + 1)?;
        let mut size = match self.free_tags.pop() {
            Some(s) => s,
            None => {
                if !self.t.alloc(TAG_SIZE, direct) {
                    return Err(NoMemory);
                }
                if !self.t.alloc(INIT_TAG_BUF_SIZE, direct) {
                    self.t.free(TAG_SIZE);
                    return Err(NoMemory);
                }
                INIT_TAG_BUF_SIZE
            }
        };
        while size < name_len.saturating_add(1) {
            let new = size.saturating_mul(2);
            if !self.t.realloc(size, new, direct) {
                // The tag is on `m_tagStack` already (xmlparse.c 3764-3766)
                // when the buffer's growth is refused (3790-3792), so
                // `XML_ParserFree` releases it first (1874-1887).
                self.open_tags.push(OpenTag {
                    size,
                    name_len,
                    raw_len,
                    raw_stored: false,
                });
                return Err(NoMemory);
            }
            size = new;
        }
        self.open_tags.push(OpenTag {
            size,
            name_len,
            raw_len,
            raw_stored: false,
        });
        Ok(())
    }

    /// `storeRawNames` (`xmlparse.c` 3395-3440), which `contentProcessor`
    /// and `externalEntityContentProcessor` call after every successful
    /// `doContent`: from the innermost open tag outwards, up to the first
    /// whose raw name is already in its buffer, the buffer is enlarged to
    /// hold the name, its NUL and the raw name.
    pub fn store_raw_names(&mut self, direct: u64) -> Result<(), NoMemory> {
        for tag in self.open_tags.iter_mut().rev() {
            if tag.raw_stored {
                break;
            }
            let need = tag
                .name_len
                .checked_add(1)
                .and_then(|n| n.checked_add(tag.raw_len))
                .ok_or(NoMemory)?;
            if need > tag.size {
                if !self.t.realloc(tag.size, need, direct) {
                    return Err(NoMemory);
                }
                tag.size = need;
            }
            tag.raw_stored = true;
        }
        Ok(())
    }

    /// The end tag of the innermost element: its `TAG` goes to the free
    /// list.
    pub fn close_tag(&mut self) {
        if let Some(t) = self.open_tags.pop() {
            self.free_tags.push(t.size);
        }
    }

    /// `addBinding`'s allocation for a URI of `len` characters (separator
    /// included): a binding from the free list (`reused`, whose buffer is
    /// enlarged when too small) or a new `BINDING` with a new buffer.
    pub fn binding(&mut self, id: usize, reused: bool, len: usize, direct: u64) -> Result<(), NoMemory> {
        if self.binding_alloc.len() <= id {
            self.binding_alloc.try_resize(id + 1, 0)?;
        }
        let need = len.saturating_add(EXPAND_SPARE);
        if reused {
            let alloc = self.binding_alloc.get(id).copied().unwrap_or(0);
            if len > alloc {
                if !self.t.realloc(alloc, need, direct) {
                    return Err(NoMemory);
                }
                self.set_binding_alloc(id, need);
            }
            return Ok(());
        }
        if !self.t.alloc(BINDING_SIZE, direct) {
            return Err(NoMemory);
        }
        if !self.t.alloc(need, direct) {
            self.t.free(BINDING_SIZE);
            return Err(NoMemory);
        }
        self.set_binding_alloc(id, need);
        Ok(())
    }

    fn set_binding_alloc(&mut self, id: usize, size: usize) {
        if self.binding_alloc.len() <= id {
            self.binding_alloc.resize(id + 1, 0);
        }
        if let Some(a) = self.binding_alloc.get_mut(id) {
            *a = size;
        }
    }

    /// The expanded element name stored in the buffer of binding `id`
    /// (`storeAtts`, `xmlparse.c` 4517-4537): a new buffer when the total
    /// length does not fit.
    pub fn binding_expand(&mut self, id: usize, total_len: usize, direct: u64) -> Result<(), NoMemory> {
        let alloc = self.binding_alloc.get(id).copied().unwrap_or(0);
        if total_len > alloc {
            let need = total_len.saturating_add(EXPAND_SPARE);
            if !self.t.alloc(need, direct) {
                return Err(NoMemory);
            }
            self.t.free(alloc);
            self.set_binding_alloc(id, need);
        }
        Ok(())
    }

    /// `m_nsAtts` for `n_prefixes` prefixed attributes
    /// (`xmlparse.c` 4328-4365).
    pub fn ns_atts(&mut self, n_prefixes: usize, direct: u64) -> Result<(), NoMemory> {
        if self.ns_atts_power == 0 || (n_prefixes >> (self.ns_atts_power - 1)) != 0 {
            let old = if self.ns_atts_power == 0 {
                None
            } else {
                Some((1usize << self.ns_atts_power) * NS_ATT_SIZE)
            };
            let mut power = self.ns_atts_power;
            loop {
                let more = (n_prefixes >> power) != 0;
                power += 1;
                if !more {
                    break;
                }
            }
            power = power.max(3);
            if power >= 32 {
                return Err(NoMemory);
            }
            let new = (1usize << power) * NS_ATT_SIZE;
            let ok = match old {
                Some(o) => self.t.realloc(o, new, direct),
                None => self.t.alloc(new, direct),
            };
            if !ok {
                return Err(NoMemory);
            }
            self.ns_atts_power = power;
        }
        Ok(())
    }

    /// One more content-model scaffold element (`nextScaffoldPart`,
    /// `xmlparse.c` 8683-8730) when `count` elements are in use: the
    /// first call allocates `dtd->scaffIndex` with `m_groupSize` elements.
    pub fn scaffold_part(&mut self, count: usize, direct: u64) -> Result<(), NoMemory> {
        let ints = SCAFF_INDEX_ELEMENT_SIZE;
        if self.scaff_index_size == 0 {
            if !self.t.alloc(self.group_size.saturating_mul(ints), direct) {
                return Err(NoMemory);
            }
            self.scaff_index_size = self.group_size;
        }
        if count >= self.scaff_size {
            let ok = if self.scaff_size == 0 {
                self.t
                    .alloc(INIT_SCAFFOLD_ELEMENTS * CONTENT_SCAFFOLD_SIZE, direct)
            } else {
                let old = self.scaff_size.saturating_mul(CONTENT_SCAFFOLD_SIZE);
                self.t.realloc(old, old.saturating_mul(2), direct)
            };
            if !ok {
                return Err(NoMemory);
            }
            self.scaff_size = if self.scaff_size == 0 {
                INIT_SCAFFOLD_ELEMENTS
            } else {
                self.scaff_size.saturating_mul(2)
            };
        }
        Ok(())
    }

    /// `dtd->scaffIndex` for scaffold nesting level `level`
    /// (`xmlparse.c` 6271-6284).
    pub fn scaffold_level(&mut self, level: usize, direct: u64) -> Result<(), NoMemory> {
        let ints = SCAFF_INDEX_ELEMENT_SIZE;
        while self.scaff_index_size > 0 && level >= self.scaff_index_size {
            let old = self.scaff_index_size.saturating_mul(ints);
            if !self.t.realloc(old, old.saturating_mul(2), direct) {
                return Err(NoMemory);
            }
            self.scaff_index_size = self.scaff_index_size.saturating_mul(2);
        }
        Ok(())
    }

    /// `m_groupConnector` for group nesting level `level`
    /// (`xmlparse.c` 6243-6264).
    pub fn group(&mut self, level: usize, direct: u64) -> Result<(), NoMemory> {
        while level >= self.group_size {
            let ok = if self.group_size == 0 {
                self.t.alloc(32, direct)
            } else {
                self.t
                    .realloc(self.group_size, self.group_size.saturating_mul(2), direct)
            };
            if !ok {
                return Err(NoMemory);
            }
            self.group_size = if self.group_size == 0 {
                32
            } else {
                self.group_size.saturating_mul(2)
            };
        }
        Ok(())
    }
}

/// The C string pools the port simulates.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pool {
    /// `m_tempPool`: attribute values of a start tag, processing
    /// instructions, comments, declaration strings; cleared after each.
    Temp,
    /// `m_temp2Pool`: the XML declaration's strings, names looked up while
    /// an attribute value is normalised.
    Temp2,
    /// `dtd->pool`: names and default values (never cleared during a
    /// parse).
    Dtd,
    /// `dtd->entityValuePool`: replacement texts of internal entities.
    EntityValue,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pool::StringPool;

    /// A heap that records requests, to compare the shadow with the real
    /// pool.
    #[derive(Default)]
    struct Rec(alloc::vec::Vec<(char, usize, usize)>);
    impl Heap for Rec {
        fn alloc(&mut self, size: usize) -> bool {
            self.0.push(('m', 0, size));
            true
        }
        fn realloc(&mut self, old: usize, size: usize) -> bool {
            self.0.push(('r', old, size));
            true
        }
        fn free(&mut self, size: usize) {
            self.0.push(('f', size, 0));
        }
    }

    #[test]
    fn shadow_allocates_exactly_like_the_string_pool() -> Result<(), NoMemory> {
        // Every pool operation the shadow replays, on random texts with
        // one- to four-byte characters (UTF-8 and Latin-1 input) and in a
        // deterministic mix with finish, discard, chop and clear: the
        // shadow's allocation requests must be the real pool's (D-021's
        // port of C's pool), request by request (D-034 stage 2).
        use crate::tok::Normal;
        let mut seed: u32 = 12345;
        let mut next = || {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
            seed >> 8
        };
        let mut pool = StringPool::new();
        let mut shadow = PoolShadow::default();
        let mut hp = Rec::default();
        let mut hs = Rec::default();
        // Miri interprets every character of these texts: the full run
        // (6,000 steps, texts up to 12,000 characters) did not finish in
        // CI's Miri job within 80 minutes (aarch64: 64 steps took 212 s,
        // 33 steps 112 s, about 3.4 s a step; 6,000 steps would take
        // hours). Under Miri: the first 33 steps
        // of the same sequence, which already make the first block, its
        // doublings from 1,036 to 16,396 bytes and a second first block
        // that grows (natively the full run adds seven more requests, at
        // steps 38 to 3,003).
        let steps = if cfg!(miri) { 33 } else { 6000 };
        for step in 0..steps {
            let op = next() % 14;
            let chars = match next() % 4 {
                0 => (next() % 8) as usize,
                1 => (next() % 600) as usize,
                2 => (next() % 3000) as usize,
                _ => (next() % 12_000) as usize,
            };
            // A UTF-8 text and a Latin-1 input with its UTF-8 conversion.
            let mut text = alloc::vec::Vec::new();
            let mut latin1 = alloc::vec::Vec::new();
            let mut latin1_utf8 = alloc::vec::Vec::new();
            for _ in 0..chars {
                let c = match next() % 8 {
                    0 => 0xE9,
                    1 => 0x20AC,
                    2 => 0x1_F600,
                    _ => 0x61 + next() % 26,
                };
                let mut b = [0u8; 4];
                text.extend_from_slice(char::from_u32(c).unwrap_or('x').encode_utf8(&mut b).as_bytes());
                let l = if c < 0x100 { c as u8 } else { 0xFC };
                latin1.push(l);
                latin1_utf8.extend_from_slice(char::from(l).encode_utf8(&mut b).as_bytes());
            }
            match op {
                0..=3 => {
                    pool.store_string(&mut hp, &Normal::Utf8, &text)?;
                    pool.finish();
                    shadow.store_text(&mut hs, &text)?;
                }
                4 => {
                    pool.store_string(&mut hp, &Normal::Latin1, &latin1)?;
                    pool.discard();
                    shadow.store_text_discard(&mut hs, &latin1_utf8)?;
                }
                5 => {
                    pool.append(&mut hp, &Normal::Utf8, &text)?;
                    shadow.append_text(&mut hs, &text)?;
                }
                6 => {
                    let ascii = alloc::vec![b'y'; chars];
                    pool.copy_string(&mut hp, &ascii)?;
                    shadow.copy(&mut hs, chars)?;
                }
                7 => {
                    let ascii = alloc::vec![b'y'; chars];
                    pool.copy_string_no_finish(&mut hp, &ascii)?;
                    pool.discard();
                    shadow.copy_discard(&mut hs, chars)?;
                }
                8 => {
                    let ascii = alloc::vec![b'y'; chars];
                    pool.copy_string_n(&mut hp, &ascii)?;
                    shadow.copy_n(&mut hs, chars)?;
                }
                9 => {
                    let ascii = alloc::vec![b'z'; chars % 5];
                    pool.append_chars(&mut hp, &ascii)?;
                    shadow.append_chars(&mut hs, chars % 5)?;
                }
                10 => {
                    pool.chop();
                    shadow.chop();
                }
                11 => {
                    pool.append_char(&mut hp, 0)?;
                    pool.finish();
                    shadow.append_chars(&mut hs, 1)?;
                    shadow.finish();
                }
                _ => {
                    pool.clear();
                    shadow.clear();
                }
            }
            assert_eq!(hs.0, hp.0, "step {step} op {op}");
        }
        // The shortened run must still cross blocks: the first block's
        // four doublings and the growth of a second one.
        assert!(hp.0.iter().filter(|r| r.0 == 'r').count() >= 5);
        Ok(())
    }

    #[test]
    fn tolerance_matches_c_formula() {
        let mut t = AllocTracker::default();
        t.set_activation_threshold(1000);
        t.set_maximum_amplification(2.0);
        assert!(t.alloc(900, 10)); // 908 < 1000
        assert!(!t.alloc(100, 10)); // 1016 >= 1000 and 101.6 > 2
        assert!(t.alloc(100, 600)); // 1016 / 600 <= 2
        assert!(!t.set_maximum_amplification(f32::NAN));
        assert!(!t.set_maximum_amplification(0.5));
        assert_eq!(t.maximum_amplification_factor, 2.0);
        // Nothing read directly: the amplification is infinite.
        let mut z = AllocTracker::default();
        z.set_activation_threshold(0);
        assert!(!z.alloc(1, 0));
        // Overflow is refused.
        let mut o = AllocTracker {
            bytes_allocated: u64::MAX - 4,
            ..AllocTracker::default()
        };
        assert!(!o.alloc(1, 1));
    }
}
