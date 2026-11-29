use rand::rngs::SmallRng;
use rand::seq::SliceRandom;
use rand::{Rng, SeedableRng};

use super::mode::{Additive, Levels, Mode, Q16};
use super::reference::Reference;
use super::solver::{SolveOptions, Tables, action_values, solve};
use super::universe::Universe;
use crate::card::{Card, Color, Mask, cards_in};
use crate::game::{Action, Observation};
use crate::goal::{ChestValues, Goal};

const TOL: f64 = 1e-4;

/// Random position with `n` live cards drawn from a narrow number band, so
/// combos are common even in small decks.
fn random_position(rng: &mut SmallRng, n: usize) -> (Mask, Mask) {
    let low = rng.gen_range(1..=5u8);
    let mut pool: Vec<Card> =
        Color::ALL.iter().flat_map(|&c| (low..=low + 3).map(move |num| Card::new(c, num))).collect();
    pool.shuffle(rng);
    let hand = pool[..5].iter().fold(0, |m, c| m | c.bit());
    let deck = pool[5..n].iter().fold(0, |m, c| m | c.bit());
    (hand, deck)
}

fn sorted(mut v: Vec<(Action, f64)>) -> Vec<(Action, f64)> {
    v.sort_by_key(|(a, _)| format!("{a}"));
    v
}

fn check_against_reference(actual: Vec<(Action, f64)>, reference: &mut Reference, hand: Mask, deck: Mask, score: u32) {
    let obs = Observation { hand, deck, score };
    let mut legal: Vec<Action> = obs.legal_actions();
    let actual = sorted(actual);
    legal.sort_by_key(|a| format!("{a}"));
    assert_eq!(actual.iter().map(|(a, _)| *a).collect::<Vec<_>>(), legal, "action sets differ");
    for (action, value) in actual {
        let expected = reference.action_value(hand, deck, score, action);
        assert!(
            (value - expected).abs() < TOL,
            "{action}: solver {value} vs reference {expected} (field {hand:x}, deck {deck:x}, score {score})"
        );
    }
}

fn additive(tables: &Tables<f32>, hand: Mask, deck: Mask, score: u32) -> Vec<(Action, f64)> {
    action_values(tables, &Additive, hand, deck)
        .expect("position not covered")
        .into_iter()
        .map(|(a, v)| (a, score as f64 + v[0] as f64))
        .collect()
}

fn leveled(tables: &Tables<f32>, levels: &Levels, hand: Mask, deck: Mask, score: u32) -> Vec<(Action, f64)> {
    let j = levels.level_of(score);
    action_values(tables, levels, hand, deck)
        .expect("position not covered")
        .into_iter()
        .map(|(a, v)| (a, v[j] as f64))
        .collect()
}

#[test]
fn average_goal_matches_brute_force() {
    let mut rng = SmallRng::seed_from_u64(11);
    for n in 5..=11 {
        for _ in 0..6 {
            let (hand, deck) = random_position(&mut rng, n);
            let score = 10 * rng.gen_range(0..20);
            let tables = solve::<f32, _>(Universe::new(hand | deck), &Additive, SolveOptions::on_demand());
            let mut reference = Reference::new(Goal::AverageScore);
            check_against_reference(additive(&tables, hand, deck, score), &mut reference, hand, deck, score);
        }
    }
}

#[test]
fn threshold_goals_match_brute_force() {
    let mut rng = SmallRng::seed_from_u64(12);
    for n in 6..=11 {
        for _ in 0..4 {
            let (hand, deck) = random_position(&mut rng, n);
            let score = 10 * rng.gen_range(0..30);
            let goals = [
                Goal::ReachTarget { target: score + 10 * rng.gen_range(3..20) },
                Goal::ChestValue(ChestValues { bronze: 1.0, silver: 2.5, gold: 7.0 }),
            ];
            for goal in goals {
                let Some(levels) = Levels::new(&goal, score) else { continue };
                let tables = solve::<f32, _>(Universe::new(hand | deck), &levels, SolveOptions::on_demand());
                let mut reference = Reference::new(goal);
                check_against_reference(
                    leveled(&tables, &levels, hand, deck, score),
                    &mut reference,
                    hand,
                    deck,
                    score,
                );
            }
        }
    }
}

