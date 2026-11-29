//! How values are represented for each goal, and how values are stored.
//!
//! - `Additive` (average-score goal): one number per state, the expected
//!   points still to come. A play adds its score.
//! - `Levels` (reach-target / chest goals): a vector indexed by score level
//!   `j`, meaning "score so far = s0 + 10 j" (the last level means "at or
//!   above the cap"). Entry `j` is the expected utility of the final score
//!   from there. A play shifts the level by score / 10.

use crate::goal::{GOLD_THRESHOLD, Goal};

/// Upper bound on the number of score levels (keeps per-state buffers on the stack).
pub const MAX_K: usize = 64;

/// Fixed-size scratch buffer for one state's values (see `Mode::Buf32`).
pub trait Buf<E: Copy>: Copy + AsRef<[E]> + AsMut<[E]> {
    fn filled(v: E) -> Self;
}

impl<E: Copy, const N: usize> Buf<E> for [E; N] {
    #[inline(always)]
    fn filled(v: E) -> Self {
        [v; N]
    }
}

pub trait Mode: Sync + Send {
    /// Stack buffers big enough for `k()` values. `Additive` uses 1-element
    /// buffers so its hot loops never touch 64-element arrays.
    type Buf32: Buf<f32>;

    /// One value per state, and a play adds its score (`Additive`). Enables a
    /// branch-free hot path in the solver.
    const SCALAR: bool = false;

    fn k(&self) -> usize;

    /// `out = max(out, value of playing a combo worth score into an afterstate valued child)`.
    fn play(&self, child: &[f32], score: u32, out: &mut [f32]);

    /// Same as `play`, reading the afterstate straight from table cells.
    fn play_cells<T: Cell>(&self, child: &[T], score: u32, out: &mut [f32]);

    /// Value of an endgame position (deck empty) whose best combo scores `best` (0 if none).
    /// With at most 5 cards left only one combo can still be played.
    fn endgame(&self, best: u32, out: &mut [f32]);
}

pub struct Additive;

impl Mode for Additive {
    type Buf32 = [f32; 1];
    const SCALAR: bool = true;

    #[inline(always)]
    fn k(&self) -> usize {
        1
    }

    #[inline(always)]
    fn play(&self, child: &[f32], score: u32, out: &mut [f32]) {
        out[0] = out[0].max(child[0] + score as f32);
    }

    #[inline(always)]
    fn play_cells<T: Cell>(&self, child: &[T], score: u32, out: &mut [f32]) {
        out[0] = out[0].max(child[0].get() + score as f32);
    }

    #[inline(always)]
    fn endgame(&self, best: u32, out: &mut [f32]) {
        out[0] = best as f32;
    }
}

pub struct Levels {
    /// `utils[j]` = utility of finishing at level j.
    pub utils: Vec<f32>,
    /// Score at level 0.
    pub base: u32,
}

impl Levels {
    /// Levels for a goal that only cares about reaching `cap`-ish thresholds,
    /// starting from the current score `base` (a multiple of 10).
    /// Returns `None` when the cap is already reached (every level would be equal).
    pub fn new(goal: &Goal, base: u32) -> Option<Levels> {
        let cap = level_cap(goal)?;
        if base >= cap {
            return None;
        }
        let top = (cap - base).div_ceil(10) as usize;
        assert!(top < MAX_K, "too many score levels ({}) for target {cap}", top + 1);
        let utils = (0..=top).map(|j| goal.utility(base + 10 * j as u32) as f32).collect();
        Some(Levels { utils, base })
    }

    pub fn level_of(&self, score: u32) -> usize {
        (((score.saturating_sub(self.base)) / 10) as usize).min(self.utils.len() - 1)
    }
}

/// Score above which the goal's utility no longer changes, or `None` for the
/// average goal (which uses `Additive`).
pub fn level_cap(goal: &Goal) -> Option<u32> {
    match goal {
        Goal::AverageScore => None,
        Goal::ReachTarget { target } => Some(*target),
        Goal::ChestValue(_) => Some(GOLD_THRESHOLD),
    }
}

