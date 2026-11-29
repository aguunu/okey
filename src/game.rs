//! Game rules and state transitions (see `docs/RULES.md` for the assumptions).
//!
//! Flow: the field is filled to 5 cards from a shuffled 24-card deck. Each turn
//! the player either plays a valid 3-card combo from the field or discards one
//! field card; afterwards the field is refilled from the deck. Played and
//! discarded cards leave the game for good. The game is over once the deck is
//! empty and no combo is left on the field.

use rand::Rng;
use rand::seq::SliceRandom;

use crate::card::{Card, FIELD_SIZE, FULL_DECK, Mask, cards_in, count, format_mask};
use crate::combo;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Action {
    /// Play the three cards in the mask; they must form a valid combo.
    Play(Mask),
    Discard(Card),
}

impl std::fmt::Display for Action {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Action::Play(mask) => {
                let score = combo::find(*mask).map_or(0, |c| c.score);
                write!(f, "play [{}] (+{score})", format_mask(*mask))
            }
            Action::Discard(card) => write!(f, "discard {card}"),
        }
    }
}

/// Everything a player can legitimately know: the field, which cards are still
/// in the deck (but not their order), and the score so far.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Observation {
    pub hand: Mask,
    pub deck: Mask,
    pub score: u32,
}

impl Observation {
    pub fn deck_len(&self) -> u32 {
        count(self.deck)
    }

    /// Cards that have been played or discarded.
    pub fn gone(&self) -> Mask {
        FULL_DECK & !(self.hand | self.deck)
    }

    pub fn is_terminal(&self) -> bool {
        self.deck == 0 && combo::best_playable(self.hand).is_none()
    }

    /// Plays first (highest score first), then discards. Discarding while the
    /// deck is empty is legal but never useful, so it is still listed.
    pub fn legal_actions(&self) -> Vec<Action> {
        if self.is_terminal() {
            return Vec::new();
        }
        let mut actions: Vec<Action> = combo::playable(self.hand).map(|c| Action::Play(c.mask)).collect();
        actions.extend(cards_in(self.hand).map(Action::Discard));
        actions
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum GameError {
    GameOver,
    NotOnField(Mask),
    NotACombo(Mask),
}

impl std::fmt::Display for GameError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            GameError::GameOver => write!(f, "the game is over"),
            GameError::NotOnField(m) => write!(f, "cards not on the field: {}", format_mask(*m)),
            GameError::NotACombo(m) => write!(f, "not a valid combo: {}", format_mask(*m)),
        }
    }
}

impl std::error::Error for GameError {}

#[derive(Clone, Debug)]
pub struct Game {
    hand: Mask,
    /// Remaining deck in draw order; the next card drawn is the last element.
    deck: Vec<Card>,
    score: u32,
    plays: u32,
    discards: u32,
}

impl Game {
    pub fn new_shuffled<R: Rng + ?Sized>(rng: &mut R) -> Game {
        let mut order: Vec<Card> = Card::all().collect();
        order.shuffle(rng);
        Game::from_parts(0, order, 0)
    }

    /// Starts from an arbitrary position. `deck` is in draw order (next card
    /// last) and must be disjoint from `hand`. The field is refilled right away.
    pub fn from_parts(hand: Mask, deck: Vec<Card>, score: u32) -> Game {
        debug_assert!(deck.iter().all(|c| c.bit() & hand == 0), "deck overlaps hand");
        let mut game = Game { hand, deck, score, plays: 0, discards: 0 };
        game.refill();
        game
    }

    fn refill(&mut self) {
        while count(self.hand) < FIELD_SIZE {
            match self.deck.pop() {
                Some(card) => self.hand |= card.bit(),
                None => break,
            }
        }
    }

    pub fn observation(&self) -> Observation {
        let deck = self.deck.iter().fold(0, |m, c| m | c.bit());
        Observation { hand: self.hand, deck, score: self.score }
    }

    pub fn hand(&self) -> Mask {
        self.hand
    }

    pub fn score(&self) -> u32 {
        self.score
    }

