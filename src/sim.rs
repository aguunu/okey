//! Monte Carlo evaluation of policies.
//!
//! Game `i` of a run with seed `s` always uses the same deck order, whichever
//! policy plays it (common random numbers). Differences between policies are
//! therefore due to decisions, not to luck of the draw, and runs are
//! reproducible for a given seed and binary.

use rand::SeedableRng;
use rand::rngs::SmallRng;
use rayon::prelude::*;

use crate::game::{Action, Game, Observation};
use crate::goal::{GOLD_THRESHOLD, Goal, SILVER_THRESHOLD};
use crate::policy::Policy;

/// Highest score bucket in the histogram; no real game gets close.
pub const MAX_SCORE: u32 = 600;
pub const BUCKET: u32 = 10;

#[derive(Clone, Copy, Debug)]
pub struct GameResult {
    pub score: u32,
    pub plays: u32,
    pub discards: u32,
}

fn splitmix64(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}

pub fn deck_seed(seed: u64, game: u64) -> u64 {
    splitmix64(splitmix64(seed) ^ game.wrapping_mul(2))
}

pub fn policy_seed(seed: u64, game: u64) -> u64 {
    splitmix64(splitmix64(seed) ^ game.wrapping_mul(2).wrapping_add(1))
}

/// Plays one game; `on_step` sees each observation and the chosen action.
pub fn play_game_with(
    policy: &dyn Policy,
    seed: u64,
    game_index: u64,
    mut on_step: impl FnMut(&Observation, Action, u32),
) -> GameResult {
    let mut deck_rng = SmallRng::seed_from_u64(deck_seed(seed, game_index));
    let mut policy_rng = SmallRng::seed_from_u64(policy_seed(seed, game_index));
    let mut game = Game::new_shuffled(&mut deck_rng);
    while !game.is_over() {
        let obs = game.observation();
        let action = policy.choose(&obs, &mut policy_rng);
        let points = game
            .apply(action)
            .unwrap_or_else(|e| panic!("policy {} chose an illegal action {action}: {e}", policy.name()));
        on_step(&obs, action, points);
    }
    GameResult { score: game.score(), plays: game.plays(), discards: game.discards() }
}

pub fn play_game(policy: &dyn Policy, seed: u64, game_index: u64) -> GameResult {
    play_game_with(policy, seed, game_index, |_, _, _| {})
}

#[derive(Clone, Debug)]
pub struct Stats {
    pub policy: String,
    pub games: u64,
    pub mean: f64,
    pub std_dev: f64,
    pub min: u32,
    pub max: u32,
    pub p_silver: f64,
    pub p_gold: f64,
    pub mean_plays: f64,
    pub mean_discards: f64,
    /// Expected utility under the chosen goal, and its standard error.
    pub goal_value: f64,
    pub goal_std_err: f64,
    /// `histogram[k]` counts games with score in `[k*BUCKET, (k+1)*BUCKET)`.
    pub histogram: Vec<u64>,
}

impl Stats {
    pub fn std_err(&self) -> f64 {
        self.std_dev / (self.games as f64).sqrt()
    }
}

fn mean_and_std(values: impl Iterator<Item = f64> + Clone, n: f64) -> (f64, f64) {
    let mean = values.clone().sum::<f64>() / n;
    let var = if n > 1.0 { values.map(|v| (v - mean).powi(2)).sum::<f64>() / (n - 1.0) } else { 0.0 };
    (mean, var.sqrt())
}

pub fn summarize(policy: String, results: &[GameResult], goal: Goal) -> Stats {
    assert!(!results.is_empty(), "no games to summarize");
    let n = results.len() as f64;
    let (mean, std_dev) = mean_and_std(results.iter().map(|r| r.score as f64), n);
    let (goal_value, goal_std) = mean_and_std(results.iter().map(|r| goal.utility(r.score)), n);
    let frac = |pred: &dyn Fn(&GameResult) -> bool| results.iter().filter(|r| pred(r)).count() as f64 / n;

    let mut histogram = vec![0u64; (MAX_SCORE / BUCKET + 1) as usize];
    for r in results {
        histogram[(r.score.min(MAX_SCORE) / BUCKET) as usize] += 1;
    }

    Stats {
        policy,
        games: results.len() as u64,
        mean,
        std_dev,
        min: results.iter().map(|r| r.score).min().unwrap(),
        max: results.iter().map(|r| r.score).max().unwrap(),
        p_silver: frac(&|r| r.score >= SILVER_THRESHOLD),
        p_gold: frac(&|r| r.score >= GOLD_THRESHOLD),
        mean_plays: results.iter().map(|r| r.plays as f64).sum::<f64>() / n,
        mean_discards: results.iter().map(|r| r.discards as f64).sum::<f64>() / n,
        goal_value,
        goal_std_err: goal_std / n.sqrt(),
        histogram,
    }
}

/// Plays `games` games in parallel and summarises them.
pub fn simulate(policy: &dyn Policy, games: u64, seed: u64, goal: Goal) -> Stats {
    let results: Vec<GameResult> = (0..games).into_par_iter().map(|i| play_game(policy, seed, i)).collect();
    summarize(policy.name(), &results, goal)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::policy::{GreedyPolicy, RandomPolicy};

    #[test]
    fn simulation_is_reproducible() {
        let goal = Goal::AverageScore;
        let a = simulate(&GreedyPolicy, 500, 9, goal);
        let b = simulate(&GreedyPolicy, 500, 9, goal);
        assert_eq!(a.mean, b.mean);
        assert_eq!(a.histogram, b.histogram);
    }

    #[test]
    fn same_seed_same_decks_across_policies() {
        let mut first = Vec::new();
        play_game_with(&GreedyPolicy, 3, 0, |obs, _, _| first.push(*obs));
        let mut other = Vec::new();
        play_game_with(&RandomPolicy, 3, 0, |obs, _, _| other.push(*obs));
        assert_eq!(first[0], other[0]);
    }

    #[test]
    fn stats_are_consistent() {
        let s = simulate(&GreedyPolicy, 2000, 1, Goal::ReachTarget { target: 400 });
        assert_eq!(s.histogram.iter().sum::<u64>(), 2000);
        assert!((s.goal_value - s.p_gold).abs() < 1e-12);
        assert!(s.p_gold <= s.p_silver);
        assert!(s.min as f64 <= s.mean && s.mean <= s.max as f64);
    }
}
