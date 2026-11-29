# okey

Simulator, baseline strategies and an exact optimal solver for the
[Metin2 Okey card game](https://en-wiki.metin2.gameforge.com/index.php/Okey_Card_Game).

## The game

<p align="center">
  <img src="https://en-wiki.metin2.gameforge.com/images/b/b5/Okey_Card_Game_Event_Summer_UI.png" alt="Okey Card Game window in Metin2 (summer edition)">
  <br>
  <sub>The in-game Okey window. Image: <a href="https://en-wiki.metin2.gameforge.com/index.php/Okey_Card_Game">Metin2 wiki</a>.</sub>
</p>

Okey is a single-player card game from a recurring Metin2 event. A game costs
30,000 Yang and one Okey Card Set, and uses a deck of 24 cards: numbers 1-8 in
red, yellow and blue.

Clicking the deck deals 5 cards onto the table. Each turn you either:

- **play** 3 table cards that form a combination, scoring its points, or
- **discard** one table card (right-click) when nothing useful is there.

The table refills from the deck, and the game ends when all 24 cards are used.

| Combination | Example | Points |
|---|---|---|
| Same number, three colours | R4 Y4 B4 | 20 (1s) to 90 (8s) |
| Run, one colour | Y3 Y4 Y5 | 50 (1-2-3) to 100 (6-7-8) |
| Run, mixed colours | B3 Y4 Y5 | 10 (1-2-3) to 60 (6-7-8) |

The final score picks the reward chest: Bronze below 300, Silver from 300,
Gold from 400. Every decision is a trade-off: take the points on the table now,
or discard and wait for a better combination that may never come.
[docs/RULES.md](docs/RULES.md) has the full rules as modelled.

## Optimal play

There is no single best move: it depends on what you are playing for. The
solver has three goals, and for each one it computes the exact optimal policy
over every possible deck order.

| Goal | Flag | Maximises |
|---|---|---|
| Highest average score | `--goal average` (default) | E[score] |
| Highest chance of reaching 400 | `--goal reach [--target 400]` | P(score >= target) |
| Highest expected chest value | `--goal chest --bronze B --silver S --gold G` | E[value of chest earned] |

**Average score.** Every point counts the same, so this goal maximises the
mean final score over many games. Use it when you care about long-run
results or highscores rather than a specific chest. It reaches the best
possible average, 328.6 points.

**Reach a target.** Only crossing the line matters: 399 is worth the same as
0, and 400 the same as 500. It maximises the probability of finishing at or
above `--target` (400 by default, the Gold chest). It accepts a slightly lower
average for more Gold chests: 12.3% instead of 10.1%.

**Chest value.** Each chest is worth what you say it is: pass the value of a
Bronze, Silver and Gold chest (in Yang, or any unit, as only the ratios
matter). It maximises the expected value of the chest you earn, so it weighs
the safe Silver against the riskier Gold using your prices. With values
1 / 3 / 10 it gets Silver or better in 76.9% of games.

## Quick start

```sh
cargo build --release
./target/release/okey combos                 # scoring table
./target/release/okey simulate               # compare all baselines (average goal)
./target/release/okey simulate --goal reach --histogram
./target/release/okey simulate --goal chest --bronze 1 --silver 4 --gold 20
./target/release/okey trace --policy rollout --goal reach --game 3
cargo test --release --workspace

# Exact solver
./target/release/okey solve                  # full solve, ~45 s, ~11-14 GB peak, writes data/book-average.bin (1.6 GB)
./target/release/okey analyze --field "Y2 Y3 B3 Y4 Y5" --book data/book-average.bin
./target/release/okey analyze --field "Y6 B6 B7 Y8 B8" --gone "R2 R4 R5 R6 R7 R8 Y1 Y2 Y3 Y4 Y5 B1 B2 B3 B5" \
    --score 220 --goal reach
./target/release/okey simulate --policies exact --book data/book-average.bin --goal reach --expensive-games 2000
```

`analyze` lists every legal action with its exact value for the goal (expected
final score, P(reach target) or expected chest value), best first.

### Desktop advisor (GUI)

```sh
cargo run --release -p okey-gui
```

Left-click cards to put them on the table, right-click to mark them used (undo any
mistake with ⌘Z or the history panel), set the
goal, and the best move is laid out on a game-like table with every alternative drawn as cards. "I made this move"
records it, so you only enter the newly drawn cards. Built with gpui; see
[docs/GUI.md](docs/GUI.md).

### `simulate` options

| Option | Default | Meaning |
|---|---|---|
| `--policies` | random,greedy,patient-40..70,rollout | Comma-separated: `random`, `greedy`, `patient-<N>`, `rollout`, `rollout-<N>`, `exact` |
| `--games` | 200000 | Games per cheap policy |
| `--expensive-games` | 5000 | Games per rollout / exact policy |
| `--rollouts` | 64 | Deck orderings sampled per action for `rollout` |
| `--book` | none | Opening book for `exact` (from `okey solve`) |
| `--budget-mb` | 256 | Memory for one on-demand exact solve (each thread may hold one) |
| `--seed` | 1 | Same seed = same decks for every policy |
| `--histogram` | off | Print the score distribution |

The output is a Markdown table sorted by the selected goal's metric.

## Current results (seed 1)

**Optimal expected score: 328.64** (full exact solve).

| policy | mean score | P(>=300) | P(>=400) | E[chest] (1/3/10) |
|---|---:|---:|---:|---:|
| exact, goal average | **328.7** | 74.6% | 10.1% | 3.19 |
| exact, goal reach 400 | 326.6 | 72.8% | **12.3%** | n/a |
| exact, goal chest | 326.4 | **76.9%** | 11.3% | **3.32** |
| rollout-256 (goal: average) | 313.8 | 62.7% | 6.4% | n/a |
| rollout-256 (goal: reach 400) | 303.4 | 53.0% | 8.4% | n/a |
| patient-50 | 264.2 | 30.5% | 2.3% | 1.77 |
| greedy | 261.6 | 25.6% | 1.5% | 1.62 |
| random | 73.1 | 0.0% | 0.0% | n/a |

Details in [docs/SOLVER.md](docs/SOLVER.md) and [docs/BASELINES.md](docs/BASELINES.md).

## Documentation

- [docs/RULES.md](docs/RULES.md): rules as modelled, assumptions, open questions
- [docs/RESEARCH.md](docs/RESEARCH.md): problem class, state of the art, solver plan, roadmap
- [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md): code layout and design decisions
- [docs/BASELINES.md](docs/BASELINES.md): baseline policies and measured results
- [docs/SOLVER.md](docs/SOLVER.md): exact solver: algorithm, validation, benchmarks, results
- [docs/GUI.md](docs/GUI.md): desktop advisor (gpui): usage and design

## Status

- [x] Rules engine and simulator
- [x] Baselines: random, greedy, patient-N, Monte Carlo rollout (goal-aware)
- [x] Goal selection: average / reach target / chest value
- [x] Exact solver: full game for the average goal, on demand for threshold goals
- [x] `analyze` command (one position at a time)
- [x] Desktop advisor (gpui) that tracks gone cards over a game
- [ ] Threshold goals exact for the whole game (see roadmap in docs/RESEARCH.md)

## License

[MIT](LICENSE) (c) [aguunu](https://github.com/aguunu)
