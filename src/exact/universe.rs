//! A solve is done over a fixed set of live cards `L0` (field + deck at the
//! root). Its cards are relabelled `0..n` ("local" indices, in global index
//! order) so every subset of `L0` is a dense `n`-bit mask.

use crate::card::{Card, Mask, cards_in};
use crate::combo;

pub struct Universe {
    pub mask: Mask,
    pub n: u32,
    cards: Vec<Card>,
    /// Local index of each global card, or `u8::MAX` if it is not in `L0`.
    local: [u8; 24],
    /// `triple[a][b][c] / 10` for local a < b < c: combo score in tens, 0 if none.
    triple: Vec<u8>,
    /// Every combo inside the universe: (local mask, score).
    pub combos: Vec<(u32, u32)>,
}

impl Universe {
    pub fn new(mask: Mask) -> Universe {
        let cards: Vec<Card> = cards_in(mask).collect();
        let n = cards.len() as u32;
        let mut local = [u8::MAX; 24];
        for (i, c) in cards.iter().enumerate() {
            local[c.index() as usize] = i as u8;
        }
        let nn = n as usize;
        let mut triple = vec![0u8; nn * nn * nn];
        let mut combos = Vec::new();
        for a in 0..nn {
            for b in a + 1..nn {
                for c in b + 1..nn {
                    let m = cards[a].bit() | cards[b].bit() | cards[c].bit();
                    if let Some(combo) = combo::find(m) {
                        triple[(a * nn + b) * nn + c] = (combo.score / 10) as u8;
                        combos.push(((1u32 << a) | (1 << b) | (1 << c), combo.score));
                    }
                }
            }
        }
        Universe { mask, n, cards, local, triple, combos }
    }

    pub fn contains(&self, mask: Mask) -> bool {
        mask & !self.mask == 0
    }

    pub fn to_local(&self, mask: Mask) -> u32 {
        debug_assert!(self.contains(mask));
        cards_in(mask).fold(0, |acc, c| acc | 1 << self.local[c.index() as usize])
    }

    pub fn card(&self, local: u32) -> Card {
        self.cards[local as usize]
    }

    pub fn to_global(&self, local: u32) -> Mask {
        let mut m = local;
        let mut out = 0;
        while m != 0 {
            out |= self.cards[m.trailing_zeros() as usize].bit();
            m &= m - 1;
        }
        out
    }

    /// Combo score (points) of three local cards with a < b < c; 0 if invalid.
    #[inline(always)]
    pub fn triple_score(&self, a: u32, b: u32, c: u32) -> u32 {
        let n = self.n as usize;
        10 * self.triple[(a as usize * n + b as usize) * n + c as usize] as u32
    }

    /// Best single combo among a small set of local cards (sorted ascending).
    pub fn best_triple(&self, cards: &[u32]) -> u32 {
        let mut best = 0;
        for i in 0..cards.len() {
            for j in i + 1..cards.len() {
                for k in j + 1..cards.len() {
                    best = best.max(self.triple_score(cards[i], cards[j], cards[k]));
                }
            }
        }
        best
    }

    pub fn best_triple_of_mask(&self, local: u32) -> u32 {
        let mut buf = [0u32; 24];
        let mut len = 0;
        let mut m = local;
        while m != 0 {
            buf[len] = m.trailing_zeros();
            len += 1;
            m &= m - 1;
        }
        self.best_triple(&buf[..len])
    }
}
