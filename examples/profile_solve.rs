//! Diagnostic: on-demand solves through the library (the path ExactPolicy uses),
//! with per-phase timing when built with `--features phase-timing`.
//!
//! cargo run --release --features phase-timing --example profile_solve -- <live cards> <reps> [reach]

use std::time::Instant;

use okey::card::Card;
use okey::exact::mode::{Additive, Levels};
use okey::exact::solver::{SolveOptions, solve, timing};
use okey::exact::universe::Universe;
use okey::goal::Goal;
use rand::SeedableRng;
use rand::rngs::SmallRng;
use rand::seq::SliceRandom;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let n: usize = args.get(1).map_or(18, |s| s.parse().unwrap());
    let reps: usize = args.get(2).map_or(3, |s| s.parse().unwrap());
    let reach = args.get(3).is_some_and(|s| s == "reach");
    let mut rng = SmallRng::seed_from_u64(5);
    let mut best = f64::INFINITY;
    let mut phases = [0u64; 3];
    for _ in 0..reps {
        let mut cards: Vec<Card> = Card::all().collect();
        cards.shuffle(&mut rng);
        let live = cards[..n].iter().fold(0, |m, c| m | c.bit());
        timing::take();
        let t = Instant::now();
        if reach {
            let levels = Levels::new(&Goal::ReachTarget { target: 400 }, 150).unwrap();
            drop(solve::<f32, _>(Universe::new(live), &levels, SolveOptions::on_demand()));
        } else {
            drop(solve::<f32, _>(Universe::new(live), &Additive, SolveOptions::on_demand()));
        }
        let el = t.elapsed().as_secs_f64();
        if el < best {
            best = el;
            phases = timing::take();
        }
    }
    let total: u64 = phases.iter().sum();
    print!("{} live={n}: best {:.3}s", if reach { "reach" } else { "avg" }, best);
    if total > 0 {
        let pct = |i: usize| 100.0 * phases[i] as f64 / (best * 1e9);
        print!(
            "  | V {:.0}%  C4 {:.0}%  C2 {:.0}%  other {:.0}%",
            pct(0),
            pct(1),
            pct(2),
            100.0 - pct(0) - pct(1) - pct(2)
        );
    }
    println!();
}
