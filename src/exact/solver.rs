//! Exact backward induction over all subsets of a live set `L0`.
//!
//! # State decomposition
//!
//! A position is `(H, L)`: field `H` and live set `L = field + deck`; the deck
//! is `L \ H`. Every action shrinks `L` (a discard by 1, a play by 3), and
//! drawing never changes it, so live sets are processed by increasing size `m`
//! (layers). Within a live set `L`:
//!
//! - `V(H)`     decision value, `|H| = 5` (computed on the fly, not stored).
//! - `C4(f)`    value after a discard, `|f| = 4` = mean over the next card z of `V(f + z)`.
//! - `C2(h)`    value after a play, `|h| = 2` = mean over the next 3 cards. Drawing 3
//!   at once has the same distribution as drawing them one by one, so
//!   `C2(h)` = mean over unordered pairs {x, y} of `C4(h + x + y)`.
//!
//! and `V(H) = max( max_x C4[L - x](H - x),  max_c score(c) + C2[L - c](H - c) )`.
//!
//! When at most 5 cards remain, the position is an endgame: everything is on
//! the field and only one more combo can be played, so its value is closed form.
//!
//! # Indexing
//!
//! Table entries for layer `m` are laid out per live set `L` (in colex order of
//! `L`), then by `sub` (the 4- or 2-subset as positions inside `L`, in colex
//! order), then by score level. No hashing.
//!
//! # Reachable score levels (threshold goals)
//!
//! With `Levels`, a value is needed per score level, but a live set `L` inside
//! the root `L0` can only be reached with the root score plus the points of
//! disjoint combos made of the cards that left the game (`L0 \ L`). Only those
//! levels are stored (`Layout::Sparse`), which cuts memory about 8-14x. Values
//! are expanded into dense per-level buffers when read, so the move logic is
//! the same for both layouts.

use rayon::prelude::*;

use super::comb::{binom, colex_rank, colex_unrank, subsets};

/// Number of 3-subsets of 24 positions.
const MAX_TRIPLES: usize = 2024;

/// Combos of one live set, indexed by the colex rank of their 3 positions.
struct PlayTable {
    /// Score in tens; 0 = not a combo.
    score: [u8; MAX_TRIPLES],
    /// Cell offset of the `L - combo` block in the C2 table.
    child: [usize; MAX_TRIPLES],
    /// Stored levels of that block.
    child_mask: [u64; MAX_TRIPLES],
    /// `L - combo` as a local mask (for endgames).
    rest: [u32; MAX_TRIPLES],
}

impl PlayTable {
    fn new() -> Box<PlayTable> {
        Box::new(PlayTable {
            score: [0; MAX_TRIPLES],
            child: [0; MAX_TRIPLES],
            child_mask: [0; MAX_TRIPLES],
            rest: [0; MAX_TRIPLES],
        })
    }

    fn fill(&mut self, uni: &Universe, lmask: u32, layout: &LayoutView<'_>) {
        let m = lmask.count_ones();
        let triples = binom(m, 3) as usize;
        self.score[..triples].fill(0);
        self.child[..triples].fill(0);
        self.child_mask[..triples].fill(0);
        for &(cmask, score) in &uni.combos {
            if cmask & lmask != cmask {
                continue;
            }
            let mut positions = 0u32;
            let mut x = cmask;
            while x != 0 {
                let card = x.trailing_zeros();
                x &= x - 1;
                positions |= 1 << (lmask & ((1 << card) - 1)).count_ones();
            }
            let tri = colex_rank(positions) as usize;
            let rest = lmask & !cmask;
            self.score[tri] = (score / 10) as u8;
            self.rest[tri] = rest;
            if m - 3 >= FIRST_LAYER {
                (self.child[tri], self.child_mask[tri]) = layout.c2_block(m - 3, colex_rank(rest) as usize, rest);
            }
        }
    }
}
use super::index::{LayerIndex, Row};
use super::mode::{Buf, Cell, Mode};
use super::universe::Universe;
use crate::card::{Card, Mask, count};
use crate::game::Action;

/// Smallest live-set size that has tables (smaller ones are endgames).
pub const FIRST_LAYER: u32 = 6;

