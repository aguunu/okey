# Exact solver

Code: `src/exact/`. It computes the provably optimal action for any position
and any of the three goals, by backward induction over the finite MDP
described in `RESEARCH.md`.

## Model

A position is `(H, L, s)`: field `H`, live set `L` = field + deck (the deck is
`L \ H`; its order is unknown and uniformly random) and score so far `s`.
Every action strictly shrinks `L` (a discard by 1 card, a play by 3), and
drawing moves cards from deck to field without changing `L`. So the solver
works through live sets by increasing size: a **layer** `m` holds every live set
with `m` cards.

### Values kept per live set `L`

| Symbol | Meaning | Field size | Stored |
|---|---|---|---|
| `V(H)` | value of a decision with field `H` | 5 | no, recomputed per live set |
| `C4(f)` | value right after a discard, before the refill | 4 | yes |
| `C2(h)` | value right after a play, before the refill | 2 | yes |

```
V(H)  = max( max over x in H    of  C4[L - x](H - x),
             max over combos c in H of  score(c) (+) C2[L - c](H - c) )
C4(f) = mean over z in L - f            of  V(f + z)
C2(h) = mean over pairs {x,y} in L - h  of  C4(h + x + y)
```

The last line is the "one card at a time" trick. Drawing 3 cards at once has
the same distribution as drawing them one after another, so the 3-card refill
average (up to C(19,3) = 969 terms) becomes an average over pairs of
already-computed `C4` values.

**Endgames.** Once at most 5 live cards remain, every card is on the field and
only one more combo can be played. Its value is closed form (the best single
combo), so no table is needed. Tables start at layer 6.

### Goals

| Goal | Mode | Value | `(+)` for a play |
|---|---|---|---|
| Highest average score | `Additive` | expected points still to come (1 number) | add the combo score |
| Reach target / chest value | `Levels` | vector over score levels: entry `j` = expected utility of the final score given current score `s0 + 10 j` | shift the level by score/10 |

For the threshold goals the vector runs from the current score up to the cap
(the target, or 400 for chests), so a solve started at a higher score has fewer
levels. Above the cap all levels are equal. Once the cap is reached, the policy
switches to the average goal so it keeps taking points.

### Indexing

Within layer `m`, entry `(L, sub, level)` lives at
`(colex_rank(L) * C(m, j) + colex_rank(sub as positions in L)) * K + level`.
The k-subsets of `{0..n}`, iterated with Gosper's hack, come out in colex
order, so every loop counter is already an index. There is no hashing and no
pointer chasing.

**Per-layer index tables** (`index.rs`). Moving between related subsets
(drop the discarded card, drop a played combo, add a drawn card) depends only
on positions inside `L`, not on which cards they are. So every rank the inner
loops need is precomputed once per layer and stored in small tables (at 19
live cards: about 58k rows of discard/play moves, 58k one-card and 23k
two-card superset ranks, all within L2 cache). The hot loops stream through
these tables instead of running data-dependent bit loops. The only rank still
computed per live set is that of `L` minus a played combo, and only for
triples that are real combos.

### Reachable score levels (threshold goals)

A threshold solve needs one value per score level (up to 41 for 400 from
score 0), but most levels can never occur. A live set `L` inside the root
`L0` can only be reached with the root score plus the points of disjoint
combos made of the cards that left the game (`L0 \ L`). The solver stores only
those levels (`Layout::Sparse`):

- `reachable_levels` computes a bitmask of reachable levels for every set of
  gone cards with one pass over all subsets (each set's lowest card was either
  discarded or part of a combo). Levels at or above the cap merge into one.
  This is a superset of what play can produce, so the result stays exact.
- Blocks get variable sizes: per-layer offsets locate each live set, and
  values are expanded into dense per-level buffers when read, so the move
  logic is shared with the dense layout.
- Memory, reach 400 from score 150 (`okey bench --goal reach --score 150`):

  | live cards | all levels | reachable only | time, 10 cores |
  |---:|---:|---:|---:|
  | 15 | 357 MB | 31 MB | |
  | 16 | 926 MB | 82 MB | 0.1 s |
  | 17 | ~2.3 GB | 265 MB | 0.3 s |
  | 18 | ~5.8 GB | 750-1190 MB (depends on the cards) | 1.0 s |
  | 19 | ~14.5 GB | 2.8 GB | 2.8 s |

  About 8-14x less memory, the same speed, and the threshold goals become
  exact 2 cards earlier for the same budget.
