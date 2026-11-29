//! Brute-force expectimax straight from the game rules, used only to validate
//! the layered solver. Exponential: only for small decks.

use std::collections::HashMap;

use crate::card::{FIELD_SIZE, Mask, cards_in, count};
use crate::combo;
use crate::game::Action;
use crate::goal::Goal;

pub struct Reference {
    goal: Goal,
    memo: HashMap<(Mask, Mask, u32), f64>,
}

impl Reference {
    pub fn new(goal: Goal) -> Reference {
        Reference { goal, memo: HashMap::new() }
    }

    /// Expected utility of the final score after `action`, playing optimally afterwards.
    pub fn action_value(&mut self, hand: Mask, deck: Mask, score: u32, action: Action) -> f64 {
        match action {
            Action::Play(mask) => {
                let points = combo::find(mask).expect("not a combo").score;
                self.chance(hand & !mask, deck, score + points)
            }
            Action::Discard(card) => self.chance(hand & !card.bit(), deck, score),
        }
    }

    fn chance(&mut self, hand: Mask, deck: Mask, score: u32) -> f64 {
        if count(hand) >= FIELD_SIZE || deck == 0 {
            return self.decision(hand, deck, score);
        }
        let n = count(deck) as f64;
        cards_in(deck).map(|c| self.chance(hand | c.bit(), deck & !c.bit(), score)).sum::<f64>() / n
    }

    fn decision(&mut self, hand: Mask, deck: Mask, score: u32) -> f64 {
        if let Some(&v) = self.memo.get(&(hand, deck, score)) {
            return v;
        }
        let mut best = if deck == 0 { self.goal.utility(score) } else { f64::NEG_INFINITY };
        for c in combo::playable(hand) {
            best = best.max(self.action_value(hand, deck, score, Action::Play(c.mask)));
        }
        if deck != 0 {
            for card in cards_in(hand) {
                best = best.max(self.action_value(hand, deck, score, Action::Discard(card)));
            }
        }
        self.memo.insert((hand, deck, score), best);
        best
    }
}
