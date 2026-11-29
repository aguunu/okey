//! What the user has entered: where each card is, the score and the goal.
//! Pure logic, no UI, so it is unit tested.

use okey::card::{Card, FIELD_SIZE, Mask, count};
use okey::combo;
use okey::game::{Action, Observation};
use okey::goal::{ChestValues, Goal};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// Not seen yet: still somewhere in the deck.
    Deck,
    Field,
    /// Played or discarded.
    Gone,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GoalKind {
    Average,
    Reach,
    Chest,
}

pub const MAX_SCORE: u32 = 600;

/// Most entries kept in the history.
pub const HISTORY_LIMIT: usize = 200;

/// Undo/redo history of edits. Each entry stores the state *before* the edit
/// (in `past`) or *after* it (in `future`), with a readable label.
#[derive(Default)]
pub struct History {
    past: Vec<(String, GameState)>,
    future: Vec<(String, GameState)>,
}

impl History {
    /// Records an edit that turned `before` into the current state.
    pub fn record(&mut self, label: String, before: GameState) {
        self.past.push((label, before));
        if self.past.len() > HISTORY_LIMIT {
            self.past.remove(0);
        }
        self.future.clear();
    }

    pub fn can_undo(&self) -> bool {
        !self.past.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.future.is_empty()
    }

    /// Reverts the last edit; returns its label.
    pub fn undo(&mut self, current: &mut GameState) -> Option<String> {
        let (label, before) = self.past.pop()?;
        let after = std::mem::replace(current, before);
        self.future.push((label.clone(), after));
        Some(label)
    }

    /// Re-applies the last undone edit; returns its label.
    pub fn redo(&mut self, current: &mut GameState) -> Option<String> {
        let (label, after) = self.future.pop()?;
        let before = std::mem::replace(current, after);
        self.past.push((label.clone(), before));
        Some(label)
    }

    /// Undoes every edit made after entry `index` (0 = oldest), so the state is
    /// the one right after that entry. They stay available for redo.
    pub fn back_to(&mut self, index: usize, current: &mut GameState) {
        while self.past.len() > index + 1 {
            self.undo(current);
        }
    }

    /// Labels of the edits so far, oldest first.
    pub fn labels(&self) -> impl DoubleEndedIterator<Item = &str> + ExactSizeIterator {
        self.past.iter().map(|(l, _)| l.as_str())
    }

