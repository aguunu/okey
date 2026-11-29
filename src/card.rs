//! Cards and card sets.
//!
//! The deck has one card for every (colour, number) pair: 3 colours x 8 numbers
//! = 24 cards. A card is identified by an index in `0..24` and a set of cards is
//! a 24-bit mask (`Mask`), which makes membership tests and combo checks a
//! single bitwise operation.

use std::fmt;
use std::str::FromStr;

pub type Mask = u32;

pub const NUM_COLORS: u8 = 3;
pub const NUM_NUMBERS: u8 = 8;
pub const NUM_CARDS: u8 = NUM_COLORS * NUM_NUMBERS;
pub const FULL_DECK: Mask = (1 << NUM_CARDS) - 1;
/// Number of cards visible on the field at once.
pub const FIELD_SIZE: u32 = 5;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Color {
    Red,
    Yellow,
    Blue,
}

impl Color {
    pub const ALL: [Color; 3] = [Color::Red, Color::Yellow, Color::Blue];

    pub fn index(self) -> u8 {
        self as u8
    }

    pub fn from_index(i: u8) -> Color {
        Color::ALL[i as usize]
    }

    pub fn letter(self) -> char {
        match self {
            Color::Red => 'R',
            Color::Yellow => 'Y',
            Color::Blue => 'B',
        }
    }
}

/// Index layout: `color * 8 + (number - 1)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Card(u8);

impl Card {
    pub fn new(color: Color, number: u8) -> Card {
        assert!((1..=NUM_NUMBERS).contains(&number), "number out of range: {number}");
        Card(color.index() * NUM_NUMBERS + (number - 1))
    }

    pub fn from_index(index: u8) -> Card {
        assert!(index < NUM_CARDS, "card index out of range: {index}");
        Card(index)
    }

    pub fn index(self) -> u8 {
        self.0
    }

    pub fn color(self) -> Color {
        Color::from_index(self.0 / NUM_NUMBERS)
    }

    pub fn number(self) -> u8 {
        self.0 % NUM_NUMBERS + 1
    }

    pub fn bit(self) -> Mask {
        1 << self.0
    }

    pub fn all() -> impl Iterator<Item = Card> {
        (0..NUM_CARDS).map(Card)
    }
}

impl fmt::Display for Card {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}{}", self.color().letter(), self.number())
    }
}

/// Parses `R3`, `y8`, `B1`, ...
impl FromStr for Card {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let s = s.trim();
        let mut chars = s.chars();
        let color = match chars.next().map(|c| c.to_ascii_uppercase()) {
            Some('R') => Color::Red,
            Some('Y') => Color::Yellow,
            Some('B') => Color::Blue,
            _ => return Err(format!("invalid card '{s}': expected colour R, Y or B")),
        };
        let number: u8 = chars.as_str().parse().map_err(|_| format!("invalid card '{s}': expected a number 1-8"))?;
        if !(1..=NUM_NUMBERS).contains(&number) {
            return Err(format!("invalid card '{s}': number must be 1-8"));
        }
        Ok(Card::new(color, number))
    }
}

pub fn cards_in(mask: Mask) -> impl Iterator<Item = Card> {
    let mut m = mask & FULL_DECK;
    std::iter::from_fn(move || {
        if m == 0 {
            return None;
        }
        let i = m.trailing_zeros() as u8;
        m &= m - 1;
        Some(Card(i))
    })
}

pub fn count(mask: Mask) -> u32 {
    mask.count_ones()
}

pub fn format_mask(mask: Mask) -> String {
    let mut cards: Vec<Card> = cards_in(mask).collect();
    cards.sort_by_key(|c| (c.number(), c.color()));
    cards.iter().map(Card::to_string).collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn index_roundtrip() {
        for card in Card::all() {
            assert_eq!(Card::new(card.color(), card.number()), card);
            assert_eq!(card.to_string().parse::<Card>().unwrap(), card);
        }
        assert_eq!(Card::all().count(), 24);
    }

    #[test]
    fn parse_rejects_garbage() {
        for bad in ["", "G3", "R0", "R9", "R", "3R", "Rx"] {
            assert!(bad.parse::<Card>().is_err(), "{bad} should not parse");
        }
        assert_eq!("y8".parse::<Card>().unwrap(), Card::new(Color::Yellow, 8));
    }

    #[test]
    fn mask_iteration() {
        let mask = Card::new(Color::Red, 1).bit() | Card::new(Color::Blue, 8).bit();
        let cards: Vec<_> = cards_in(mask).collect();
        assert_eq!(cards.len(), 2);
        assert_eq!(format_mask(mask), "R1 B8");
    }
}