/// A solution for a live set must answer every later position of the game:
/// smaller live sets and (for threshold goals) higher scores.
#[test]
fn solution_covers_sub_positions() {
    let mut rng = SmallRng::seed_from_u64(13);
    for _ in 0..8 {
        let (hand, deck) = random_position(&mut rng, 11);
        let live = hand | deck;
        let goal = Goal::ReachTarget { target: 250 };
        let levels = Levels::new(&goal, 100).unwrap();
        let add = solve::<f32, _>(Universe::new(live), &Additive, SolveOptions::on_demand());
        let lev = solve::<f32, _>(Universe::new(live), &levels, SolveOptions::on_demand());

        let mut cards: Vec<Card> = cards_in(live).collect();
        cards.shuffle(&mut rng);
        let sub_n = rng.gen_range(6..=10);
        let sub_hand = cards[..5].iter().fold(0, |m, c| m | c.bit());
        let sub_deck = cards[5..sub_n].iter().fold(0, |m, c| m | c.bit());
        let score = 100 + 10 * rng.gen_range(0..10);

        let mut r_avg = Reference::new(Goal::AverageScore);
        check_against_reference(additive(&add, sub_hand, sub_deck, score), &mut r_avg, sub_hand, sub_deck, score);
        // Threshold solutions only store score levels reachable from the root.
        if lev.has_level(sub_hand | sub_deck, levels.level_of(score)) {
            let mut r_goal = Reference::new(goal);
            check_against_reference(
                leveled(&lev, &levels, sub_hand, sub_deck, score),
                &mut r_goal,
                sub_hand,
                sub_deck,
                score,
            );
        }
    }
}

/// Sparse (reachable levels only) and dense layouts give identical values at
/// every reachable level.
#[test]
fn sparse_levels_match_dense() {
    let mut rng = SmallRng::seed_from_u64(18);
    for _ in 0..12 {
        let n = rng.gen_range(8..=12);
        let (hand, deck) = random_position(&mut rng, n);
        let score = 10 * rng.gen_range(0..25);
        for goal in
            [Goal::ReachTarget { target: score + 10 * rng.gen_range(5..20) }, Goal::ChestValue(ChestValues::default())]
        {
            let Some(levels) = Levels::new(&goal, score) else { continue };
            let uni = || Universe::new(hand | deck);
            let sparse = solve::<f32, _>(uni(), &levels, SolveOptions::on_demand());
            let dense =
                solve::<f32, _>(uni(), &levels, SolveOptions { dense_levels: true, ..SolveOptions::on_demand() });
            assert!(sparse_table_entries_of(&sparse) < sparse_table_entries_of(&dense));
            // Every sub-position: compare at each level the sparse solution has.
            let cards: Vec<Card> = cards_in(hand | deck).collect();
            for trial in 0..20 {
                let mut c = cards.clone();
                c.shuffle(&mut rng);
                let m = if trial == 0 { n } else { rng.gen_range(6..=n) };
                let (h, d) = (c[..5].iter().fold(0, |a, x| a | x.bit()), c[5..m].iter().fold(0, |a, x| a | x.bit()));
                let (Some(a), Some(b)) = (action_values(&sparse, &levels, h, d), action_values(&dense, &levels, h, d))
                else {
                    panic!("position not covered")
                };
                for ((act_a, va), (act_b, vb)) in a.iter().zip(&b) {
                    assert_eq!(act_a, act_b);
                    for j in 0..levels.k() {
                        if sparse.has_level(h | d, j) {
                            assert!((va[j] - vb[j]).abs() < 1e-6, "level {j}: {} vs {}", va[j], vb[j]);
                        }
                    }
                }
            }
        }
    }
}

fn sparse_table_entries_of(t: &Tables<f32>) -> usize {
    t.c4.iter().chain(&t.c2).flatten().map(Vec::len).sum()
}