- **Colour symmetry was measured and rejected for this purpose.** Swapping
  colours never changes a value, but mid-game live sets are colour-asymmetric
  (Red 1 gone, Yellow 1 not), so almost no sub-position has a swapped twin in
  the same solve: 1.02-1.11x saving on random 14-17 card sets (5.4x only on
  perfectly colour-balanced sets). It would roughly halve the 45 s full solve,
  which nobody waits for.
- Tests: sparse and dense layouts agree at every reachable level
  (`sparse_levels_match_dense`), and positions reached by real play always
  have their level stored (`real_play_stays_within_reachable_levels`).
  `ExactPolicy` reuses a cached threshold solution only if it stores the
  current level (`Tables::has_level`); editing the score in the GUI to an
  unreachable value triggers a new solve.

### Memory

Only `C4[m-1]` (for discards) and `C2[m-3]` (for plays) are read while layer `m`
is computed, so a full solve can free layers as it goes. An on-demand solve
keeps every layer, so that later positions in the same game are pure lookups.

## Where exact answers come from (`ExactPolicy`)

1. **Opening book** (average goal): the full 24-card solve, stored as 16-bit
   fixed point (0.01 points resolution). It keeps the layers needed to answer
   any position with at least `--book-min-live` live cards (default 19).
2. **On-demand solve** of the current live set, if its tables fit in
   `--budget-mb`. The result is cached per thread and covers the rest of the
   game.
3. Threshold goals only: the exact **average-optimal** move (sources 1-2 for
   the average goal), which measured better than goal-aware rollouts.
4. Otherwise a **rollout** fallback for the same goal.

Under a threshold goal many moves tie once the target is out of reach (or
certain). Ties are broken by the exact average-goal values, so the policy
still maximises the score.

With the default settings the average goal is exact at every decision. The
threshold goals carry about 20-40 score levels, so they become exact only once
the live set is small enough for the budget (see the benchmarks).

## Validation

`src/exact/tests.rs` checks the solver against `reference.rs`, a brute-force
expectimax written directly from the game rules with explicit single-card
chance nodes and no shared tricks:

- every action value matches to 1e-4, for all three goals, on random positions
  with 5-11 live cards;
- a solution answers later positions inside its live set correctly (smaller
  live sets, higher scores);
- deck-empty endgames, including finished games;
- 16-bit tables stay within 0.05 points of f32;
- parallel solves that free layers give results identical to sequential ones.

**Optimisations did not change results.** The pre-optimisation code (snapshot
before round 1) and the current code were run on the same 400 random
positions (6-16 live cards) for each goal, 7,020 action values in all:

| goal | max abs difference | positions whose best move changed |
|---|---:|---:|
| average (expected score, points) | 7.6e-5 | 0 / 400 |
| reach 400 (probability) | 1e-6 | 0 / 400 |
| chest (expected value) | 2e-6 | 0 / 400 |

The differences come from f32 accumulation. The full solve still gives
exactly 328.64.

## Full solve

`okey solve` (average goal, all 24 cards, 16-bit tables, 10 threads):

| | |
|---|---|
| **Optimal expected score** | **328.64** |
| Wall time | **45 s** (354 s CPU); 204 s before the optimisations below |
| Peak memory footprint | 10-14 GB depending on the run (macOS compresses part of it) |
| Heaviest layers | 13-16 live cards |
| Book file | `data/book-average.bin`, 1.6 GB (`--book-min-live 19`), loads in 0.2 s |

Check: the exact policy, simulated on 2000 seeded games, averaged
**328.69 +- 1.12**, which agrees with the computed 328.64.

## On-demand solve cost (Apple M5)

Average goal, one core (what the simulator does: one game per core):

| live cards | deck | tables | time |
|---:|---:|---:|---:|
| 16 | 11 | 36 MB | 0.11 s |
| 17 | 12 | 91 MB | 0.28 s |
| 18 | 13 | 229 MB | 0.75 s |
| 19 | 14 | 569 MB | 1.95 s |

All 10 cores (`okey bench --parallel`): 20 cards 0.81 s (1.4 GB), 21 cards
2.12 s (3.4 GB).

Reach-400 goal starting at score 150 (26 levels), one core:

| live cards | deck | tables | time |
|---:|---:|---:|---:|
| 14 | 9 | 135 MB | 0.08 s |
| 15 | 10 | 357 MB | 0.23 s |
| 16 | 11 | 926 MB | 0.62 s |

Each extra live card costs about 2.5x in time and memory.