/// Where each live set's cells are in a layer's tables.
pub enum Layout {
    /// Every live set stores all `k` levels (average goal: `k` = 1).
    Dense,
    /// Only the score levels reachable from the root are stored.
    Sparse {
        /// Reachable levels (bit j = level j) by the local mask of the cards
        /// that left the game since the root.
        reach: Vec<u64>,
        /// Per layer m: cell offset of each live set's block (colex order),
        /// plus a final entry with the layer's total.
        off4: Vec<Vec<usize>>,
        off2: Vec<Vec<usize>>,
    },
}

fn full_mask(k: usize) -> u64 {
    if k >= 64 { u64::MAX } else { (1u64 << k) - 1 }
}

/// `mask` shifted up by `by` levels, with everything at or above the top
/// level `k - 1` merged into it (the cap).
fn shift_capped(mask: u64, by: u32, k: usize) -> u64 {
    let top = (k - 1) as u32;
    let kept = if by >= top { 0 } else { (mask << by) & ((1u64 << top) - 1) };
    let over = if by > top { mask } else { mask >> (top - by) };
    kept | if over != 0 { 1u64 << top } else { 0 }
}

/// Reachable score levels for every set of gone cards `G` (local mask), as a
/// table indexed by `G`: the levels of `sum of points of disjoint combos inside
/// G`, capped at `k - 1`. A superset of what play can actually produce.
pub fn reachable_levels(uni: &Universe, k: usize) -> Vec<u64> {
    let n = uni.n as usize;
    let mut by_low: Vec<Vec<(u32, u32)>> = vec![Vec::new(); n];
    for &(cmask, score) in &uni.combos {
        by_low[cmask.trailing_zeros() as usize].push((cmask, score / 10));
    }
    let mut reach = vec![0u64; 1 << n];
    reach[0] = 1;
    for g in 1..(1u32 << n) {
        let low = g.isolate_lowest_one();
        let mut r = reach[(g & !low) as usize];
        for &(cmask, tens) in &by_low[low.trailing_zeros() as usize] {
            if cmask & g == cmask {
                r |= shift_capped(reach[(g & !cmask) as usize], tens, k);
            }
        }
        reach[g as usize] = r;
    }
    reach
}

/// Read access to a layout for one solve.
struct LayoutView<'a> {
    layout: &'a Layout,
    n: u32,
    k: usize,
}

impl LayoutView<'_> {
    fn mask(&self, lmask: u32) -> u64 {
        match self.layout {
            Layout::Dense => full_mask(self.k),
            Layout::Sparse { reach, .. } => reach[(((1u64 << self.n) - 1) as u32 & !lmask) as usize],
        }
    }

    /// (cell offset, stored levels) of live set `lmask` (colex rank `rank`) in C4[m].
    fn c4_block(&self, m: u32, rank: usize, lmask: u32) -> (usize, u64) {
        match self.layout {
            Layout::Dense => (rank * binom(m, 4) as usize * self.k, full_mask(self.k)),
            Layout::Sparse { off4, .. } => (off4[m as usize][rank], self.mask(lmask)),
        }
    }

    fn c2_block(&self, m: u32, rank: usize, lmask: u32) -> (usize, u64) {
        match self.layout {
            Layout::Dense => (rank * binom(m, 2) as usize * self.k, full_mask(self.k)),
            Layout::Sparse { off2, .. } => (off2[m as usize][rank], self.mask(lmask)),
        }
    }
}

pub struct Tables<T: Cell> {
    pub universe: Universe,
    pub k: usize,
    pub layout: Layout,
    /// `c4[m]` / `c2[m]`: tables for live sets of size m, if kept.
    pub c4: Vec<Option<Vec<T>>>,
    pub c2: Vec<Option<Vec<T>>>,
    /// Mean of `V` over all 5-card fields of the full live set (the value of
    /// the game before the first draw), if requested.
    pub root_mean: Option<Vec<f32>>,
}

#[derive(Clone, Copy, Debug)]
pub struct SolveOptions {
    pub parallel: bool,
    /// Keep `c4[m]` for `m >= keep_c4_from` and `c2[m]` for `m >= keep_c2_from`;
    /// other layers are freed as soon as they are no longer needed.
    pub keep_c4_from: u32,
    pub keep_c2_from: u32,
    pub root_mean: bool,
    pub progress: bool,
    /// Store all score levels even for threshold goals (for tests/benchmarks).
    pub dense_levels: bool,
}

