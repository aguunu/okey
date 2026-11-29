# Architecture

```
src/
  card.rs    Card, Color, Mask (24-bit set), parsing/formatting
  combo.rs   the 170 valid combos, score table, per-card combo lists
  game.rs    Game state machine, Action, Observation, legality checks
  goal.rs    Goal (average / reach target / chest value) and Chest tiers
  policy.rs  Policy trait, baseline policies, PolicyConfig + factory
  sim.rs     parallel Monte Carlo evaluation and statistics
  lib.rs     module root
  main.rs    `okey` CLI (simulate, trace, combos, solve, analyze, bench)
  exact/
    comb.rs      binomials, colex rank/unrank, Gosper iteration
    index.rs     per-layer rank tables used by the hot loops
    universe.rs  relabels a live set to dense local indices, triple-score table
    mode.rs      Additive / Levels value modes, f32 / Q16 storage cells
    solver.rs    layered backward induction + action-value queries
    book.rs      save/load of solver tables (the opening book)
    policy.rs    ExactPolicy (book -> on-demand solve -> fallbacks)
    reference.rs brute-force expectimax used to validate the solver
    tests.rs     solver-vs-reference tests
```

The exact solver is described in detail in `SOLVER.md`.

The repository is a Cargo workspace: the root crate `okey` (library + CLI)
and `gui/` (`okey-gui`, the gpui desktop advisor, see `GUI.md`). The GUI
depends on the library only, so gpui's large dependency tree never touches
the core crate.

## Core representations

- **Card**: index `color * 8 + (number - 1)` in `0..24`.
- **Mask** (`u32`): a set of cards, one bit per card. A combo is playable iff
  `combo.mask & field == combo.mask`.
- **Combos** are built once (`OnceLock`) and sorted by score, highest first,
  so the first playable combo is the best immediate play. `combo::containing`
  gives the combos that include a given card (used by the heuristics).
- **Observation** `{ hand, deck, score }`: everything a player may know.
  `deck` is a set (no order). Policies only ever see this, which keeps them
  honest: no peeking at the draw order.
- **Game** holds the actual draw order (`Vec<Card>`, next card last) and
  enforces the rules in `apply`. `Game::from_parts` starts from any position,
  which rollouts use and which the advisor will use later.

## Goals

`Goal::utility(final_score) -> f64`. All evaluation and goal-aware decisions
maximise the expected utility, so a new goal only needs a new utility function.

## Policies

`trait Policy: Sync { fn choose(&self, &Observation, &mut SmallRng) -> Action }`.
Implementations: `RandomPolicy`, `GreedyPolicy`, `PatientPolicy { min_score }`,
`RolloutPolicy { rollouts, goal }` and `exact::ExactPolicy`. Create them by name
with `policy::by_name(name, &PolicyConfig)`. The config carries the goal,
the rollout count, the optional opening book and the on-demand solve budget.

`ExactPolicy` caches its on-demand solutions in a thread-local (one per goal
key). The simulator runs one game per thread and every later position of a
game lies inside the first solved live set, so each game needs at most one
solve per goal key.

## Simulation and reproducibility

- `sim::simulate` runs games in parallel with rayon.
- Game `i` of seed `s` uses deck seed `splitmix(s, 2i)` and policy seed
  `splitmix(s, 2i+1)`. Every policy faces **the same decks** (common random
  numbers), so the comparison reflects decisions, not luck. Results are
  reproducible for a given seed and binary.
- `Stats` reports mean, std, standard errors, P(>=300), P(>=400), the goal
  metric, play/discard counts, and a 10-point histogram.

## Testing

`cargo test --release` (39 tests, about 1 s) covers: card parsing, the combo
count (170) and the wiki score table, rule enforcement, every card ending up
played, discarded or left on the field, policy legality, reproducibility,
consistency of the stats, and the exact solver against brute force (see
`SOLVER.md`).
