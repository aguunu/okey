//! `ExactPolicy`: plays optimally for the selected goal wherever an exact answer
//! is available, and falls back to Monte Carlo rollouts elsewhere.
//!
//! Sources, tried in order:
//! 1. Book (average goal only): precomputed tables from the full solve.
//! 2. On-demand exact solve of the current live set, if its tables fit in the
//!    memory budget. The solution covers every later position of the same
//!    game, so it is cached (per thread) and reused.
//! 3. Threshold goals only: the exact average-optimal move (sources 1-2 for
//!    the average goal).
//! 4. Fallback: `RolloutPolicy` for the same goal.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use super::book::Book;
use super::mode::{Additive, Levels, Mode};
use super::solver::{SolveOptions, Tables, action_values, solve, sparse_table_entries, table_entries};
use super::universe::Universe;
use crate::card::{Mask, count};
use crate::combo;
use crate::game::{Action, Observation};
use crate::goal::Goal;
use crate::policy::{Policy, PolicyRng, RolloutPolicy};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Book,
    Solved,
}

/// Value of each legal action in goal units: expected final score for the
/// average goal, expected utility of the final score otherwise.
#[derive(Clone, Debug)]
pub struct Evaluation {
    pub source: Source,
    pub actions: Vec<(Action, f64)>,
}

impl Evaluation {
    /// Best action; near-ties go to the play worth the most immediate points.
    pub fn best(&self) -> Action {
        const EPS: f64 = 1e-6;
        let points = |a: &Action| match a {
            Action::Play(m) => combo::find(*m).map_or(0, |c| c.score),
            Action::Discard(_) => 0,
        };
        let mut best = self.actions[0];
        for &cand in &self.actions[1..] {
            if cand.1 > best.1 + EPS || (cand.1 > best.1 - EPS && points(&cand.0) > points(&best.0)) {
                best = cand;
            }
        }
        best.0
    }

    /// Actions whose value is within `EPS` of the best one.
    pub fn near_best(&self) -> Vec<Action> {
        const EPS: f64 = 1e-6;
        let top = self.actions.iter().map(|a| a.1).fold(f64::NEG_INFINITY, f64::max);
        self.actions.iter().filter(|a| a.1 > top - EPS).map(|a| a.0).collect()
    }

    pub fn sorted(&self) -> Vec<(Action, f64)> {
        let mut v = self.actions.clone();
        v.sort_by(|a, b| b.1.total_cmp(&a.1));
        v
    }
}

enum SolvedMode {
    Additive,
    Levels(Levels),
}

struct Solved {
    /// `None` for the average goal (additive values are goal independent).
    goal: Option<Goal>,
    mode: SolvedMode,
    tables: Tables<f32>,
}

impl Solved {
    fn covers(&self, obs: &Observation, goal: Option<&Goal>) -> bool {
        if !self.tables.universe.contains(obs.hand | obs.deck) || self.goal.as_ref() != goal {
            return false;
        }
        match &self.mode {
            SolvedMode::Additive => true,
            SolvedMode::Levels(l) => {
                obs.score >= l.base && self.tables.has_level(obs.hand | obs.deck, l.level_of(obs.score))
            }
        }
    }

    fn evaluate(&self, obs: &Observation) -> Option<Vec<(Action, f64)>> {
        match &self.mode {
            SolvedMode::Additive => additive_values(&self.tables, obs),
            SolvedMode::Levels(l) => {
                let j = l.level_of(obs.score);
                let vals = action_values(&self.tables, l, obs.hand, obs.deck)?;
                Some(vals.into_iter().map(|(a, v)| (a, v[j] as f64)).collect())
            }
        }
    }
}

fn additive_values<T: super::mode::Cell>(tables: &Tables<T>, obs: &Observation) -> Option<Vec<(Action, f64)>> {
    let vals = action_values(tables, &Additive, obs.hand, obs.deck)?;
    Some(vals.into_iter().map(|(a, v)| (a, obs.score as f64 + v[0] as f64)).collect())
}

/// Solutions kept per thread. Callers that evaluate several goals for the same
/// position (the GUI shows expected score, P(300+) and P(400+) together) need
/// a few; more would only hold memory.
const CACHE_LIMIT: usize = 4;

thread_local! {
    /// At most one solution per goal key (threshold goal + average tie-breaker),
    /// and at most `CACHE_LIMIT` in total (oldest dropped first).
    static CACHE: RefCell<Vec<Rc<Solved>>> = const { RefCell::new(Vec::new()) };
}