impl SolveOptions {
    /// Keep everything, so any position inside `L0` can be queried.
    pub fn on_demand() -> SolveOptions {
        SolveOptions {
            parallel: false,
            keep_c4_from: 0,
            keep_c2_from: 0,
            root_mean: false,
            progress: false,
            dense_levels: false,
        }
    }
}

/// Copies the stored levels `mask` of a block entry into a dense per-level buffer.
#[inline(always)]
fn expand<T: Cell>(dst: &mut [f32], src: &[T], mask: u64, k: usize) {
    if mask == full_mask(k) {
        for (d, s) in dst.iter_mut().zip(&src[..k]) {
            *d = s.get();
        }
    } else {
        let mut m = mask;
        let mut i = 0;
        while m != 0 {
            dst[m.trailing_zeros() as usize] = src[i].get();
            i += 1;
            m &= m - 1;
        }
    }
}

/// Number of table entries (cells) a full on-demand solve of `n` live cards
/// keeps with the dense layout.
pub fn table_entries(n: u32, k: usize) -> u64 {
    (FIRST_LAYER..n).map(|m| binom(n, m) * (binom(m, 4) + binom(m, 2))).sum::<u64>() * k as u64
}

/// Exact number of cells of a sparse-levels solve of `uni` with `k` levels.
pub fn sparse_table_entries(uni: &Universe, k: usize) -> u64 {
    let n = uni.n;
    let reach = reachable_levels(uni, k);
    let full = ((1u64 << n) - 1) as u32;
    let mut total = 0u64;
    for l in 0..=full {
        let m = l.count_ones();
        if (FIRST_LAYER..n).contains(&m) {
            total += (binom(m, 4) + binom(m, 2)) * reach[(full & !l) as usize].count_ones() as u64;
        }
    }
    total
}

impl<T: Cell> Tables<T> {
    /// Whether this solution has values for live set `live` at score level `level`.
    pub fn has_level(&self, live: Mask, level: usize) -> bool {
        match &self.layout {
            Layout::Dense => level < self.k,
            Layout::Sparse { reach, .. } => {
                let full = ((1u64 << self.universe.n) - 1) as u32;
                let gone = full & !self.universe.to_local(live);
                level < 64 && reach[gone as usize] >> level & 1 == 1
            }
        }
    }
}

/// Which action is being valued, in positions within the live set.
#[derive(Clone, Copy)]
enum Choice {
    Discard(u32),
    /// Colex rank of the 3 played positions.
    Play(u32),
}

/// Read-only view of everything needed to value actions in one live set.
struct Block<'a, T: Cell, M: Mode> {
    uni: &'a Universe,
    mode: &'a M,
    m: u32,
    lmask: u32,
    /// Local card at each position of the live set.
    lc: [u32; 24],
    /// Cell offset of the `L - card at position p` block in the C4 table,
    /// valid when the discard child is tabled.
    child1: [usize; 24],
    /// Stored levels of that block.
    child1_mask: [u64; 24],
    prev4: Option<&'a [T]>,
    prev2: Option<&'a [T]>,
    plays: &'a PlayTable,
}

impl<'a, T: Cell, M: Mode> Block<'a, T, M> {
    fn new(
        uni: &'a Universe,
        mode: &'a M,
        layout: &LayoutView<'_>,
        lmask: u32,
        prev4: Option<&'a [T]>,
        prev2: Option<&'a [T]>,
        plays: &'a mut PlayTable,
    ) -> Self {
        plays.fill(uni, lmask, layout);
        let m = lmask.count_ones();
        let mut lc = [0u32; 24];
        let mut x = lmask;
        for slot in lc.iter_mut().take(m as usize) {
            *slot = x.trailing_zeros();
            x &= x - 1;
        }
        let mut child1 = [0usize; 24];
        let mut child1_mask = [0u64; 24];
        if m > FIRST_LAYER {
            for p in 0..m as usize {
                let child = lmask & !(1 << lc[p]);
                (child1[p], child1_mask[p]) = layout.c4_block(m - 1, colex_rank(child) as usize, child);
            }
        }
        Block { uni, mode, m, lmask, lc, child1, child1_mask, prev4, prev2, plays }
    }

