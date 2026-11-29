//! Computes the advice for a position, on a dedicated worker thread.
//!
//! `ExactPolicy` caches its last solution per thread, so keeping all solves on
//! one thread lets later positions of the same game become pure lookups. The
//! worker always skips to the newest request, so fast clicking never queues
//! up stale solves.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Instant;

use okey::exact::book::Book;
use okey::exact::mode::Levels;
use okey::exact::{ExactPolicy, Source};
use okey::game::{Action, Observation};
use okey::goal::Goal;
use okey::policy::Policy;
use rand::SeedableRng;
use rand::rngs::SmallRng;

/// Memory for one on-demand solve. Bigger = threshold goals exact earlier.
/// 1.5 GB covers every position with 18 cards in play (750-1190 MB measured),
/// so the 300+ / 400+ chances appear right after the opening book ends.
pub const BUDGET_BYTES: u64 = 1536 << 20;

#[derive(Clone, Debug)]
pub struct Row {
    pub action: Action,
    /// Value under the selected goal (None when only the proxy is available).
    pub goal_value: Option<f64>,
    /// Expected final score, if available.
    pub expected_score: Option<f64>,
    /// Best achievable chance of finishing with at least 300 (Silver) after
    /// this move, playing for that from here on. None = not computable yet.
    pub p300: Option<f64>,
    /// Same for 400 (Gold).
    pub p400: Option<f64>,
}

pub const SILVER: u32 = 300;
pub const GOLD: u32 = 400;

#[derive(Clone, Debug)]
pub struct Advice {
    pub best: Action,
    /// Best first, then by goal value (or expected score for the proxy).
    pub rows: Vec<Row>,
    pub source: String,
    /// Set when the selected goal could not be solved exactly yet.
    pub note: Option<String>,
    pub millis: f64,
}

fn source_name(s: Source) -> &'static str {
    match s {
        Source::Book => "opening book",
        Source::Solved => "exact solve",
    }
}

fn exact_policy(goal: Goal, book: Option<Arc<Book>>) -> ExactPolicy {
    let mut policy = ExactPolicy::new(goal, BUDGET_BYTES, book, 64);
    policy.parallel_solve = true;
    policy
}

type Values = HashMap<Action, f64>;

/// Exact value of every move for `goal`, or None if the position is still too
/// large to solve for it. `Some((None, _))` means the goal is already decided
/// (the score has reached its cap), so every move has the same value.
fn goal_values(obs: &Observation, goal: Goal, book: Option<Arc<Book>>) -> Option<(Option<Source>, Values)> {
    if goal != Goal::AverageScore && Levels::new(&goal, obs.score).is_none() {
        let settled = goal.utility(obs.score);
        return Some((None, obs.legal_actions().into_iter().map(|a| (a, settled)).collect()));
    }
    let eval = exact_policy(goal, book).evaluate(obs)?;
    Some((Some(eval.source), eval.actions.into_iter().collect()))
}

pub fn advise(obs: &Observation, goal: Goal, book: Option<Arc<Book>>) -> Result<Advice, String> {
    let start = Instant::now();
    let policy = exact_policy(goal, book.clone());

    let avg = goal_values(obs, Goal::AverageScore, book.clone());
    let p300 = goal_values(obs, Goal::ReachTarget { target: SILVER }, book.clone());
    let p400 = goal_values(obs, Goal::ReachTarget { target: GOLD }, book.clone());
    let exact = match goal {
        Goal::AverageScore => avg.clone(),
        Goal::ReachTarget { target: SILVER } => p300.clone(),
        Goal::ReachTarget { target: GOLD } => p400.clone(),
        _ => goal_values(obs, goal, book),
    };
    let source_text = |s: Option<Source>| s.map_or("score already reached the goal", source_name);
    let (source, note) = match (&exact, &avg) {
        (Some((s, _)), _) => (source_text(*s).to_string(), None),
        (None, Some((s, _))) => (
            format!("{} (average goal)", source_text(*s)),
            Some(
                "Too early to solve this goal exactly: showing the average-optimal move, \
                 which is what the exact policy plays here."
                    .to_string(),
            ),
        ),
        (None, None) => {
            return Err("No exact answer for this position. Run `okey solve` to create the \
                        opening book (data/book-average.bin) and restart."
                .into());
        }
    };

    let best = policy.choose(obs, &mut SmallRng::seed_from_u64(0));
    let values = |v: Option<(Option<Source>, Values)>| v.map(|(_, m)| m).unwrap_or_default();
    let (goal_vals, avg_vals, p300_vals, p400_vals) = (values(exact), values(avg), values(p300), values(p400));
    let mut rows: Vec<Row> = obs
        .legal_actions()
        .into_iter()
        .map(|action| Row {
            action,
            goal_value: goal_vals.get(&action).copied(),
            expected_score: avg_vals.get(&action).copied(),
            p300: p300_vals.get(&action).copied(),
            p400: p400_vals.get(&action).copied(),
        })
        .collect();
    // Best first, then by goal value, then by expected score (threshold goals
    // often tie, e.g. every move at 100%).
    let value = |v: Option<f64>| v.unwrap_or(f64::NEG_INFINITY);
    rows.sort_by(|a, b| {
        (a.action != best)
            .cmp(&(b.action != best))
            .then(value(b.goal_value).total_cmp(&value(a.goal_value)))
            .then(value(b.expected_score).total_cmp(&value(a.expected_score)))
    });
    Ok(Advice { best, rows, source, note, millis: start.elapsed().as_secs_f64() * 1e3 })
}

