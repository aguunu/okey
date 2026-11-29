//! Per-layer index tables.
//!
//! Within a live set of `m` cards every subset is written as positions
//! `0..m`, and moving between related subsets (drop a card, add a card)
//! depends only on those positions, never on which cards they are. So the
//! colex ranks the solver needs can be computed once per layer and looked
//! up, instead of being recomputed with data-dependent bit loops for each of
//! the millions of live sets in that layer.

use super::comb::{binom, colex_rank, remove_position, subsets};

/// The 10 ways to pick 3 of 5 positions.
const TRIPLES_OF_5: [(usize, usize, usize); 10] =
    [(0, 1, 2), (0, 1, 3), (0, 1, 4), (0, 2, 3), (0, 2, 4), (0, 3, 4), (1, 2, 3), (1, 2, 4), (1, 3, 4), (2, 3, 4)];

/// Precomputed moves from one 5-position field `t`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Row {
    /// Discards: `sub4 << 5 | p`, where `p` is the discarded position and
    /// `sub4` the colex rank of the other 4 positions inside `L - p`.
    pub disc: [u32; 5],
    /// Plays: `sub2 << 11 | tri`, where `tri` is the colex rank of the 3
    /// played positions and `sub2` the colex rank of the 2 remaining
    /// positions inside `L - played`.
    pub plays: [u32; 10],
}

impl Row {
    pub fn new(t: u32) -> Row {
        let mut pos = [0u32; 5];
        let mut x = t;
        for p in pos.iter_mut() {
            *p = x.trailing_zeros();
            x &= x - 1;
        }
        let mut disc = [0u32; 5];
        for (d, &p) in disc.iter_mut().zip(&pos) {
            let sub4 = colex_rank(remove_position(t & !(1 << p), p)) as u32;
            *d = sub4 << 5 | p;
        }
        let mut plays = [0u32; 10];
        for (slot, &(a, b, c)) in plays.iter_mut().zip(&TRIPLES_OF_5) {
            let (pa, pb, pc) = (pos[a], pos[b], pos[c]);
            let h = t & !((1 << pa) | (1 << pb) | (1 << pc));
            let sub2 = colex_rank(remove_position(remove_position(remove_position(h, pc), pb), pa)) as u32;
            let tri = colex_rank((1 << pa) | (1 << pb) | (1 << pc)) as u32;
            *slot = sub2 << 11 | tri;
        }
        Row { disc, plays }
    }
}

pub struct LayerIndex {
    pub m: u32,
    /// `rows[r]` for the 5-subset of colex rank r.
    pub rows: Vec<Row>,
    /// For the 4-subset of rank r, the ranks of its `m - 4` one-card
    /// supersets: `up4[r * (m - 4) ..][..m - 4]`.
    pub up4: Vec<u32>,
    /// For the 2-subset of rank r, the ranks of its `C(m - 2, 2)` two-card
    /// supersets: `up2[r * C(m - 2, 2) ..]`.
    pub up2: Vec<u32>,
}

impl LayerIndex {
    pub fn new(m: u32) -> LayerIndex {
        let full = (1u32 << m) - 1;
        let rows = subsets(m, 5).map(Row::new).collect();

        let mut up4 = Vec::with_capacity((binom(m, 4) * (m as u64 - 4)) as usize);
        for u in subsets(m, 4) {
            let mut free = full & !u;
            while free != 0 {
                let p = free.trailing_zeros();
                free &= free - 1;
                up4.push(colex_rank(u | 1 << p) as u32);
            }
        }

        let mut up2 = Vec::with_capacity((binom(m, 2) * binom(m - 2, 2)) as usize);
        for h in subsets(m, 2) {
            let mut free_p = full & !h;
            while free_p != 0 {
                let p = free_p.trailing_zeros();
                free_p &= free_p - 1;
                let mut free_q = free_p;
                while free_q != 0 {
                    let q = free_q.trailing_zeros();
                    free_q &= free_q - 1;
                    up2.push(colex_rank(h | 1 << p | 1 << q) as u32);
                }
            }
        }
        LayerIndex { m, rows, up4, up2 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_sizes() {
        let idx = LayerIndex::new(9);
        assert_eq!(idx.rows.len() as u64, binom(9, 5));
        assert_eq!(idx.up4.len() as u64, binom(9, 4) * 5);
        assert_eq!(idx.up2.len() as u64, binom(9, 2) * binom(7, 2));
    }

    #[test]
    fn row_decodes() {
        let row = Row::new(0b10110101);
        let disc_positions: Vec<u32> = row.disc.iter().map(|d| d & 31).collect();
        assert_eq!(disc_positions, vec![0, 2, 4, 5, 7]);
        let first = row.plays[0];
        assert_eq!(first & 0x7ff, colex_rank(0b10101) as u32);
        // Remaining {5, 7} become positions {2, 4} after removing 0, 2, 4.
        assert_eq!(first >> 11, colex_rank(0b10100) as u32);
    }
}