    /// Calls `visit(choice, value)` for every action from the field described
    /// by `row`. Returns false if a needed table is missing.
    #[inline(always)]
    fn for_each_action(&self, row: &Row, mut visit: impl FnMut(Choice, &[f32])) -> bool {
        let (k, m) = (self.mode.k(), self.m);
        let mut child = M::Buf32::filled(0.0);
        let child = &mut child.as_mut()[..k];

        for &d in &row.disc {
            let p = d & 31;
            if m - 1 < FIRST_LAYER {
                let rest = self.lmask & !(1 << self.lc[p as usize]);
                self.mode.endgame(self.uni.best_triple_of_mask(rest), child);
            } else {
                let Some(prev) = self.prev4 else { return false };
                let mask = self.child1_mask[p as usize];
                let idx = self.child1[p as usize] + (d >> 5) as usize * mask.count_ones() as usize;
                expand(child, &prev[idx..], mask, k);
            }
            visit(Choice::Discard(p), child);
        }

        for &e in &row.plays {
            let tri = (e & 0x7ff) as usize;
            let tens = self.plays.score[tri];
            if tens == 0 {
                continue;
            }
            let score = 10 * tens as u32;
            let mut after = M::Buf32::filled(0.0);
            let after = &mut after.as_mut()[..k];
            if m - 3 < FIRST_LAYER {
                self.mode.endgame(self.uni.best_triple_of_mask(self.plays.rest[tri]), after);
            } else {
                let Some(prev) = self.prev2 else { return false };
                let mask = self.plays.child_mask[tri];
                let idx = self.plays.child[tri] + (e >> 11) as usize * mask.count_ones() as usize;
                expand(after, &prev[idx..], mask, k);
            }
            child.fill(f32::NEG_INFINITY);
            self.mode.play(after, score, child);
            visit(Choice::Play(tri as u32), child);
        }
        true
    }

    #[inline(always)]
    fn value(&self, row: &Row, out: &mut [f32]) {
        if M::SCALAR
            && self.m >= FIRST_LAYER + 3
            && let (Some(prev4), Some(prev2)) = (self.prev4, self.prev2)
        {
            // Branch-free: a non-combo triple has score 0 and a valid dummy
            // offset (0), so it is evaluated and masked to -inf.
            let mut best = f32::NEG_INFINITY;
            for &d in &row.disc {
                best = best.max(prev4[self.child1[(d & 31) as usize] + (d >> 5) as usize].get());
            }
            for &e in &row.plays {
                let tri = (e & 0x7ff) as usize;
                let tens = self.plays.score[tri];
                let v = prev2[self.plays.child[tri] + (e >> 11) as usize].get() + (10 * tens as u32) as f32;
                best = best.max(if tens != 0 { v } else { f32::NEG_INFINITY });
            }
            out[0] = best;
            return;
        }
        if !M::SCALAR
            && self.m >= FIRST_LAYER + 3
            && let (Some(prev4), Some(prev2)) = (self.prev4, self.prev2)
        {
            // Fused: max straight from the previous layer's cells. Compiled
            // only for vector modes; adding it to the scalar instantiation
            // changed its codegen and cost 18%.
            let k = self.mode.k();
            let full = full_mask(k);
            out.fill(f32::NEG_INFINITY);
            for &d in &row.disc {
                let p = (d & 31) as usize;
                let mask = self.child1_mask[p];
                let kc = mask.count_ones() as usize;
                let src = &prev4[self.child1[p] + (d >> 5) as usize * kc..][..kc];
                if mask == full {
                    for (o, s) in out.iter_mut().zip(src) {
                        *o = o.max(s.get());
                    }
                } else {
                    let mut bits = mask;
                    for s in src {
                        let j = bits.trailing_zeros() as usize;
                        out[j] = out[j].max(s.get());
                        bits &= bits - 1;
                    }
                }
            }
            let mut dense = M::Buf32::filled(f32::NEG_INFINITY);
            let dense = &mut dense.as_mut()[..k];
            for &e in &row.plays {
                let tri = (e & 0x7ff) as usize;
                let tens = self.plays.score[tri];
                if tens == 0 {
                    continue;
                }
                let mask = self.plays.child_mask[tri];
                let kc = mask.count_ones() as usize;
                let src = &prev2[self.plays.child[tri] + (e >> 11) as usize * kc..][..kc];
                if mask == full {
                    self.mode.play_cells(src, 10 * tens as u32, out);
                } else {
                    expand(dense, src, mask, k);
                    self.mode.play(dense, 10 * tens as u32, out);
                }
            }
            return;
        }
        out.fill(f32::NEG_INFINITY);
        let ok = self.for_each_action(row, |_, v| {
            for (o, x) in out.iter_mut().zip(v) {
                *o = o.max(*x);
            }
        });
        debug_assert!(ok, "missing table while solving");
    }
}

