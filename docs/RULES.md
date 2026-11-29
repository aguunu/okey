# Okey Card Game: rules as modelled

Source: [Metin2 wiki - Okey Card Game](https://en-wiki.metin2.gameforge.com/index.php/Okey_Card_Game)
(revision of 12 September 2026). Statements marked **[assumption]** are not on
the wiki page and still need to be verified in game.

## Cards

- 24 cards: numbers 1-8 in three colours (Red, Yellow, Blue), one card of each
  (colour, number) pair. **[assumption]** The wiki only says that a game uses
  24 cards and shows numbers 1-8 in three colours; 3 x 8 = 24 fits.
- In code a card is written as colour letter + number: `R3`, `Y8`, `B1`.

## Turn structure

1. Starting a game costs 30.000 Yang and 1 Okey Card Set (24 collectable cards).
2. Clicking the deck shows 5 random cards on the field.
3. Each turn the player either:
   - **plays** 3 field cards that form a valid combination (below), scoring its
     points, or
   - **discards** one field card (right-click).
4. The field is refilled to 5 cards from the deck. **[assumption]** The model
   always refills right away. This never loses anything: a card on the field
   gives strictly more options than the same card still in the deck.
5. Played and discarded cards leave the game for good. **[assumption]**
6. The game ends when all 24 cards are used or the player clicks "End". In the
   model the game ends when the deck is empty and no combination is left on the
   field. Ending early is never useful because scores cannot go down, so the
   "End" action is not modelled.

## Combinations

All combinations are 3 cards. Runs do not wrap around (7-8-1 is invalid).
**[assumption]**

| Kind | Cards | Score (lowest number n) | Range |
|---|---|---|---|
| Same number | n of each colour | 10 x (n + 1) | 20 (1s) .. 90 (8s) |
| Run, same colour | n, n+1, n+2 in one colour | 10 x (n + 4) | 50 (1-2-3) .. 100 (6-7-8) |
| Run, mixed colours | n, n+1, n+2, not all one colour | 10 x n | 10 (1-2-3) .. 60 (6-7-8) |

That gives 8 + 18 + 144 = **170** distinct combinations. Print the full table with
`okey combos`.

**[assumption]** The wiki says "there can be no gap between the selected cards".
The model reads that as "the numbers must be consecutive" and lets any 3 field
cards form a combination, whatever their position on the field. If it actually
means the cards have to sit next to each other on the field, the field order
matters and the model has to change.

## Rewards

| Final score | Chest |
|---|---|
| 0-299 | Bronze Okey Chest |
| 300-399 | Silver Okey Chest |
| 400+ | Golden Okey Chest |

The winter edition gives the "Merry" versions of the same chests. The top 10 on
the Okey Table leaderboard get extra Golden chests (x10, x5, x3, then x1).

## Open questions to verify in game

- [ ] Is the deck exactly one card per colour/number pair?
- [ ] Does the field refill automatically, or only when you click the deck?
- [ ] Are discarded cards gone for good?
- [ ] Can any 3 field cards be combined, or only cards that sit next to each other?
- [ ] Do runs wrap (7-8-1)?
