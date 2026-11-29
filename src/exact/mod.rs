//! Exact solver. See `docs/SOLVER.md` for the algorithm and its validation.

pub mod book;
pub mod comb;
pub mod index;
pub mod mode;
pub mod policy;
pub mod reference;
pub mod solver;
pub mod universe;

#[cfg(test)]
mod tests;

pub use policy::{Evaluation, ExactPolicy, Source};