/// Optional per-phase timing (`--features phase-timing`), in nanoseconds:
/// [decision values V, C4 averages, C2 averages].
pub mod timing {
    use std::sync::atomic::{AtomicU64, Ordering};

    pub static PHASE_NS: [AtomicU64; 3] = [AtomicU64::new(0), AtomicU64::new(0), AtomicU64::new(0)];

    pub fn take() -> [u64; 3] {
        [0, 1, 2].map(|i| PHASE_NS[i].swap(0, Ordering::Relaxed))
    }

    #[inline(always)]
    pub fn start() -> Option<std::time::Instant> {
        cfg!(feature = "phase-timing").then(std::time::Instant::now)
    }

    #[inline(always)]
    pub fn stop(phase: usize, t: Option<std::time::Instant>) {
        if let Some(t) = t {
            PHASE_NS[phase].fetch_add(t.elapsed().as_nanos() as u64, Ordering::Relaxed);
        }
    }
}

#[derive(Default)]
struct Scratch {
    v: Vec<f32>,
    c4: Vec<f32>,
    plays: Option<Box<PlayTable>>,
}

/// Fills the C4 and C2 blocks of one live set; returns the sum of V if `want_v_sum`.
#[allow(clippy::too_many_arguments)]
fn process_block<T: Cell, M: Mode>(
    block: &Block<'_, T, M>,
    index: &LayerIndex,
    own_mask: u64,
    out4: &mut [T],
    out2: &mut [T],
    scratch: &mut Scratch,
    want_v_sum: bool,
) -> Option<Vec<f64>> {
    let (k, m) = (block.mode.k(), block.m);
    let dense = own_mask == full_mask(k);
    let kc = own_mask.count_ones() as usize;
    // Writes the dense per-level row `vals` as stored entry `r`.
    let store = |out: &mut [T], r: usize, vals: &[f32]| {
        if dense {
            for (o, v) in out[r * k..(r + 1) * k].iter_mut().zip(vals) {
                *o = T::put(*v);
            }
        } else {
            let mut bits = own_mask;
            for o in &mut out[r * kc..(r + 1) * kc] {
                *o = T::put(vals[bits.trailing_zeros() as usize]);
                bits &= bits - 1;
            }
        }
    };
    debug_assert_eq!(index.m, m);

    let t = timing::start();
    scratch.v.resize(binom(m, 5) as usize * k, 0.0);
    for (r, row) in index.rows.iter().enumerate() {
        block.value(row, &mut scratch.v[r * k..(r + 1) * k]);
    }

    let v_sum = want_v_sum.then(|| {
        let mut sum = vec![0f64; k];
        for row in scratch.v.chunks_exact(k) {
            for (s, x) in sum.iter_mut().zip(row) {
                *s += *x as f64;
            }
        }
        sum
    });

    timing::stop(0, t);
    if out4.is_empty() {
        return v_sum;
    }

    let t = timing::start();
    scratch.c4.resize(binom(m, 4) as usize * k, 0.0);
    let inv4 = 1.0 / (m - 4) as f32;
    for (r, ups) in index.up4.chunks_exact((m - 4) as usize).enumerate() {
        let mut acc = M::Buf32::filled(0.0);
        let acc = acc.as_mut();
        for &up in ups {
            let vi = up as usize * k;
            for (a, x) in acc.iter_mut().zip(&scratch.v[vi..vi + k]) {
                *a += *x;
            }
        }
        for (j, a) in acc.iter().enumerate().take(k) {
            scratch.c4[r * k + j] = a * inv4;
        }
        store(out4, r, &scratch.c4[r * k..(r + 1) * k]);
    }

    timing::stop(1, t);
    let t = timing::start();
    let inv2 = 1.0 / binom(m - 2, 2) as f32;
    for (r, ups) in index.up2.chunks_exact(binom(m - 2, 2) as usize).enumerate() {
        let mut acc = M::Buf32::filled(0.0);
        let acc = acc.as_mut();
        for &up in ups {
            let ci = up as usize * k;
            for (a, x) in acc.iter_mut().zip(&scratch.c4[ci..ci + k]) {
                *a += *x;
            }
        }
        for a in acc.iter_mut().take(k) {
            *a *= inv2;
        }
        store(out2, r, &acc[..k]);
    }
    timing::stop(2, t);
    v_sum
}

