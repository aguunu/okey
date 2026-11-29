# Research: how to find the optimal action

## Problem class

Okey is a **finite-horizon Markov decision process (MDP)** with one player:

- **Full information about the state.** All cards are unique, so the remaining
  deck is exactly "24 minus everything seen". The only unknown is the draw order.
- **Randomness** comes only from refills: 1 card after a discard, 3 after a play.
- **Every move removes 1 or 3 cards for good**, so the game always ends.

There is no opponent and nothing is hidden beyond the draw order, so methods
built for hidden information (poker-style CFR, ISMCTS) are not needed.

## Objectives

Every goal is a utility of the final score, and the player maximises its
expectation:

| Goal | Utility u(score) | Extra state needed by an exact solver |
|---|---|---|
| Highest average score | score | none |
| Highest chance of reaching 400 | 1 if score >= 400 else 0 | points still needed (0..400 in steps of 10, so 41 values) |
| Highest expected chest value | value of the chest earned | points still needed to reach the next tier |

The best move depends on the goal. When going for Gold, the solver accepts more
variance and gives up average score. See `BASELINES.md` for measured results.

## State of the art for this kind of problem

For MDPs small enough to enumerate, **exact dynamic programming** (backward
induction / value iteration / memoised expectimax) is the state of the art: it
gives the provably optimal policy and exact probabilities. Games of the same
type have been solved this way: solitaire Yahtzee (Verhoeff; Glenn, 2006), Can't
Stop (Glenn et al.) and Blackjack basic strategy.

| Approach | Fit | Notes |
|---|---|---|
| Exact DP / expectimax | Best | Optimal, nothing can beat it. The target of this project. |
| MCTS | OK | Standard when the tree is too big. Near-optimal but noisy. |
| Reinforcement learning (DQN/PPO/AlphaZero) | Overkill | Learns an approximation of what DP computes exactly. For games like 2048 or Go. |
| OR-Tools (CP-SAT/MIP) | Wrong tool | Deterministic optimisation. Cannot express "decide, observe the next card, decide again". Useful only for a hindsight upper bound when the deck order is known. |
| Genetic algorithms | Weak | Black-box search for policy parameters with no guarantee. At most for tuning heuristic weights. |
| Determinised solving (solve sampled deck orders as if known) | Biased | Overrates waiting, because each sample "knows" the card will come. |

## State space and cost of an exact solve

- A state is `(field, deck)` as two disjoint 24-bit masks. The score is not
  part of the state for the average-score goal.
- Count: each card is on the field, in the deck, or gone, with 5 field cards, so
  about C(24,5) * 2^19 = 2.2e10. Colour-swapped states have the same value, so
  merging them divides this by up to 6: about **3.7e9**.
- Naive cost: about 15 actions per state, and averaging over C(19,3) = 969 3-card
  refills puts it at 1e13-1e14 lookups.
- **Trick 1, one card at a time.** Drawing 3 cards together has the same
  distribution as drawing them one after another. Adding intermediate chance
  nodes for field sizes 2, 3 and 4 cuts each refill to at most 3 x 19 = 57 lookups.
- **Trick 2, values after the move (before the draw).** Different actions often
  leave the same partial field. Compute its value once and share it.
- Together these bring the total to about **1e11 simple operations**: minutes to
  hours of multi-core CPU in Rust, with 7-15 GB of value tables (f16/f32).
  A full offline table for the average-score goal looks feasible.
- The threshold goals multiply the state count by about 41, too much to store
  for the whole game. Plan: use the precomputed average-score table early on,
  and solve the threshold goal exactly on demand once the deck is down to about
  10-12 cards. Monte Carlo rollouts with a strong base policy cover the gap.

## GPU

The DP can be split into layers by the number of cards still in play (field
plus deck strictly decreases), and every state within a layer is independent,
which suits a GPU. With the two tricks above a CPU is probably enough. GPUs pay
off for large Monte Carlo evaluations or if the threshold goals are ever solved
for the whole game.

## Roadmap

1. **Done:** simulator, baseline policies, goal selection, evaluation harness.
2. **Done:** exact solver, checked against brute force on small decks.
3. **Done:** full-game exact solve for the average-score goal: optimal
   expected score **328.64**, 45 s (after two optimisation rounds), 1.6 GB opening book. Colour merging
   turned out unnecessary; 16-bit fixed-point tables were enough to fit in
   16 GB of RAM.
4. **Done:** on-demand exact solver for the threshold goals in the late game,
   using the exact average-optimal move earlier. Details and results in `SOLVER.md`.
5. Hindsight upper bound (best score with the deck order known) to measure how
   much of a result is luck.
6. Advisor CLI: the user enters the field cards and gets every action ranked by
   the selected goal. A first version exists as `okey analyze`; next is an
   interactive mode that tracks the gone cards automatically.
7. **Done (partly):** threshold goals store only reachable score levels
   (8-14x less memory), so they are exact from 18 cards in play instead of 16.
   Colour symmetry was measured at only 1.02-1.11x for mid-game positions and
   not implemented. Exact threshold values for the opening (19-24 cards) would
   still need hundreds of GB. It stays advisory (no game automation or memory
   reading, which would likely break Gameforge's terms of service).