    /// Label of the next edit Redo would re-apply.
    pub fn next_redo(&self) -> Option<&str> {
        self.future.last().map(|(l, _)| l.as_str())
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct GameState {
    pub places: [Place; 24],
    pub score: u32,
    pub goal: GoalKind,
    pub target: u32,
    pub chest: ChestValues,
}

impl Default for GameState {
    fn default() -> Self {
        GameState {
            places: [Place::Deck; 24],
            score: 0,
            goal: GoalKind::Average,
            target: 400,
            chest: ChestValues::default(),
        }
    }
}

/// What the advisor can do with the current state.
#[derive(Clone, Debug, PartialEq)]
pub enum Readiness {
    Ready(Observation),
    /// The user still has to put cards on the field.
    NeedField(u32),
    GameOver,
}

impl GameState {
    fn mask(&self, place: Place) -> Mask {
        Card::all().filter(|c| self.places[c.index() as usize] == place).fold(0, |m, c| m | c.bit())
    }

    pub fn field(&self) -> Mask {
        self.mask(Place::Field)
    }

    pub fn deck(&self) -> Mask {
        self.mask(Place::Deck)
    }

    pub fn gone(&self) -> Mask {
        self.mask(Place::Gone)
    }

    pub fn place(&self, card: Card) -> Place {
        self.places[card.index() as usize]
    }

    /// Left click on a deck card: put it on the table. Taking cards back is
    /// done with undo, so cards on the table or used are left alone.
    pub fn put_on_table(&mut self, card: Card) -> Result<(), &'static str> {
        let i = card.index() as usize;
        match self.places[i] {
            Place::Field => Err("That card is already on the table. Use Undo (⌘Z) or the history to take it back."),
            Place::Gone => Err("That card is used. Right-click it to unmark it, or use Undo (⌘Z)."),
            Place::Deck if count(self.field()) >= FIELD_SIZE => {
                Err("The table already has 5 cards. Use Undo (⌘Z) or the history to take one back.")
            }
            Place::Deck => {
                self.places[i] = Place::Field;
                Ok(())
            }
        }
    }

    /// Right click: mark a card as used (played or discarded), or unmark it.
    pub fn toggle_gone(&mut self, card: Card) {
        let i = card.index() as usize;
        self.places[i] = if self.places[i] == Place::Gone { Place::Deck } else { Place::Gone };
    }

    /// Cards on the table, sorted by number then colour (as they are shown).
    pub fn field_cards(&self) -> Vec<Card> {
        let mut cards: Vec<Card> = Card::all().filter(|c| self.place(*c) == Place::Field).collect();
        cards.sort_by_key(|c| (c.number(), c.color()));
        cards
    }

    pub fn add_score(&mut self, delta: i32) {
        self.score = (self.score as i32 + delta).clamp(0, MAX_SCORE as i32) as u32;
    }

    pub fn add_target(&mut self, delta: i32) {
        self.target = (self.target as i32 + delta).clamp(10, MAX_SCORE as i32) as u32;
    }

    pub fn goal(&self) -> Goal {
        match self.goal {
            GoalKind::Average => Goal::AverageScore,
            GoalKind::Reach => Goal::ReachTarget { target: self.target },
            GoalKind::Chest => Goal::ChestValue(self.chest),
        }
    }

    pub fn readiness(&self) -> Readiness {
        let (hand, deck) = (self.field(), self.deck());
        let on_field = count(hand);
        if deck != 0 && on_field < FIELD_SIZE {
            return Readiness::NeedField(FIELD_SIZE - on_field);
        }
        let obs = Observation { hand, deck, score: self.score };
        if obs.is_terminal() { Readiness::GameOver } else { Readiness::Ready(obs) }
    }

    /// Records an action taken in the game: its cards become gone and a play
    /// adds its score. The user then puts the newly drawn cards on the field.
    pub fn apply(&mut self, action: Action) -> Result<(), String> {
        let field = self.field();
        let cards = match action {
            Action::Play(m) => m,
            Action::Discard(c) => c.bit(),
        };
        if cards & field != cards {
            return Err("those cards are not on the field".into());
        }
        if let Action::Play(m) = action {
            let combo = combo::find(m).ok_or("not a valid combination")?;
            self.add_score(combo.score as i32);
        }
        for c in Card::all().filter(|c| cards & c.bit() != 0) {
            self.places[c.index() as usize] = Place::Gone;
        }
        Ok(())
    }

    pub fn reset(&mut self) {
        let (goal, target, chest) = (self.goal, self.target, self.chest);
        *self = GameState { goal, target, chest, ..GameState::default() };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card(s: &str) -> Card {
        s.parse().unwrap()
    }

    fn table(s: &mut GameState, cards: &[&str]) {
        for c in cards {
            s.put_on_table(card(c)).unwrap();
        }
    }

    #[test]
    fn left_click_only_moves_deck_cards_to_a_free_table() {
        let mut s = GameState::default();
        table(&mut s, &["R2", "R1", "R3", "Y4", "B5"]);
        assert_eq!(count(s.field()), 5);
        assert!(s.put_on_table(card("B8")).is_err(), "table is full");
        assert_eq!(s.place(card("B8")), Place::Deck);
        assert!(s.put_on_table(card("R1")).is_err(), "taking back is done with undo");
        assert_eq!(s.place(card("R1")), Place::Field);
        s.toggle_gone(card("B8"));
        assert!(s.put_on_table(card("B8")).is_err(), "used cards stay used");
        assert_eq!(s.field_cards().iter().map(|c| c.to_string()).collect::<Vec<_>>(), ["R1", "R2", "R3", "Y4", "B5"]);
    }

    #[test]
    fn history_undo_redo_and_back_to() {
        let mut s = GameState::default();
        let mut h = History::default();
        let edit = |s: &mut GameState, h: &mut History, label: &str, f: &dyn Fn(&mut GameState)| {
            let before = s.clone();
            f(s);
            h.record(label.into(), before);
        };
        edit(&mut s, &mut h, "R1", &|s| s.put_on_table(card("R1")).unwrap());
        edit(&mut s, &mut h, "R2", &|s| s.put_on_table(card("R2")).unwrap());
        edit(&mut s, &mut h, "score", &|s| s.add_score(10));
        assert_eq!(h.labels().collect::<Vec<_>>(), ["R1", "R2", "score"]);

        assert_eq!(h.undo(&mut s).as_deref(), Some("score"));
        assert_eq!(s.score, 0);
        assert_eq!(h.next_redo(), Some("score"));
        assert_eq!(h.redo(&mut s).as_deref(), Some("score"));
        assert_eq!(s.score, 10);

        h.back_to(0, &mut s);
        assert_eq!(s.field(), card("R1").bit(), "state right after the first edit");
        assert_eq!(s.score, 0);
        assert!(h.can_redo());
        h.redo(&mut s);
        h.redo(&mut s);
        assert_eq!(s.score, 10);
        assert!(!h.can_redo());

        // A new edit after undo drops the redo branch.
        h.undo(&mut s);
        edit(&mut s, &mut h, "R3", &|s| s.put_on_table(card("R3")).unwrap());
        assert!(!h.can_redo());
        while h.undo(&mut s).is_some() {}
        assert_eq!(s, GameState::default());
    }

    #[test]
    fn right_click_marks_used() {
        let mut s = GameState::default();
        table(&mut s, &["R1"]);
        s.toggle_gone(card("R1"));
        assert_eq!(s.place(card("R1")), Place::Gone);
        s.toggle_gone(card("R1"));
        assert_eq!(s.place(card("R1")), Place::Deck);
    }

    #[test]
    fn readiness() {
        let mut s = GameState::default();
        assert_eq!(s.readiness(), Readiness::NeedField(5));
        table(&mut s, &["R1", "R2", "R3", "Y4", "B5"]);
        assert!(matches!(s.readiness(), Readiness::Ready(_)));
        // Deck empty and no combo on the field: game over.
        let mut end = GameState { places: [Place::Gone; 24], ..GameState::default() };
        for c in ["R1", "Y3", "B6"] {
            end.places[card(c).index() as usize] = Place::Field;
        }
        assert_eq!(end.readiness(), Readiness::GameOver);
    }

    #[test]
    fn apply_play_and_discard() {
        let mut s = GameState::default();
        table(&mut s, &["R1", "R2", "R3", "Y4", "B5"]);
        let play = card("R1").bit() | card("R2").bit() | card("R3").bit();
        s.apply(Action::Play(play)).unwrap();
        assert_eq!(s.score, 50);
        assert_eq!(s.gone(), play);
        assert_eq!(s.readiness(), Readiness::NeedField(3));
        s.apply(Action::Discard(card("Y4"))).unwrap();
        assert_eq!(s.place(card("Y4")), Place::Gone);
        assert!(s.apply(Action::Discard(card("B8"))).is_err());
    }

    #[test]
    fn steppers_clamp() {
        let mut s = GameState::default();
        s.add_score(-10);
        assert_eq!(s.score, 0);
        s.add_score(1000);
        assert_eq!(s.score, MAX_SCORE);
        s.add_target(-1000);
        assert_eq!(s.target, 10);
    }

    #[test]
    fn reset_keeps_goal() {
        let mut s = GameState { goal: GoalKind::Reach, target: 350, score: 120, ..GameState::default() };
        s.put_on_table(card("R1")).unwrap();
        s.reset();
        assert_eq!((s.goal, s.target, s.score), (GoalKind::Reach, 350, 0));
        assert_eq!(s.field(), 0);
    }
}