pub fn solve<T: Cell, M: Mode>(universe: Universe, mode: &M, opts: SolveOptions) -> Tables<T> {
    let n = universe.n;
    let k = mode.k();
    let mut c4: Vec<Option<Vec<T>>> = (0..=n).map(|_| None).collect();
    let mut c2: Vec<Option<Vec<T>>> = (0..=n).map(|_| None).collect();
    let mut root_mean = None;

    let layout = if M::SCALAR || opts.dense_levels {
        Layout::Dense
    } else {
        let reach = reachable_levels(&universe, k);
        let full = ((1u64 << n) - 1) as u32;
        let mut off4 = vec![Vec::new(); n as usize + 1];
        let mut off2 = vec![Vec::new(); n as usize + 1];
        for m in FIRST_LAYER..n {
            let (mut a, mut b) = (0usize, 0usize);
            let (o4, o2) = (&mut off4[m as usize], &mut off2[m as usize]);
            for l in subsets(n, m) {
                o4.push(a);
                o2.push(b);
                let levels = reach[(full & !l) as usize].count_ones() as usize;
                a += binom(m, 4) as usize * levels;
                b += binom(m, 2) as usize * levels;
            }
            o4.push(a);
            o2.push(b);
        }
        Layout::Sparse { reach, off4, off2 }
    };
    let view = LayoutView { layout: &layout, n, k };

    for m in FIRST_LAYER..=n {
        let is_root = m == n;
        if is_root && !opts.root_mean {
            break;
        }
        let start = std::time::Instant::now();
        let blocks = binom(n, m) as usize;
        let (bs4, bs2) = if is_root { (0, 0) } else { (binom(m, 4) as usize * k, binom(m, 2) as usize * k) };
        let (len4, len2) = match (&layout, is_root) {
            (Layout::Sparse { off4, off2, .. }, false) => (off4[m as usize][blocks], off2[m as usize][blocks]),
            _ => (blocks * bs4, blocks * bs2),
        };
        let mut t4 = vec![T::default(); len4];
        let mut t2 = vec![T::default(); len2];
        let prev4 = c4[(m - 1) as usize].as_deref();
        let prev2 = if m >= 3 { c2[(m - 3) as usize].as_deref() } else { None };
        let uni = &universe;
        let index = LayerIndex::new(m);
        let index = &index;
        let view = &view;

        let run = |i: usize, o4: &mut [T], o2: &mut [T], s: &mut Scratch| {
            let lmask = colex_unrank(i as u64, m);
            let mut plays = s.plays.take().unwrap_or_else(PlayTable::new);
            let block = Block::new(uni, mode, view, lmask, prev4, prev2, &mut plays);
            let out = process_block(&block, index, view.mask(lmask), o4, o2, s, is_root);
            s.plays = Some(plays);
            out
        };

        if is_root {
            let sum = run(0, &mut [], &mut [], &mut Scratch::default()).expect("root sum");
            let hands = binom(m, 5) as f64;
            root_mean = Some(sum.iter().map(|s| (s / hands) as f32).collect());
        } else if let Layout::Sparse { off4, off2, .. } = &layout {
            // Blocks have different sizes: split the tables at the offsets.
            let (o4s, o2s) = (&off4[m as usize], &off2[m as usize]);
            let mut parts = Vec::with_capacity(blocks);
            let (mut rest4, mut rest2) = (&mut t4[..], &mut t2[..]);
            for i in 0..blocks {
                let (a, r4) = rest4.split_at_mut(o4s[i + 1] - o4s[i]);
                let (b, r2) = rest2.split_at_mut(o2s[i + 1] - o2s[i]);
                parts.push((a, b));
                (rest4, rest2) = (r4, r2);
            }
            if opts.parallel {
                parts.into_par_iter().enumerate().for_each_init(Scratch::default, |s, (i, (o4, o2))| {
                    run(i, o4, o2, s);
                });
            } else {
                let mut s = Scratch::default();
                for (i, (o4, o2)) in parts.into_iter().enumerate() {
                    run(i, o4, o2, &mut s);
                }
            }
        } else if opts.parallel {
            t4.par_chunks_mut(bs4).zip(t2.par_chunks_mut(bs2)).enumerate().for_each_init(
                Scratch::default,
                |s, (i, (o4, o2))| {
                    run(i, o4, o2, s);
                },
            );
        } else {
            let mut s = Scratch::default();
            for (i, (o4, o2)) in t4.chunks_mut(bs4).zip(t2.chunks_mut(bs2)).enumerate() {
                run(i, o4, o2, &mut s);
            }
        }

        if !is_root {
            c4[m as usize] = Some(t4);
            c2[m as usize] = Some(t2);
        }
        if m > FIRST_LAYER && m - 1 < opts.keep_c4_from {
            c4[(m - 1) as usize] = None;
        }
        if m >= FIRST_LAYER + 3 && m - 3 < opts.keep_c2_from {
            c2[(m - 3) as usize] = None;
        }
        if opts.progress {
            eprintln!(
                "  layer {m:>2}: {blocks:>9} live sets, {:>14} cells, {:>7.1}s",
                len4 + len2,
                start.elapsed().as_secs_f64()
            );
        }
    }

    Tables { universe, k, layout, c4, c2, root_mean }
}

