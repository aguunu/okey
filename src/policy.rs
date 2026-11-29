//! Baseline policies. See `docs/BASELINES.md` for descriptions and results.
//!
//! A policy maps what the player can see (`Observation`) to an action. The
//! simple heuristics are goal-agnostic; `RolloutPolicy` maximises the expected
//! utility of the selected `Goal`.

use rand::rngs::SmallRng;
use rand::seq::SliceRandom;

use std::sync::Arc;

use crate::card::{Card, cards_in, count};
use crate::combo;
use crate::exact::ExactPolicy;
use crate::exact::book::Book;
use crate::game::{Action, Game, Observation};
use crate::goal::Goal;

pub type PolicyRng = SmallRng;

pub trait Policy: Sync {
    fn name(&self) -> String;

    /// Must return one of `obs.legal_actions()`. Never called on terminal states.
    fn choose(&self, obs: &Observation, rng: &mut PolicyRng) -> Action;

    /// Relative cost hint so the CLI can use fewer games for slow policies.
    fn is_expensive(&self) -> bool {
        false
    }
}

/// Weight of a still-completable combo by how many of its cards are already on
/// the field (index = cards on field, 1..=3).
const FIELD_WEIGHT: [f64; 4] = [0.0, 1.0, 3.0, 9.0];

/// Heuristic usefulness of keeping `card`: sum over combos that contain it and
/// whose other cards are still on the field or in the deck, weighted by combo
/// score and by how close the combo is to completion.
pub fn card_potential(card: Card, obs: &Observation) -> f64 {
    let live = obs.hand | obs.deck;
    combo::containing(card)
        .filter(|c| c.mask & live == c.mask)
        .map(|c| c.score as f64 * FIELD_WEIGHT[count(c.mask & obs.hand) as usize])
        .sum()
}

/// Field card with the lowest potential; ties go to the lowest number.
pub fn least_useful_card(obs: &Observation) -> Card {
    cards_in(obs.hand)
        .min_by(|a, b| card_potential(*a, obs).total_cmp(&card_potential(*b, obs)).then(a.number().cmp(&b.number())))
        .expect("least_useful_card called with an empty field")
}

/// Uniformly random legal action. Lower bound / sanity check.
pub struct RandomPolicy;

impl Policy for RandomPolicy {
    fn name(&self) -> String {
        "random".into()
    }

    fn choose(&self, obs: &Observation, rng: &mut PolicyRng) -> Action {
        *obs.legal_actions().choose(rng).expect("no legal action")
    }
}

/// Plays the highest-scoring combo on the field as soon as there is one;
/// otherwise discards the least useful card.
#[derive(Clone, Copy, Default)]
pub struct GreedyPolicy;

impl Policy for GreedyPolicy {
    fn name(&self) -> String {
        "greedy".into()
    }

    fn choose(&self, obs: &Observation, _rng: &mut PolicyRng) -> Action {
        match combo::best_playable(obs.hand) {
            Some(c) => Action::Play(c.mask),
            None => Action::Discard(least_useful_card(obs)),
        }
    }
}

/// Only plays a combo worth at least `min_score` (or anything once the deck is
/// empty); otherwise discards the least useful card, hoping for better combos.
pub struct PatientPolicy {
    pub min_score: u32,
}

impl Policy for PatientPolicy {
    fn name(&self) -> String {
        format!("patient-{}", self.min_score)
    }

    fn choose(&self, obs: &Observation, _rng: &mut PolicyRng) -> Action {
        match combo::best_playable(obs.hand) {
            Some(c) if c.score >= self.min_score || obs.deck == 0 => Action::Play(c.mask),
            _ => Action::Discard(least_useful_card(obs)),
        }
    }
}

/// One-step Monte Carlo lookahead: for each legal action, samples `rollouts`
/// orderings of the remaining deck, finishes the game with `GreedyPolicy`, and
/// picks the action with the highest mean utility for `goal` (ties broken by
/// mean score). All actions are evaluated on the same sampled orderings
/// (common random numbers), which makes the comparison much less noisy.
pub struct RolloutPolicy {
    pub rollouts: usize,
    pub goal: Goal,
}

impl RolloutPolicy {
    fn evaluate(&self, obs: &Observation, action: Action, orders: &[Vec<Card>], rng: &mut PolicyRng) -> (f64, f64) {
        let base = GreedyPolicy;
        let (mut utility, mut score) = (0.0, 0.0);
        for order in orders {
            let mut game = Game::from_parts(obs.hand, order.clone(), obs.score);
            game.apply(action).expect("rollout applied an illegal action");
            while !game.is_over() {
                let a = base.choose(&game.observation(), rng);
                game.apply(a).expect("base policy chose an illegal action");
            }
            utility += self.goal.utility(game.score());
            score += game.score() as f64;
        }
        let n = orders.len() as f64;
        (utility / n, score / n)
    }
}

impl Policy for RolloutPolicy {
    fn name(&self) -> String {
        format!("rollout-{}", self.rollouts)
    }

    fn is_expensive(&self) -> bool {
        true
    }

    fn choose(&self, obs: &Observation, rng: &mut PolicyRng) -> Action {
        let mut actions = obs.legal_actions();
        if obs.deck == 0 {
            actions.retain(|a| matches!(a, Action::Play(_)));
        }
        if actions.len() == 1 {
            return actions[0];
        }

        let deck: Vec<Card> = cards_in(obs.deck).collect();
        let orders: Vec<Vec<Card>> = (0..self.rollouts.max(1))
            .map(|_| {
                let mut order = deck.clone();
                order.shuffle(rng);
                order
            })
            .collect();

        let mut best = actions[0];
        let mut best_value = (f64::NEG_INFINITY, f64::NEG_INFINITY);
        for &action in &actions {
            let value = self.evaluate(obs, action, &orders, rng);
            if value.0 > best_value.0 || (value.0 == best_value.0 && value.1 > best_value.1) {
                best = action;
                best_value = value;
            }
        }
        best
    }
}

