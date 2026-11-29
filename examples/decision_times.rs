//! Per-decision latency of the exact policy, per goal (one core, or all
//! cores for the on-demand solves with `parallel`).
//!
//! cargo run --release --example decision_times -- <book path> <games> <budget MB> [parallel]

use std::sync::Arc;
use std::time::Instant;

use okey::card::count;
use okey::exact::ExactPolicy;
use okey::exact::book;
use okey::goal::{ChestValues, Goal};
use okey::policy::Policy;
use okey::sim;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let book = Arc::new(book::load(args.get(1).map_or("data/book-average.bin", |s| s.as_str()).as_ref()).unwrap());
    let games: u64 = args.get(2).map_or(50, |s| s.parse().unwrap());
    let budget_mb: u64 = args.get(3).map_or(256, |s| s.parse().unwrap());
    let parallel = args.get(4).is_some_and(|s| s == "parallel");
    let goals = [Goal::AverageScore, Goal::ReachTarget { target: 400 }, Goal::ChestValue(ChestValues::default())];
    println!("| goal | decisions | mean | p99 | max | live cards at max |");
    println!("|---|---:|---:|---:|---:|---:|");
    for goal in goals {
        let mut policy = ExactPolicy::new(goal, budget_mb << 20, Some(book.clone()), 64);
        policy.parallel_solve = parallel;
        let mut times: Vec<(f64, u32)> = Vec::new();
        for g in 0..games {
            let timed = TimedPolicy { inner: &policy, times: std::cell::RefCell::new(&mut times) };
            sim::play_game_with(&timed, 7, g, |_, _, _| {});
        }
        let mut sorted: Vec<f64> = times.iter().map(|t| t.0).collect();
        sorted.sort_by(f64::total_cmp);
        let (max_t, max_live) = times.iter().cloned().fold((0.0, 0), |a, b| if b.0 > a.0 { b } else { a });
        let mean = sorted.iter().sum::<f64>() / sorted.len() as f64;
        let p99 = sorted[(sorted.len() as f64 * 0.99) as usize];
        println!(
            "| {} | {} | {:.1} ms | {:.0} ms | {:.0} ms | {} |",
            goal.metric_label(),
            sorted.len(),
            mean * 1e3,
            p99 * 1e3,
            max_t * 1e3,
            max_live
        );
    }
}

struct TimedPolicy<'a, 'b> {
    inner: &'a ExactPolicy,
    times: std::cell::RefCell<&'b mut Vec<(f64, u32)>>,
}

// Single-threaded use only (play_game_with runs on the calling thread).
unsafe impl Sync for TimedPolicy<'_, '_> {}

impl Policy for TimedPolicy<'_, '_> {
    fn name(&self) -> String {
        self.inner.name()
    }

    fn choose(&self, obs: &okey::game::Observation, rng: &mut okey::policy::PolicyRng) -> okey::game::Action {
        let start = Instant::now();
        let a = self.inner.choose(obs, rng);
        self.times.borrow_mut().push((start.elapsed().as_secs_f64(), count(obs.hand | obs.deck)));
        a
    }
}