/// Value of every legal action from a position, as a vector over levels.
/// Returns `None` if the position is outside the tables.
pub fn action_values<T: Cell, M: Mode>(
    tables: &Tables<T>,
    mode: &M,
    hand: Mask,
    deck: Mask,
) -> Option<Vec<(Action, Vec<f32>)>> {
    let uni = &tables.universe;
    let live = hand | deck;
    if !uni.contains(live) || mode.k() != tables.k {
        return None;
    }
    let k = tables.k;
    let lhand = uni.to_local(hand);
    let lmask = uni.to_local(live);
    let m = count(live);

    if deck == 0 {
        return Some(endgame_action_values(uni, mode, lhand));
    }
    if count(hand) != 5 {
        return None;
    }

    let prev4 = if m > FIRST_LAYER { Some(tables.c4[(m - 1) as usize].as_deref()?) } else { None };
    let prev2 = if m >= FIRST_LAYER + 3 { Some(tables.c2[(m - 3) as usize].as_deref()?) } else { None };
    let mut plays = PlayTable::new();
    let view = LayoutView { layout: &tables.layout, n: uni.n, k };
    let block = Block::new(uni, mode, &view, lmask, prev4, prev2, &mut plays);

    // Field as positions inside the live set.
    let mut t = 0u32;
    for p in 0..m {
        if lhand & (1 << block.lc[p as usize]) != 0 {
            t |= 1 << p;
        }
    }
    let card_at = |p: u32| -> Card { uni.card(block.lc[p as usize]) };
    let mut out = Vec::new();
    let ok = block.for_each_action(&Row::new(t), |choice, v| {
        let action = match choice {
            Choice::Discard(p) => Action::Discard(card_at(p)),
            Choice::Play(tri) => {
                let mut pos = colex_unrank(tri as u64, 3);
                let mut mask = 0;
                while pos != 0 {
                    mask |= card_at(pos.trailing_zeros()).bit();
                    pos &= pos - 1;
                }
                Action::Play(mask)
            }
        };
        out.push((action, v[..k].to_vec()));
    });
    ok.then_some(out)
}

fn endgame_action_values<M: Mode>(uni: &Universe, mode: &M, lhand: u32) -> Vec<(Action, Vec<f32>)> {
    let k = mode.k();
    let mut out = Vec::new();
    let cards: Vec<u32> = (0..uni.n).filter(|i| lhand & (1 << i) != 0).collect();
    for (i, &a) in cards.iter().enumerate() {
        for (j, &b) in cards.iter().enumerate().skip(i + 1) {
            for &c in cards.iter().skip(j + 1) {
                let score = uni.triple_score(a, b, c);
                if score == 0 {
                    continue;
                }
                let rest = lhand & !((1 << a) | (1 << b) | (1 << c));
                let mut after = vec![0f32; k];
                mode.endgame(uni.best_triple_of_mask(rest), &mut after);
                let mut v = vec![f32::NEG_INFINITY; k];
                mode.play(&after, score, &mut v);
                out.push((Action::Play(uni.to_global((1 << a) | (1 << b) | (1 << c))), v));
            }
        }
    }
    if out.is_empty() {
        return out;
    }
    for &x in &cards {
        let mut v = vec![0f32; k];
        mode.endgame(uni.best_triple_of_mask(lhand & !(1 << x)), &mut v);
        out.push((Action::Discard(uni.card(x)), v));
    }
    out
}