pub struct Request {
    pub obs: Observation,
    pub goal: Goal,
    pub book: Option<Arc<Book>>,
    pub reply: Sender<Result<Advice, String>>,
}

pub fn spawn_worker() -> Sender<Request> {
    let (tx, rx): (Sender<Request>, Receiver<Request>) = channel();
    std::thread::Builder::new()
        .name("okey-advisor".into())
        .spawn(move || {
            while let Ok(mut req) = rx.recv() {
                while let Ok(newer) = rx.try_recv() {
                    req = newer;
                }
                let result = advise(&req.obs, req.goal, req.book.clone());
                let _ = req.reply.send(result);
            }
        })
        .expect("cannot start advisor thread");
    tx
}

#[cfg(test)]
mod tests {
    use super::*;
    use okey::card::Mask;

    fn mask(s: &str) -> Mask {
        s.split_whitespace().map(|c| c.parse::<okey::card::Card>().unwrap().bit()).fold(0, |a, b| a | b)
    }

    #[test]
    fn late_game_is_exact_for_every_goal() {
        // 9 live cards: solvable without the book.
        let obs = Observation { hand: mask("Y6 B6 B7 Y8 B8"), deck: mask("R1 R3 Y7 B4"), score: 220 };
        for goal in [Goal::AverageScore, Goal::ReachTarget { target: 400 }] {
            let advice = advise(&obs, goal, None).unwrap();
            assert!(advice.note.is_none());
            assert_eq!(advice.best, Action::Play(mask("B6 B7 B8")));
            assert_eq!(advice.rows[0].action, advice.best);
            let rest: Vec<(f64, f64)> =
                advice.rows[1..].iter().map(|r| (r.goal_value.unwrap(), r.expected_score.unwrap())).collect();
            assert!(rest.windows(2).all(|w| w[0].0 > w[1].0 || (w[0].0 == w[1].0 && w[0].1 >= w[1].1)));
            assert_eq!(advice.rows.len(), obs.legal_actions().len());
            for r in &advice.rows {
                let (p3, p4) = (r.p300.unwrap(), r.p400.unwrap());
                assert!((0.0..=1.0).contains(&p4) && p4 <= p3 + 1e-6, "400+ cannot beat 300+");
            }
        }
    }

    #[test]
    fn reached_targets_show_certainty_not_expected_scores() {
        // Score 400 already: every move keeps 100% for 300+ and 400+.
        let obs = Observation { hand: mask("Y6 B6 B7 Y8 B8"), deck: mask("R1 R3 Y7 B4"), score: 400 };
        let advice = advise(&obs, Goal::ReachTarget { target: 400 }, None).unwrap();
        for r in &advice.rows {
            assert_eq!((r.goal_value, r.p300, r.p400), (Some(1.0), Some(1.0), Some(1.0)));
            assert!(r.expected_score.unwrap() >= 400.0);
        }
        assert_eq!(advice.best, Action::Play(mask("B6 B7 B8")), "ties broken by expected score");
    }

    #[test]
    fn opening_without_book_reports_an_error() {
        let obs = Observation {
            hand: mask("R1 R2 R3 Y4 B5"),
            deck: okey::card::FULL_DECK & !mask("R1 R2 R3 Y4 B5"),
            score: 0,
        };
        assert!(advise(&obs, Goal::AverageScore, None).is_err());
    }
}
