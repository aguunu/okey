//! Valid 3-card combinations and their scores (see `docs/RULES.md`).
//!
//! | Kind            | Lowest card n | Score        |
//! |-----------------|---------------|--------------|
//! | Same number     | n = 1..=8     | 10 * (n + 1) |
//! | Same-colour run | n = 1..=6     | 10 * (n + 4) |
//! | Mixed run       | n = 1..=6     | 10 * n       |
//!
//! That yields 8 + 18 + 144 = 170 distinct combos.

use std::sync::OnceLock;

use crate::card::{Card, Color, Mask, NUM_CARDS, NUM_NUMBERS, cards_in};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ComboKind {
    SameNumber,
    SameColorRun,
    MixedRun,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Combo {
    pub mask: Mask,
    pub kind: ComboKind,
    pub score: u32,
    /// Lowest number in the combo.
    pub low: u8,
}

struct Tables {
    /// Sorted by score, highest first.
    combos: Vec<Combo>,
    /// For each card index, indices into `combos` of the combos containing it.
    by_card: Vec<Vec<u16>>,
}

fn tables() -> &'static Tables {
    static TABLES: OnceLock<Tables> = OnceLock::new();
    TABLES.get_or_init(build_tables)
}

fn build_tables() -> Tables {
    let mut combos = Vec::new();

    for n in 1..=NUM_NUMBERS {
        let mask = Color::ALL.iter().map(|&c| Card::new(c, n).bit()).fold(0, |a, b| a | b);
        combos.push(Combo { mask, kind: ComboKind::SameNumber, score: 10 * (n as u32 + 1), low: n });
    }

    for low in 1..=NUM_NUMBERS - 2 {
        for &c1 in &Color::ALL {
            for &c2 in &Color::ALL {
                for &c3 in &Color::ALL {
                    let mask = Card::new(c1, low).bit() | Card::new(c2, low + 1).bit() | Card::new(c3, low + 2).bit();
                    let (kind, score) = if c1 == c2 && c2 == c3 {
                        (ComboKind::SameColorRun, 10 * (low as u32 + 4))
                    } else {
                        (ComboKind::MixedRun, 10 * low as u32)
                    };
                    combos.push(Combo { mask, kind, score, low });
                }
            }
        }
    }

    combos.sort_by(|a, b| b.score.cmp(&a.score).then(a.mask.cmp(&b.mask)));

    let mut by_card = vec![Vec::new(); NUM_CARDS as usize];
    for (i, combo) in combos.iter().enumerate() {
        for card in cards_in(combo.mask) {
            by_card[card.index() as usize].push(i as u16);
        }
    }

    Tables { combos, by_card }
}

/// All combos, highest score first.
pub fn all() -> &'static [Combo] {
    &tables().combos
}

/// Combos that contain `card`, highest score first.
pub fn containing(card: Card) -> impl Iterator<Item = &'static Combo> {
    let t = tables();
    t.by_card[card.index() as usize].iter().map(move |&i| &t.combos[i as usize])
}

/// Combos fully contained in `hand`, highest score first.
pub fn playable(hand: Mask) -> impl Iterator<Item = &'static Combo> {
    all().iter().filter(move |c| c.mask & hand == c.mask)
}

pub fn best_playable(hand: Mask) -> Option<&'static Combo> {
    playable(hand).next()
}

/// Looks up the combo formed by exactly these three cards, if any.
pub fn find(mask: Mask) -> Option<&'static Combo> {
    all().iter().find(|c| c.mask == mask)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mask_of(cards: &[&str]) -> Mask {
        cards.iter().map(|s| s.parse::<Card>().unwrap().bit()).fold(0, |a, b| a | b)
    }

    #[test]
    fn combo_counts() {
        let count = |k| all().iter().filter(|c| c.kind == k).count();
        assert_eq!(all().len(), 170);
        assert_eq!(count(ComboKind::SameNumber), 8);
        assert_eq!(count(ComboKind::SameColorRun), 18);
        assert_eq!(count(ComboKind::MixedRun), 144);
        for c in all() {
            assert_eq!(c.mask.count_ones(), 3);
        }
    }

    /// Mirrors the scoring table on the Metin2 wiki.
    #[test]
    fn wiki_scores() {
        let cases: &[(&[&str], u32)] = &[
            (&["R1", "Y1", "B1"], 20),
            (&["R5", "Y5", "B5"], 60),
            (&["R8", "Y8", "B8"], 90),
            (&["R1", "R2", "R3"], 50),
            (&["Y4", "Y5", "Y6"], 80),
            (&["B6", "B7", "B8"], 100),
            (&["R1", "Y2", "B3"], 10),
            (&["R3", "R4", "B5"], 30),
            (&["Y6", "B7", "Y8"], 60),
        ];
        for (cards, score) in cases {
            let combo = find(mask_of(cards)).unwrap_or_else(|| panic!("{cards:?} not a combo"));
            assert_eq!(combo.score, *score, "{cards:?}");
        }
    }

    #[test]
    fn invalid_triples() {
        for cards in [["R1", "R2", "R4"], ["R1", "Y1", "Y2"], ["R7", "R8", "R1"], ["R1", "R1", "R1"]] {
            assert!(find(mask_of(&cards)).is_none(), "{cards:?}");
        }
    }

    #[test]
    fn playable_is_sorted_and_contained() {
        let hand = mask_of(&["R6", "R7", "R8", "Y8", "B8"]);
        let found: Vec<_> = playable(hand).collect();
        assert_eq!(found[0].score, 100);
        assert!(found.iter().all(|c| c.mask & hand == c.mask));
        assert!(found.windows(2).all(|w| w[0].score >= w[1].score));
    }

    #[test]
    fn containing_matches_brute_force() {
        for card in Card::all() {
            let fast = containing(card).count();
            let slow = all().iter().filter(|c| c.mask & card.bit() != 0).count();
            assert_eq!(fast, slow);
        }
    }
}
