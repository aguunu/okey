# Okey Advisor (GUI)

A desktop front end for the exact solver, built with
[gpui](https://gpui.rs) (Zed's GPU-accelerated UI framework). Crate: `gui/`.

## Run

```sh
./target/release/okey solve                    # once: writes data/book-average.bin (~45 s)
cargo run --release -p okey-gui                # from the repo root
cargo run --release -p okey-gui -- path/to/book-average.bin   # or OKEY_BOOK=...
```

The first build compiles gpui, about 1.5 min. The `runtime_shaders` feature
compiles gpui's Metal shaders at startup, so only the Command Line Tools are
needed, not full Xcode.

The layout mirrors the in-game window: the 5 cards on the table at the top,
the combination area (green) where the recommended play is laid out with its
points, and the deck counter and score below. Every move is drawn with card
faces, never as a code.

## Using it

1. **Card tracker** (right): **left-click** a card to put it on the table.
   **Right-click** marks a card as used (played or discarded), or unmarks it,
   just like right-click discards in the game. Cards on the table have a white
   ring, cards still in the deck are dimmed, and used cards are dark.
2. **Table** (left): shows the best move.
   - **Play:** the three cards drop from the table into the combination area,
     with the points next to them. The line underneath spells it out, e.g.
     "Play Yellow 3, Yellow 4, Yellow 5 for +70", with the expected final score.
   - **Discard:** the card gets a red DISCARD tag and the line says "Discard
     Red 1 (right-click it in the game)". (A tag, not a cross: a cross looks
     like a "remove" button.)
3. **I made this move:** records the move. Its cards become used and a play
   adds its points to the score. Then left-click the newly drawn cards in the
   tracker. The score can also be corrected with ±10.
4. **Goal**: highest average score, reach a target (stepper; 400 = Golden
   chest), or best chest (what Bronze / Silver / Gold are worth to you).
5. **All moves** (right): every legal move drawn as cards, best first, with:
   - **EXP.**: expected final score (always available).
   - **300+ / 400+**: the best chance of finishing with at least 300 (Silver)
     / 400 (Gold) after this move, if you play for that threshold from here.
     Each column assumes its own best play, so they are not the chances of
     one single plan. Shown as "—" during the opening and exact from 18
     cards in play (right after the opening book ends); 100% once the score
     has passed the threshold.
   - An extra column for a chest goal or a custom target.
   - The column of your goal is highlighted. *I did this* records any move.

   The table repeats the same numbers for the best move ("expected final
   score 315.3 · best chance of 300+ 77.0% · of 400+ 1.1%").
6. **History** (bottom left): every edit as a readable entry ("Put Yellow 3
   on the table", "Played Yellow 3, Yellow 4, Yellow 5 (+70)", "Marked Blue 2
   as used", "Score +10", "Goal: reach 400", "New game"), newest first.
   - **Undo** (⌘Z) and **Redo** (⇧⌘Z), also in the Edit menu.
   - Click an older entry (*go back here*) to return to that point; *Start*
     goes back to the beginning. Undone steps stay available for Redo until
     you make a new edit.
   - This is how mistakes are fixed: there is no "take back" click on cards.

Messages tell you what is missing ("add 3 more cards to the table") and when
the game is over.

For reach / chest early in the game the position is too large to solve that
goal exactly. The panel then shows the exact average-optimal move, which is
what the exact policy plays there, and says so. From about 16 live cards on
(field + deck) the goal itself is solved exactly.

## Design

| File | Role |
|---|---|
| `gui/src/state.rs` | What the user entered: card places (left/right-click semantics), score, goal. Validation, applying moves, and the undo/redo `History` (snapshots before/after each edit, max 200). Unit tested. |
| `gui/src/advisor.rs` | Computes the advice with `ExactPolicy` (book -> exact solve on all cores -> average-optimal fallback for threshold goals). Unit tested. |
| `gui/src/main.rs` | gpui view: table (field, combination area, deck and score), card tracker, goal selector, all-moves list. Cards are drawn in code in the game's style (solid colour, big number, light border); no game artwork is bundled. |

- **One worker thread** runs every solve. `ExactPolicy` caches its last
  solution per thread, so after a game's first solve below the book (worst
  case about 0.13 s on all cores) the following positions are lookups. The
  worker skips to the newest request, so fast clicking never queues stale
  solves.
- **No blocking on the UI thread.** The book (1.6 GB) loads in a background
  task at startup (about 0.2-0.7 s). Results come back through a gpui task and
  are dropped if the state changed since the request (generation counter).
- On-demand solve budget: 1.5 GB (`advisor::BUDGET_BYTES`). A chance solve
  at 18 cards in play needs 750-1190 MB depending on the cards (only
  reachable score levels are stored, see `SOLVER.md`), so 1.5 GB covers them
  all. The first position with 18 cards takes about 2-3 s (two chance solves);
  everything after that is lookups. Peak memory of the app is about 4-5 GB
  including the book.
- Each position is evaluated for up to four goals (expected score, 300+, 400+,
  and the chest goal or a custom target). Each has its own cached solution,
  so a game needs a few solves of about 0.1-0.4 s once the chances become
  computable, then only lookups. The cache keeps at most 4 solutions.

## Presets (testing)

Environment variables fill in a position at startup:

| Variable | Example |
|---|---|
| `OKEY_GUI_FIELD` | `"R6 Y6 B6 Y7 R8"` |
| `OKEY_GUI_GONE` | `"R1 R2 R3 Y1 Y2"` |
| `OKEY_GUI_SCORE` | `230` |
| `OKEY_GUI_GOAL` | `reach` or `chest` |

## Headless self-test

```sh
OKEY_GUI_SELFTEST=1 ./target/release/okey-gui
# okey-gui: loaded book data/book-average.bin in 0.7s
# okey-gui selftest: best play [Y3 Y4 Y5] (+70) (9 moves, opening book, 0 ms)
```

It enters an opening field, waits until the advice reaches the view, prints
it and quits. This checks book loading, the worker and the UI update path
without anyone looking at the window.

## Tests

`cargo test --release -p okey-gui` (state transitions, validation, applying
moves, undo/redo/go-back history, advice for late-game positions, the error
without a book).