/// Every position reached by actual play from a solved root has its score
/// level stored (the reachable-level bound is a superset of real play).
#[test]
fn real_play_stays_within_reachable_levels() {
    use crate::game::Game;
    let mut rng = SmallRng::seed_from_u64(19);
    for _ in 0..10 {
        let (hand, deck) = random_position(&mut rng, 12);
        let score = 10 * rng.gen_range(0..10);
        let goal = Goal::ReachTarget { target: score + 200 };
        let levels = Levels::new(&goal, score).unwrap();
        let tables = solve::<f32, _>(Universe::new(hand | deck), &levels, SolveOptions::on_demand());
        for _ in 0..30 {
            let mut order: Vec<Card> = cards_in(deck).collect();
            order.shuffle(&mut rng);
            let mut game = Game::from_parts(hand, order, score);
            while !game.is_over() {
                let obs = game.observation();
                assert!(tables.has_level(obs.hand | obs.deck, levels.level_of(obs.score)));
                let actions = obs.legal_actions();
                game.apply(actions[rng.gen_range(0..actions.len())]).unwrap();
            }
        }
    }
}

#[test]
fn endgame_positions() {
    let mut rng = SmallRng::seed_from_u64(14);
    for _ in 0..20 {
        let (hand, _) = random_position(&mut rng, 5);
        let tables = solve::<f32, _>(Universe::new(hand), &Additive, SolveOptions::on_demand());
        let mut reference = Reference::new(Goal::AverageScore);
        check_against_reference(additive(&tables, hand, 0, 40), &mut reference, hand, 0, 40);
    }
}

#[test]
fn quantized_tables_stay_close() {
    let mut rng = SmallRng::seed_from_u64(15);
    let (hand, deck) = random_position(&mut rng, 12);
    let uni = || Universe::new(hand | deck);
    let exact = solve::<f32, _>(uni(), &Additive, SolveOptions::on_demand());
    let quant = solve::<Q16, _>(uni(), &Additive, SolveOptions::on_demand());
    let a = action_values(&exact, &Additive, hand, deck).unwrap();
    let b = action_values(&quant, &Additive, hand, deck).unwrap();
    for ((_, x), (_, y)) in a.iter().zip(&b) {
        assert!((x[0] - y[0]).abs() < 0.05, "{} vs {}", x[0], y[0]);
    }
}

#[test]
fn parallel_and_dropping_layers_give_same_root() {
    let mut rng = SmallRng::seed_from_u64(16);
    let (hand, deck) = random_position(&mut rng, 12);
    let uni = || Universe::new(hand | deck);
    let full = SolveOptions { root_mean: true, ..SolveOptions::on_demand() };
    let lean = SolveOptions {
        parallel: true,
        keep_c4_from: 11,
        keep_c2_from: 9,
        root_mean: true,
        ..SolveOptions::on_demand()
    };
    let a = solve::<f32, _>(uni(), &Additive, full);
    let b = solve::<f32, _>(uni(), &Additive, lean);
    assert_eq!(a.root_mean, b.root_mean);
    assert!(b.c4[8].is_none() && b.c4[11].is_some() && b.c2[9].is_some());
    assert_eq!(action_values(&a, &Additive, hand, deck), action_values(&b, &Additive, hand, deck));
}

/// When the target is out of reach every move ties under the threshold goal;
/// the policy must then play exactly like the average-goal policy.
#[test]
fn hopeless_target_falls_back_to_average_play() {
    use super::ExactPolicy;
    use crate::policy::Policy;
    let mut rng = SmallRng::seed_from_u64(17);
    let budget = 64 << 20;
    let avg = ExactPolicy::new(Goal::AverageScore, budget, None, 4);
    for _ in 0..20 {
        let (hand, deck) = random_position(&mut rng, 10);
        let obs = Observation { hand, deck, score: 50 };
        let reach = ExactPolicy::new(Goal::ReachTarget { target: 540 }, budget, None, 4);
        let eval = reach.evaluate(&obs).unwrap();
        assert!(eval.actions.iter().all(|(_, v)| *v == 0.0), "target should be unreachable");
        assert_eq!(reach.choose(&obs, &mut rng), avg.choose(&obs, &mut rng));
    }
}