## Performance optimisations

Every candidate was benchmarked on its own and kept only if it paid off.
Tools:

- `okey bench`, `okey solve --no-save`: user-facing timings.
- `cargo run --release --features phase-timing --example profile_solve -- <live> <reps> [reach]`:
  solves through the library (the path `ExactPolicy` uses) and splits the time
  into the three phases (decision values V, 1-card averages C4, 3-card
  averages C2).
- `cargo run --release --example decision_times -- <book> <games> <MB> [parallel]`:
  per-decision latency over real games.

### Round 1

`okey bench` (best of 2 runs):

| Step | avg 1-core, 19 cards | reach 1-core, 16 cards | avg 10-core, 21 cards | full solve | Kept |
|---|---:|---:|---:|---:|---|
| Baseline | 8.84 s | 1.08 s | 10.95 s | 204 s | |
| 1. Mode-sized stack buffers (1 value for the average goal instead of 64) | 8.97 s | 1.10 s | 11.38 s | n/a | yes (see below) |
| 2. Per-layer index tables (no rank bit loops in the hot path) | **3.90 s** | 0.98 s | **4.74 s** | **95 s** | **yes** |
| 3. Uninitialised table allocation (skip zero-fill) | 3.92 s | 0.96 s | 4.58 s | 95 s | no |

- **Index tables: 2.3x.** The reach goal gains only about 10%: its time goes
  into the per-level vector loops, not index arithmetic.
- **Stack buffers: no effect in `okey bench`, 1.85x in the policy.** The same
  generic solver is compiled once per crate. In the library's copy, which
  `ExactPolicy`, `analyze` and `simulate` use, copying a value out of the
  previous layer had a length known only at run time, so the compiler emitted
  a `memcpy` call per action (about 20% of samples). Fixing the length at
  compile time for the average goal took the policy's 18-card solve from
  2.96 s to 1.63 s. Lesson: benchmark the path users actually hit.
- **Skipping zero-fill: no time effect.** Large zeroed allocations are already
  lazy (`calloc` / first-touch page faults). Not worth the `unsafe`.

### Round 2

After round 1 the phase split was: average goal V 84% / C4 8% / C2 6%; reach
goal V 56% / C4 25% / C2 17%. Each step below is measured through the library
(`profile_solve`, the 18-card average solve and 16-card reach solve):

| Step | avg 18 cards | reach 16 cards | Kept |
|---|---:|---:|---|
| Start of round 2 | 1.43 s | 1.02 s | |
| A. Per-live-set play table: combo score, child rank and rest mask indexed by the triple's position rank (no 3D score lookup, no rank loop per play) | 0.94 s | 0.93 s | yes |
| B. Precomputed child block offsets (no multiply per action) | 0.92 s | 0.92 s | yes |
| C. Branch-free plays for the average goal (non-combos read a dummy cell and are masked to -inf) | **0.74 s** | 0.92 s | yes |
| D. f32 instead of f64 accumulators in the averages | 0.73 s | 0.80 s | yes |
| E. Fused max straight from the previous layer for vector goals, clamp-free shifted max | 0.76 s | **0.68 s** | yes, compiled only for vector goals |
| 16-bit cells for on-demand solves | +4% slower | n/a | no |

- **C works because the branch was unpredictable:** about 1 in 12 triples is a
  combo, scattered at random. Ten cheap L1 loads beat roughly one mispredict
  per field.
- **E first cost the average goal 18%** without touching its code path: the
  extra block made the scalar instantiation bigger and changed its codegen.
  Compiling it only for vector goals (`!M::SCALAR`) kept both gains.
- **16-bit cells were slower:** the hot loop is bound by compute and latency,
  not bandwidth, so halving the bytes did not help and the conversion cost
  showed.
- Phase split afterwards: average goal V 66-71% (about 5 ns per field),
  C4 13-16%, C2 10-12%; reach goal V 44%, C4 30%, C2 23%.

### Combined effect

| | Start | After round 1 | After round 2 |
|---|---:|---:|---:|
| Full solve | 204 s | 95 s | **45 s** |
| `okey bench`, avg 1-core, 19 cards | 8.84 s | 3.90 s | **1.95 s** |
| `okey bench`, reach 1-core, 16 cards | 1.08 s | 0.97 s | **0.62 s** |
| Simulation, exact policy (s per game, 10 cores) | 0.63 | 0.37 | **0.096** |
| Worst decision, 1 core | n/a | 1.89 s | **0.78 s** |
| Worst decision, `analyze` (parallel solve) | n/a | 2.98 s | **0.13 s** |