impl Mode for Levels {
    type Buf32 = [f32; MAX_K];

    #[inline(always)]
    fn k(&self) -> usize {
        self.utils.len()
    }

    #[inline(always)]
    fn play(&self, child: &[f32], score: u32, out: &mut [f32]) {
        let k = self.utils.len();
        let shift = (score / 10) as usize;
        for (j, o) in out.iter_mut().enumerate().take(k) {
            *o = o.max(child[(j + shift).min(k - 1)]);
        }
    }

    /// Split at the cap so both loops are clamp-free and vectorise.
    #[inline(always)]
    fn play_cells<T: Cell>(&self, child: &[T], score: u32, out: &mut [f32]) {
        let k = self.utils.len();
        let shift = ((score / 10) as usize).min(k - 1);
        let n = k - shift;
        for (o, c) in out[..n].iter_mut().zip(&child[shift..k]) {
            *o = o.max(c.get());
        }
        let top = child[k - 1].get();
        for o in &mut out[n..k] {
            *o = o.max(top);
        }
    }

    #[inline(always)]
    fn endgame(&self, best: u32, out: &mut [f32]) {
        let k = self.utils.len();
        let shift = (best / 10) as usize;
        for (j, o) in out.iter_mut().enumerate().take(k) {
            *o = self.utils[(j + shift).min(k - 1)];
        }
    }
}

/// Storage format of table entries.
pub trait Cell: Copy + Default + Send + Sync + 'static {
    const TAG: u8;
    fn get(self) -> f32;
    fn put(v: f32) -> Self;
}

impl Cell for f32 {
    const TAG: u8 = 1;
    #[inline(always)]
    fn get(self) -> f32 {
        self
    }
    #[inline(always)]
    fn put(v: f32) -> Self {
        v
    }
}

/// Fixed point with 0.01 resolution, range 0..655.35. Only for `Additive`
/// values (expected points), where it halves memory for the full solve.
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Q16(pub u16);

impl Cell for Q16 {
    const TAG: u8 = 2;
    #[inline(always)]
    fn get(self) -> f32 {
        self.0 as f32 * 0.01
    }
    #[inline(always)]
    fn put(v: f32) -> Self {
        Q16((v * 100.0).round().clamp(0.0, u16::MAX as f32) as u16)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::goal::ChestValues;

    #[test]
    fn levels_for_reach() {
        let l = Levels::new(&Goal::ReachTarget { target: 400 }, 320).unwrap();
        assert_eq!(l.utils, vec![0.0; 8].into_iter().chain([1.0]).collect::<Vec<_>>());
        assert_eq!(l.level_of(320), 0);
        assert_eq!(l.level_of(390), 7);
        assert_eq!(l.level_of(470), 8);
        assert!(Levels::new(&Goal::ReachTarget { target: 400 }, 400).is_none());
        assert!(Levels::new(&Goal::AverageScore, 0).is_none());
    }

    #[test]
    fn levels_for_chest() {
        let goal = Goal::ChestValue(ChestValues { bronze: 1.0, silver: 2.0, gold: 5.0 });
        let l = Levels::new(&goal, 280).unwrap();
        assert_eq!(l.utils, vec![1.0, 1.0, 2.0, 2.0, 2.0, 2.0, 2.0, 2.0, 2.0, 2.0, 2.0, 2.0, 5.0]);
    }

    #[test]
    fn level_play_shifts() {
        let l = Levels { utils: vec![0.0, 0.0, 1.0], base: 0 };
        let child = [0.1, 0.5, 1.0];
        let mut out = [0.0; 3];
        l.play(&child, 10, &mut out);
        assert_eq!(out, [0.5, 1.0, 1.0]);
    }

    #[test]
    fn q16_roundtrip() {
        for v in [0.0, 0.004, 123.456, 560.0] {
            assert!((Q16::put(v).get() - v).abs() <= 0.005 + 1e-4);
        }
    }
}