pub struct ExactPolicy {
    pub goal: Goal,
    /// Maximum number of f32 cells for an on-demand solve.
    pub budget_cells: u64,
    pub book: Option<Arc<Book>>,
    pub fallback: RolloutPolicy,
    /// Run on-demand solves on all cores. Right for one position at a time
    /// (`analyze`, an advisor); wrong for `simulate`, which already runs one
    /// game per core.
    pub parallel_solve: bool,
}

impl ExactPolicy {
    pub fn new(goal: Goal, budget_bytes: u64, book: Option<Arc<Book>>, fallback_rollouts: usize) -> ExactPolicy {
        ExactPolicy {
            goal,
            budget_cells: budget_bytes / 4,
            book,
            fallback: RolloutPolicy { rollouts: fallback_rollouts, goal },
            parallel_solve: false,
        }
    }

    fn solve_options(&self) -> SolveOptions {
        SolveOptions { parallel: self.parallel_solve, ..SolveOptions::on_demand() }
    }

    /// Exact action values for `obs` under the policy's goal, or `None` if no
    /// exact source covers it.
    pub fn evaluate(&self, obs: &Observation) -> Option<Evaluation> {
        self.evaluate_for(&self.goal, obs)
    }

    fn evaluate_for(&self, goal: &Goal, obs: &Observation) -> Option<Evaluation> {
        let levels = Levels::new(goal, obs.score);
        if levels.is_none()
            && let Some(book) = &self.book
            && let Some(actions) = additive_values(book.as_ref(), obs)
        {
            return Some(Evaluation { source: Source::Book, actions });
        }

        let goal_key = levels.as_ref().map(|_| *goal);
        let cached = CACHE.with(|c| c.borrow().iter().find(|s| s.covers(obs, goal_key.as_ref())).cloned());
        if let Some(s) = cached
            && let Some(actions) = s.evaluate(obs)
        {
            return Some(Evaluation { source: Source::Solved, actions });
        }

        let live: Mask = obs.hand | obs.deck;
        // Every live set stores at least one level, so the 1-level size is a
        // cheap lower bound; the exact sparse size is only computed when the
        // position might fit.
        if table_entries(count(live), 1) > self.budget_cells {
            return None;
        }
        let universe = Universe::new(live);
        let cells = match &levels {
            None => table_entries(count(live), 1),
            Some(l) => sparse_table_entries(&universe, l.k()),
        };
        if cells > self.budget_cells {
            return None;
        }
        let solved = Rc::new(match levels {
            None => Solved {
                goal: None,
                mode: SolvedMode::Additive,
                tables: solve(universe, &Additive, self.solve_options()),
            },
            Some(l) => {
                let tables = solve(universe, &l, self.solve_options());
                Solved { goal: goal_key, mode: SolvedMode::Levels(l), tables }
            }
        });
        let actions = solved.evaluate(obs)?;
        CACHE.with(|c| {
            let mut c = c.borrow_mut();
            c.retain(|s| s.goal != goal_key);
            c.push(solved);
            if c.len() > CACHE_LIMIT {
                c.remove(0);
            }
        });
        Some(Evaluation { source: Source::Solved, actions })
    }
}

impl Policy for ExactPolicy {
    fn name(&self) -> String {
        if self.book.is_some() { "exact+book".into() } else { "exact".into() }
    }

    fn is_expensive(&self) -> bool {
        true
    }

    /// Threshold goals are too large to solve exactly early in the game; there
    /// the exact average-optimal move is used, which measured better than
    /// goal-aware rollouts (see docs/SOLVER.md).
    ///
    /// Under a threshold goal many moves tie (the target is already out of
    /// reach, or certain). Ties are broken by exact average-goal values so the
    /// policy still maximises the score it can get.
    fn choose(&self, obs: &Observation, rng: &mut PolicyRng) -> Action {
        if let Some(e) = self.evaluate(obs) {
            let ties = e.near_best();
            if self.goal != Goal::AverageScore
                && ties.len() > 1
                && let Some(avg) = self.evaluate_for(&Goal::AverageScore, obs)
            {
                let tied = Evaluation {
                    source: avg.source,
                    actions: avg.actions.into_iter().filter(|(a, _)| ties.contains(a)).collect(),
                };
                return tied.best();
            }
            return e.best();
        }
        if self.goal != Goal::AverageScore
            && let Some(e) = self.evaluate_for(&Goal::AverageScore, obs)
        {
            return e.best();
        }
        self.fallback.choose(obs, rng)
    }
}