Simulated results are unchanged within noise. f32 accumulation can flip an
exact near-tie between two moves, so individual games may differ.

### Remaining ideas (not done)

- C2 through an intermediate 3-card average (C3): about 20% fewer operations
  in that phase, so roughly 3-5% overall.
- Explicit SIMD: the average goal's hot loops are scattered loads (NEON cannot
  gather); the reach goal's loops are contiguous and auto-vectorise.
- Colour symmetry: up to 6x less memory and time. The main remaining lever,
  mostly to make the threshold goals exact earlier.

## Decision latency

Time per decision for the exact policy with the book and the default 256 MB
budget, over 40 full games per goal
(`cargo run --release --example decision_times -- data/book-average.bin 40 256 [parallel]`):

| goal | mean (1 core) | worst (1 core) | mean (all cores) | worst (all cores) |
|---|---:|---:|---:|---:|
| Highest average score | 41 ms | 0.78 s | 7 ms | 0.13 s |
| Highest chance of reaching 400 | 45 ms | 0.78 s | 8 ms | 0.14 s |
| Highest expected chest value | 45 ms | 0.78 s | 8 ms | 0.13 s |

- **Most decisions are microsecond lookups.** Book positions (>= 19 live cards)
  and every position after a game's first solve are pure table reads. Loading
  the book takes 0.2 s once per process.
- **The worst case is the same for every goal:** one average-goal solve at
  the first position below the book (18 live cards), once per game. The
  threshold goals use it too, as their early-game move and as their
  tie-breaker.
- `analyze` solves on all cores (`ExactPolicy::parallel_solve`); `simulate`
  uses one core per game instead.

## Results

All rows use 2000 games on seed 1 (the same decks as the baselines),
`--book data/book-average.bin --budget-mb 512`. Chest values are the
placeholders bronze=1, silver=3, gold=10.

| policy | goal | mean score | P(>=300) | P(>=400) | E[chest] |
|---|---|---:|---:|---:|---:|
| exact | average | **328.7 +- 1.1** | 74.55% | 10.05% | 3.19 |
| exact | reach 400 | 327.5 +- 1.1 | 73.90% | 11.45% +- 0.71 | 3.28 |
| exact, reachable levels only (512 MB budget) | reach 400 | 326.6 +- 1.1 | 72.75% | **12.25% +- 0.73** | |
| exact | chest | 326.4 +- 1.1 | **76.85%** | 11.25% | **3.32 +- 0.06** |
| rollout-256 (best baseline) | each goal | 303-314 | 53-68% | 6.4-8.4% | 2.95 |
| greedy | n/a | 261.6 | 25.64% | 1.49% | 1.62 |

- **Average goal: optimal.** Exact at every decision (book for >= 19 live
  cards, an on-demand solve below that). It beats the best baseline by
  about 15 points and the greedy heuristic by 67.
- **Storing only reachable score levels** lets the reach goal be solved
  exactly from earlier in the game within the same memory, which raised the
  Gold rate from 11.45% to 12.25% on the same 2000 decks.
- **Each goal wins its own metric**, as it should. Aiming for 400 raises the
  Gold rate by about 14% relative (10.05% -> 11.45%) at a cost of about
  1 point of average. The chest goal trades toward the Silver tier instead.
- **Tie-breaking matters for threshold goals.** Once 400 is out of reach (or
  certain), every move ties. Before the average-score tie-break the reach
  policy fell to a 261.8 mean with the same 11.45% Gold rate; after it,
  327.5.
- **Fallback choice.** Before the threshold goal fits the budget (above about
  15-16 live cards), the exact average-optimal move beat goal-aware rollouts:
  the average-optimal policy alone already reaches 400 more often (10.05%)
  than rollout-256 aimed at 400 (8.43%).
- Throughput (measured before the index tables): about 0.6-0.75 s of wall
  time per game on 10 cores (0.37 s after, average goal), dominated
  by the one on-demand solve per game.

### Limits

- Threshold goals are exact only for the last stretch of the game. Early on
  they use the average-optimal move, so 11.45% is a lower bound on the
  optimal Gold rate, not the optimum itself.
- The full solve stores 16-bit values (0.01 resolution, worst-case error
  about 0.2 points along a line of play). Moves within that margin of each
  other may be ordered arbitrarily; on-demand solves are exact f32.
- Everything still rests on the rule assumptions in `RULES.md`.
