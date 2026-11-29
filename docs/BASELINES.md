# Baselines

Reference points the exact solver has to beat. All numbers come from seed 1
(the same deck orders for every policy), on 2026-11-28.

## Policies

| Name | Goal-aware | Rule |
|---|---|---|
| `random` | no | Uniformly random legal action. A floor and sanity check. |
| `greedy` | no | Play the best combo on the field as soon as one exists, else discard the least useful card. |
| `patient-N` | no | Play a combo only if it is worth >= N (anything once the deck is empty), else discard the least useful card. |
| `rollout[-K]` | **yes** | For each legal action, sample K orderings of the remaining deck, finish the game with `greedy`, and pick the action with the best mean utility for the goal (ties go to the higher mean score). All actions are scored on the same orderings. |

"Least useful card" (`policy::card_potential`): for each combo that contains the
card and can still be completed (its other cards are on the field or in the
deck), add `score x w`. Here `w` = 1, 3 or 9 depending on whether 1, 2 or 3 of
the combo's cards are already on the field. Discard the card with the lowest
total.

## Results

### Goal: highest average score

`okey simulate --goal average --policies greedy,patient-50,rollout-64,rollout-256 --games 1000000 --expensive-games 20000`

| policy | games | mean score | P(>=300) | P(>=400) | plays | discards |
|---|---:|---:|---:|---:|---:|---:|
| rollout-256 | 20000 | 313.8 ± 0.4 | 62.69% | 6.37% | 4.87 | 7.91 |
| rollout-64 | 20000 | 310.0 ± 0.4 | 59.66% | 5.92% | 4.81 | 8.09 |
| patient-50 | 1000000 | 264.2 ± 0.1 | 30.51% | 2.29% | 4.12 | 9.03 |
| greedy | 1000000 | 261.6 ± 0.1 | 25.64% | 1.49% | 5.02 | 5.94 |

All heuristics (`okey simulate`, 200k games each): patient-50 264.2,
patient-60 263.1, greedy 261.7, patient-40 258.3, patient-70 255.2,
random 73.1.

### Goal: highest chance of reaching 400

`okey simulate --goal reach ...` (same policies and game counts)

| policy | P(>=400) | mean score | P(>=300) |
|---|---:|---:|---:|
| rollout-256 | 8.43% ± 0.20 | 303.4 | 52.95% |
| rollout-64 | 6.46% ± 0.17 | 301.6 | 52.19% |
| patient-50 | 2.29% ± 0.01 | 264.2 | 30.51% |
| greedy | 1.49% ± 0.01 | 261.6 | 25.64% |

### Goal: highest expected chest value (bronze=1, silver=3, gold=10)

`okey simulate --goal chest ...` (same policies and game counts)

| policy | E[chest value] | mean score | P(>=300) | P(>=400) |
|---|---:|---:|---:|---:|
| rollout-256 | 2.95 ± 0.02 | 308.8 | 68.36% | 8.38% |
| rollout-64 | 2.72 ± 0.02 | 302.0 | 63.02% | 6.60% |
| patient-50 | 1.77 | 264.2 | 30.51% | 2.29% |
| greedy | 1.62 | 261.6 | 25.64% | 1.49% |

## Comparison with the exact solver

The exact policy (`docs/SOLVER.md`) gets an optimal **328.64** average,
**11.45%** P(>=400) under the reach goal, and an expected chest value of
**3.32** under the chest goal. The best baseline, rollout-256, gets 313.8 /
8.43% / 2.95.

## Takeaways

- **Lookahead matters a lot.** One step of Monte Carlo lookahead adds about
  50 points over the best fixed heuristic and roughly triples P(>=400).
- **The goal changes play.** Aiming for 400 lifts the Gold rate from 6.4% to
  8.4% (rollout-256) and costs about 10 points of average. The chest goal
  trades the same way toward the 300 tier (P(>=300) 62.7% -> 68.4%).
- **Gold is hard.** Even the best baseline reaches 400 in fewer than 1 in 10
  games. How close the optimal policy gets is the main open question for the
  exact solver.
- Fixed thresholds barely help (`patient-50` vs `greedy`: +2.6). The value of
  waiting depends on which cards are still in the deck, which only search
  captures.
- More rollouts still help (64 -> 256: +3.8 average, +2 points of Gold %), so
  the baselines are not yet at their limit. The exact solver is the real
  benchmark.