    pub fn plays(&self) -> u32 {
        self.plays
    }

    pub fn discards(&self) -> u32 {
        self.discards
    }

    pub fn is_over(&self) -> bool {
        self.deck.is_empty() && combo::best_playable(self.hand).is_none()
    }

    /// Applies an action and refills the field. Returns the points scored.
    pub fn apply(&mut self, action: Action) -> Result<u32, GameError> {
        if self.is_over() {
            return Err(GameError::GameOver);
        }
        let points = match action {
            Action::Play(mask) => {
                if mask & self.hand != mask {
                    return Err(GameError::NotOnField(mask & !self.hand));
                }
                let combo = combo::find(mask).ok_or(GameError::NotACombo(mask))?;
                self.hand &= !mask;
                self.plays += 1;
                combo.score
            }
            Action::Discard(card) => {
                if card.bit() & self.hand == 0 {
                    return Err(GameError::NotOnField(card.bit()));
                }
                self.hand &= !card.bit();
                self.discards += 1;
                0
            }
        };
        self.score += points;
        self.refill();
        Ok(points)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rand::SeedableRng;
    use rand::rngs::SmallRng;

    fn card(s: &str) -> Card {
        s.parse().unwrap()
    }

    fn order(cards: &[&str]) -> Vec<Card> {
        // Draw order is "last element first", so reverse the readable order.
        cards.iter().rev().map(|s| card(s)).collect()
    }

    #[test]
    fn initial_field_has_five_cards() {
        let mut rng = SmallRng::seed_from_u64(7);
        let game = Game::new_shuffled(&mut rng);
        let obs = game.observation();
        assert_eq!(count(obs.hand), 5);
        assert_eq!(obs.deck_len(), 19);
        assert_eq!(obs.hand & obs.deck, 0);
        assert_eq!(obs.gone(), 0);
    }

    #[test]
    fn play_scores_and_refills() {
        let mut game = Game::from_parts(0, order(&["R6", "R7", "R8", "Y1", "Y2", "B3", "B4", "B5"]), 0);
        let mask = card("R6").bit() | card("R7").bit() | card("R8").bit();
        assert_eq!(game.apply(Action::Play(mask)), Ok(100));
        assert_eq!(game.score(), 100);
        let obs = game.observation();
        assert_eq!(count(obs.hand), 5);
        assert_eq!(obs.deck, 0);
        assert_eq!(obs.hand & mask, 0);
        assert_eq!(obs.gone() & mask, mask);
    }

    #[test]
    fn illegal_actions_are_rejected() {
        let mut game = Game::from_parts(0, order(&["R1", "R2", "R4", "Y5", "B7", "B8"]), 0);
        let not_combo = card("R1").bit() | card("R2").bit() | card("R4").bit();
        assert_eq!(game.apply(Action::Play(not_combo)), Err(GameError::NotACombo(not_combo)));
        assert!(matches!(game.apply(Action::Discard(card("B8"))), Err(GameError::NotOnField(_))));
        assert_eq!(game.score(), 0);
    }

    #[test]
    fn game_ends_when_deck_empty_and_no_combo() {
        let mut game = Game::from_parts(0, order(&["R1", "Y3", "B5", "R7", "Y8"]), 0);
        assert!(game.is_over());
        assert!(game.observation().legal_actions().is_empty());
        assert_eq!(game.apply(Action::Discard(card("R1"))), Err(GameError::GameOver));
    }

    #[test]
    fn random_play_accounts_for_every_card() {
        let mut rng = SmallRng::seed_from_u64(42);
        for _ in 0..2000 {
            let mut game = Game::new_shuffled(&mut rng);
            while !game.is_over() {
                let actions = game.observation().legal_actions();
                let action = actions[rng.gen_range(0..actions.len())];
                game.apply(action).unwrap();
            }
            let obs = game.observation();
            assert_eq!(obs.deck, 0);
            assert_eq!(3 * game.plays() + game.discards() + count(obs.hand), 24);
            assert_eq!(game.score() % 10, 0);
        }
    }
}
