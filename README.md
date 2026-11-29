# okey

Simulator, baseline strategies and an exact optimal solver for the
[Metin2 Okey card game](https://en-wiki.metin2.gameforge.com/index.php/Okey_Card_Game).

## The problem

Okey is a game of chance with decisions: each turn you see 5 cards and must
choose between playing a combination now or discarding and hoping for a
better one. The cards you will draw next are random, so a move can only be
judged by what it leads to on average over every possible deck order. Finding
the best move means looking ahead through all of them, which is far too many
to work out by hand, and a lot even for a computer.

### Game rules

Okey is a single-player card game from a recurring Metin2 event (screenshots:
see [Image credits](#image-credits)).

- The deck has **24 cards**: numbers 1-8 in red, yellow and blue, one of each.
- **5 cards** are dealt onto the table.
- Each turn you either **play** 3 table cards that form a combination and score
  its points, or **discard** one table card. Played and discarded cards are
  gone for good.
- After each move the table refills from the deck.
- The game ends when all 24 cards are used, and the final score decides the
  reward chest.

<table>
  <tr>
    <td align="center"><img src="assets/table-deal.png" alt="Okey table before the deal" width="260"></td>
    <td align="center"><img src="assets/table-dealt.png" alt="Five cards dealt onto the table" width="260"></td>
    <td align="center"><img src="assets/success.png" alt="Success: a combination scores 100 points" width="260"></td>
  </tr>
  <tr>
    <td align="center"><sub>The table: 5 card slots on top, the combination area in the centre, the deck and score below.</sub></td>
    <td align="center"><sub>5 cards dealt, 19 left in the deck.</sub></td>
    <td align="center"><sub>A combination scores: a run in one colour, +100.</sub></td>
  </tr>
</table>

#### Combinations

| Combination | Example | Points |
|---|:---:|---|
| Same number, three colours | <img src="assets/cards/R4.png" alt="R4" height="40"> <img src="assets/cards/Y4.png" alt="Y4" height="40"> <img src="assets/cards/B4.png" alt="B4" height="40"> | 20 (1s) to 90 (8s) |
| Run, one colour | <img src="assets/cards/Y3.png" alt="Y3" height="40"> <img src="assets/cards/Y4.png" alt="Y4" height="40"> <img src="assets/cards/Y5.png" alt="Y5" height="40"> | 50 (1-2-3) to 100 (6-7-8) |
| Run, mixed colours | <img src="assets/cards/B3.png" alt="B3" height="40"> <img src="assets/cards/Y4.png" alt="Y4" height="40"> <img src="assets/cards/Y5.png" alt="Y5" height="40"> | 10 (1-2-3) to 60 (6-7-8) |

#### Rewards

| Final score | Chest |
|---|---|
| below 300 | <img src="assets/chest-bronze.png" alt="Bronze chest" height="24"> Bronze Okey Chest |
| 300 to 399 | <img src="assets/chest-silver.png" alt="Silver chest" height="24"> Silver Okey Chest |
| 400 or more | <img src="assets/chest-gold.png" alt="Golden chest" height="24"> Golden Okey Chest |

Every decision is a trade-off: take the points on the table now, or discard
and wait for a better combination that may never come.
[docs/RULES.md](docs/RULES.md) has the full rules as modelled.

### Why it is hard

- **Randomness after every move.** A play draws 3 new cards and a discard draws
  1, out of up to 19 unseen cards. Each decision branches into hundreds of
  possible tables.
- **A huge number of positions.** Every card is on the table, in the deck or
  gone, which gives about 2.2e10 positions (3.7e9 after merging positions that
  only differ by a colour swap).
- **The goal changes the answer.** The move that maximises the average score is
  often not the one that maximises the chance of Gold, so each goal needs its
  own solution.

Simple rules of thumb, such as always playing the best combination on the
table, average about 260 points. This project solves the game exactly instead:
it evaluates every reachable position once (about 45 s on a multi-core CPU),
which gives the provably best move and an optimal average of 328.6.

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

### Image credits

The images in [`assets/`](assets) are from Metin2 (c) Webzen / Gameforge,
taken from the Metin2 wiki ([English](https://en-wiki.metin2.gameforge.com/index.php/Okey_Card_Game),
[Spanish](https://es-wiki.metin2.gameforge.com/index.php/Juego_de_Cartas_Okey)).
They are used here only to explain the game and are not covered by the MIT
license.