pub const DEFAULT_POLICIES: &[&str] =
    &["random", "greedy", "patient-40", "patient-50", "patient-60", "patient-70", "rollout"];

/// Settings shared by the policies that need them.
#[derive(Clone)]
pub struct PolicyConfig {
    pub goal: Goal,
    /// Sampled deck orders per action for `rollout` (and the exact policy's fallback).
    pub rollouts: usize,
    /// Precomputed full-solve tables for `exact` (average goal only).
    pub book: Option<Arc<Book>>,
    /// Memory budget for one on-demand exact solve.
    pub exact_budget_bytes: u64,
}

impl PolicyConfig {
    pub fn new(goal: Goal) -> PolicyConfig {
        PolicyConfig { goal, rollouts: 64, book: None, exact_budget_bytes: 256 << 20 }
    }
}

/// Builds a policy from its CLI name: `random`, `greedy`, `patient-<min score>`,
/// `rollout` (uses `cfg.rollouts`), `rollout-<n>` or `exact`.
pub fn by_name(name: &str, cfg: &PolicyConfig) -> Result<Box<dyn Policy>, String> {
    let (goal, rollouts) = (cfg.goal, cfg.rollouts);
    let name = name.trim().to_ascii_lowercase();
    match name.as_str() {
        "random" => return Ok(Box::new(RandomPolicy)),
        "greedy" => return Ok(Box::new(GreedyPolicy)),
        "rollout" => return Ok(Box::new(RolloutPolicy { rollouts, goal })),
        "exact" => {
            return Ok(Box::new(ExactPolicy::new(goal, cfg.exact_budget_bytes, cfg.book.clone(), rollouts)));
        }
        _ => {}
    }
    if let Some(n) = name.strip_prefix("patient-") {
        let min_score = n.parse().map_err(|_| format!("invalid patient threshold in '{name}'"))?;
        return Ok(Box::new(PatientPolicy { min_score }));
    }
    if let Some(n) = name.strip_prefix("rollout-") {
        let rollouts = n.parse().map_err(|_| format!("invalid rollout count in '{name}'"))?;
        return Ok(Box::new(RolloutPolicy { rollouts, goal }));
    }
    Err(format!("unknown policy '{name}' (try: random, greedy, patient-<N>, rollout, rollout-<N>, exact)"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::card::Mask;
    use rand::SeedableRng;

    fn mask_of(cards: &[&str]) -> Mask {
        cards.iter().map(|s| s.parse::<Card>().unwrap().bit()).fold(0, |a, b| a | b)
    }

    fn rng() -> PolicyRng {
        SmallRng::seed_from_u64(1)
    }

    #[test]
    fn greedy_plays_best_combo() {
        let hand = mask_of(&["R6", "R7", "R8", "Y8", "B8"]);
        let obs = Observation { hand, deck: mask_of(&["B1"]), score: 0 };
        assert_eq!(GreedyPolicy.choose(&obs, &mut rng()), Action::Play(mask_of(&["R6", "R7", "R8"])));
    }

    #[test]
    fn discard_prefers_dead_cards() {
        // R1 can only combine with cards that are gone, so it is useless.
        let hand = mask_of(&["R1", "R6", "R7", "Y7", "B7"]);
        let deck = mask_of(&["R8", "Y8", "B8", "R5"]);
        let obs = Observation { hand, deck, score: 0 };
        assert_eq!(least_useful_card(&obs), "R1".parse().unwrap());
    }

    #[test]
    fn patient_waits_for_big_combos() {
        let hand = mask_of(&["R1", "Y2", "B3", "R7", "R8"]);
        let obs = Observation { hand, deck: mask_of(&["R6", "Y5"]), score: 0 };
        let policy = PatientPolicy { min_score: 50 };
        assert!(matches!(policy.choose(&obs, &mut rng()), Action::Discard(_)));
        let last = Observation { deck: 0, ..obs };
        assert!(matches!(policy.choose(&last, &mut rng()), Action::Play(_)));
    }

    #[test]
    fn policies_only_choose_legal_actions() {
        let cfg = PolicyConfig { rollouts: 8, exact_budget_bytes: 8 << 20, ..PolicyConfig::new(Goal::AverageScore) };
        for name in DEFAULT_POLICIES.iter().chain(&["exact"]) {
            let policy = by_name(name, &cfg).unwrap();
            let mut r = rng();
            for _ in 0..20 {
                let mut game = Game::new_shuffled(&mut r);
                while !game.is_over() {
                    let obs = game.observation();
                    let action = policy.choose(&obs, &mut r);
                    assert!(obs.legal_actions().contains(&action), "{name} chose {action}");
                    game.apply(action).unwrap();
                }
            }
        }
    }

    #[test]
    fn by_name_parses() {
        let cfg = PolicyConfig::new(Goal::AverageScore);
        assert_eq!(by_name("patient-60", &cfg).unwrap().name(), "patient-60");
        assert_eq!(by_name("rollout-32", &cfg).unwrap().name(), "rollout-32");
        assert_eq!(by_name("exact", &cfg).unwrap().name(), "exact");
        assert!(by_name("patient-x", &cfg).is_err());
        assert!(by_name("nope", &cfg).is_err());
    }
}
