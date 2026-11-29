//! Okey Advisor: a desktop front end for the exact solver, built with gpui.
//!
//! The layout mirrors the in-game window: the 5 cards on the table, a
//! combination area where the recommended play is laid out, and the deck
//! counter and score below. A card tracker on the right records which cards
//! are still in the deck.
//!
//! Usage: `okey-gui [path/to/book-average.bin]` (default: data/book-average.bin,
//! or the OKEY_BOOK environment variable).

mod advisor;
mod state;

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Sender, channel};

use gpui::{
    App, Application, Bounds, ClickEvent, Context, Div, ElementId, FocusHandle, FontWeight, KeyBinding, Menu, MenuItem,
    MouseButton, MouseDownEvent, SharedString, Stateful, TitlebarOptions, Window, WindowBounds, WindowOptions, actions,
    div, prelude::*, px, rgb, size,
};
use okey::card::{Card, Color, FIELD_SIZE, count};
use okey::combo;
use okey::exact::book::{self, Book};
use okey::game::Action;

use advisor::{Advice, GOLD, Request, Row, SILVER};
use state::{GameState, GoalKind, History, Place, Readiness};

actions!(okey_gui, [Quit, Undo, Redo]);

const BG: u32 = 0x14161b;
const PANEL: u32 = 0x1c2027;
const RAISED: u32 = 0x272c36;
const FELT: u32 = 0x173a2c;
const FELT_EDGE: u32 = 0x3e7a5e;
const TEXT: u32 = 0xe7e9ee;
const MUTED: u32 = 0x8a93a3;
const ACCENT: u32 = 0x3b82f6;
const GOOD: u32 = 0x34d399;
const WARN: u32 = 0xf59e0b;
const ERROR: u32 = 0xef4444;

// ---------------------------------------------------------------- cards

/// (background, border, number colour) of a card face.
fn palette(color: Color) -> (u32, u32, u32) {
    match color {
        Color::Red => (0xc0392b, 0xf5a3a3, 0xffffff),
        Color::Yellow => (0xd4a017, 0xffe08a, 0x2b1d00),
        Color::Blue => (0x2c6bc9, 0x9fc4ff, 0xffffff),
    }
}

fn color_name(color: Color) -> &'static str {
    match color {
        Color::Red => "Red",
        Color::Yellow => "Yellow",
        Color::Blue => "Blue",
    }
}

fn card_name(card: Card) -> String {
    format!("{} {}", color_name(card.color()), card.number())
}

#[derive(Clone, Copy)]
enum CardSize {
    Large,
    Medium,
    Small,
}

impl CardSize {
    /// (width, height, number font size)
    fn dims(self) -> (f32, f32, f32) {
        match self {
            CardSize::Large => (64., 88., 36.),
            CardSize::Medium => (42., 56., 22.),
            CardSize::Small => (26., 36., 15.),
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Face {
    Normal,
    /// The card will move away (into the combination area): faded.
    Ghost,
    /// Recommended discard: red outline and badge.
    Discard,
    /// Played or discarded already.
    Used,
    /// On the table (in the tracker): white ring.
    OnTable,
    /// Still in the deck (in the tracker): dimmed so table cards stand out.
    InDeck,
}

fn card_face(card: Card, size: CardSize, face: Face) -> Div {
    let (w, h, font) = size.dims();
    let (bg, border, fg) = palette(card.color());
    let face_div = div()
        .w(px(w))
        .h(px(h))
        .flex()
        .items_center()
        .justify_center()
        .rounded_md()
        .border_2()
        .font_weight(FontWeight::BOLD)
        .text_size(px(font))
        .child(card.number().to_string());
    let face_div = match face {
        Face::Used => face_div.bg(rgb(0x1a1d23)).border_color(rgb(0x2b3038)).text_color(rgb(0x4a505b)),
        _ => face_div.bg(rgb(bg)).border_color(rgb(border)).text_color(rgb(fg)),
    };
    let face_div = match face {
        Face::Ghost => face_div.opacity(0.22),
        Face::OnTable => face_div.border_color(rgb(0xffffff)).shadow_md(),
        Face::InDeck => face_div.opacity(0.45),
        Face::Discard => face_div.border_color(rgb(ERROR)),
        _ => face_div,
    };
    let wrapper = div().relative().child(face_div);
    // A label, not a cross: a cross reads like a "remove" button.
    if face == Face::Discard && !matches!(size, CardSize::Small) {
        wrapper.child(
            div().absolute().bottom(px(-9.)).left(px(0.)).right(px(0.)).flex().justify_center().child(
                div()
                    .px_1()
                    .rounded_sm()
                    .bg(rgb(ERROR))
                    .text_color(rgb(0xffffff))
                    .text_size(px(10.))
                    .font_weight(FontWeight::BOLD)
                    .child("DISCARD"),
            ),
        )
    } else {
        wrapper
    }
}

fn empty_slot(size: CardSize, label: &'static str) -> Div {
    let (w, h, _) = size.dims();
    div()
        .w(px(w))
        .h(px(h))
        .rounded_md()
        .border_2()
        .border_dashed()
        .border_color(rgb(0x4b5260))
        .flex()
        .items_center()
        .justify_center()
        .text_xs()
        .text_color(rgb(MUTED))
        .child(label)
}

/// Back of the deck, with the number of cards left.
fn deck_stack(left: u32) -> Div {
    div()
        .flex()
        .items_center()
        .gap_2()
        .child(
            div()
                .w(px(42.))
                .h(px(56.))
                .rounded_md()
                .border_2()
                .border_color(rgb(0x8fd9b6))
                .bg(rgb(0x1f6b4a))
                .flex()
                .items_center()
                .justify_center()
                .text_color(rgb(0x8fd9b6))
                .child("◆"),
        )
        .child(div().text_lg().child(format!("× {left}")))
}

fn action_cards(action: Action) -> Vec<Card> {
    let mask = match action {
        Action::Play(m) => m,
        Action::Discard(c) => c.bit(),
    };
    let mut cards: Vec<Card> = Card::all().filter(|c| mask & c.bit() != 0).collect();
    cards.sort_by_key(|c| (c.number(), c.color()));
    cards
}

fn play_points(action: Action) -> Option<u32> {
    match action {
        Action::Play(m) => combo::find(m).map(|c| c.score),
        Action::Discard(_) => None,
    }
}

fn pct(p: f64) -> String {
    format!("{:.1}%", 100.0 * p)
}

// ---------------------------------------------------------------- app

enum Outcome {
    Idle(String),
    Computing,
    Done(Advice),
    Error(String),
}

enum BookState {
    Loading(PathBuf),
    Loaded(PathBuf, Arc<Book>),
    Missing(PathBuf, String),
}

struct OkeyApp {
    state: GameState,
    book: BookState,
    worker: Sender<Request>,
    /// Bumped on every change; results for older states are dropped.
    generation: u64,
    outcome: Outcome,
    /// Short message about the last click (e.g. "the table is full").
    hint: Option<String>,
    /// Every edit, for undo / redo / jumping back.
    history: History,
    /// Receives cmd-z / cmd-shift-z.
    focus: FocusHandle,
    /// `OKEY_GUI_SELFTEST=1`: enter a position, print the advice once it
    /// reaches the view, and quit (checks the async plumbing headlessly).
    selftest: bool,
}

fn button(id: impl Into<ElementId>, label: impl Into<SharedString>, primary: bool) -> Stateful<Div> {
    div()
        .id(id)
        .px_3()
        .py_1()
        .rounded_md()
        .cursor_pointer()
        .text_sm()
        .bg(rgb(if primary { ACCENT } else { RAISED }))
        .text_color(rgb(TEXT))
        .hover(|s| s.opacity(0.8))
        .child(label.into())
}

fn panel() -> Div {
    div().flex().flex_col().gap_3().p_4().rounded_lg().bg(rgb(PANEL))
}

fn section_title(text: &'static str) -> Div {
    div().text_xs().text_color(rgb(MUTED)).child(text.to_uppercase())
}

impl OkeyApp {
    fn new(cx: &mut Context<Self>) -> Self {
        let path = std::env::args()
            .nth(1)
            .or_else(|| std::env::var("OKEY_BOOK").ok())
            .unwrap_or_else(|| "data/book-average.bin".to_string());
        let path = PathBuf::from(path);
        let load_path = path.clone();
        let task = cx.background_executor().spawn(async move {
            let start = std::time::Instant::now();
            let result = book::load(&load_path).map(Arc::new);
            match &result {
                Ok(_) => {
                    eprintln!("okey-gui: loaded book {} in {:.1}s", load_path.display(), start.elapsed().as_secs_f64())
                }
                Err(e) => eprintln!("okey-gui: no book at {}: {e}", load_path.display()),
            }
            result
        });
        cx.spawn(async move |this, cx| {
            let loaded = task.await;
            let _ = this.update(cx, |this, cx| {
                let BookState::Loading(path) = &this.book else { return };
                let path = path.clone();
                this.book = match loaded {
                    Ok(b) => BookState::Loaded(path, b),
                    Err(e) => BookState::Missing(path, e.to_string()),
                };
                this.changed(cx);
            });
        })
        .detach();

        let mut app = OkeyApp {
            state: GameState::default(),
            book: BookState::Loading(path),
            worker: advisor::spawn_worker(),
            generation: 0,
            outcome: Outcome::Idle(String::new()),
            hint: None,
            history: History::default(),
            focus: cx.focus_handle(),
            selftest: std::env::var("OKEY_GUI_SELFTEST").is_ok(),
        };
        app.apply_presets();
        app.refresh_idle();
        app
    }

    /// Testing / screenshots: OKEY_GUI_FIELD, OKEY_GUI_GONE, OKEY_GUI_SCORE,
    /// OKEY_GUI_GOAL=reach|chest.
    fn apply_presets(&mut self) {
        let field =
            std::env::var("OKEY_GUI_FIELD").ok().or_else(|| self.selftest.then(|| "Y2 Y3 B3 Y4 Y5".to_string()));
        for card in field.iter().flat_map(|s| s.split_whitespace()).filter_map(|c| c.parse::<Card>().ok()) {
            self.record(|s| {
                s.put_on_table(card).map(|_| format!("Put {} on the table", card_name(card))).map_err(String::from)
            });
        }
        if let Ok(gone) = std::env::var("OKEY_GUI_GONE") {
            for card in gone.split_whitespace().filter_map(|c| c.parse::<Card>().ok()) {
                self.record(|s| {
                    s.places[card.index() as usize] = Place::Gone;
                    Ok(format!("Marked {} as used", card_name(card)))
                });
            }
        }
        if let Some(score) = std::env::var("OKEY_GUI_SCORE").ok().and_then(|s| s.parse::<i32>().ok()) {
            self.record(|s| {
                s.add_score(score);
                Ok(format!("Score +{score}"))
            });
        }
        match std::env::var("OKEY_GUI_GOAL").as_deref() {
            Ok("reach") => self.state.goal = GoalKind::Reach,
            Ok("chest") => self.state.goal = GoalKind::Chest,
            _ => {}
        }
    }

    fn book(&self) -> Option<Arc<Book>> {
        match &self.book {
            BookState::Loaded(_, b) => Some(b.clone()),
            _ => None,
        }
    }

    fn refresh_idle(&mut self) {
        match self.state.readiness() {
            Readiness::NeedField(n) => {
                self.outcome = Outcome::Idle(format!(
                    "Add {n} more card{} to the table: left-click the cards you were dealt in the card tracker.",
                    if n == 1 { "" } else { "s" }
                ));
            }
            Readiness::GameOver => {
                self.outcome = Outcome::Idle(format!("Game over. Final score: {}.", self.state.score));
            }
            Readiness::Ready(_) => {}
        }
    }

    /// Call after every edit: validates the state and requests new advice.
    fn changed(&mut self, cx: &mut Context<Self>) {
        self.generation += 1;
        if let Readiness::Ready(obs) = self.state.readiness() {
            self.outcome = Outcome::Computing;
            let (reply, rx) = channel();
            let request = Request { obs, goal: self.state.goal(), book: self.book(), reply };
            if self.worker.send(request).is_err() {
                self.outcome = Outcome::Error("The advisor thread stopped.".into());
            } else {
                let generation = self.generation;
                let wait = cx.background_executor().spawn(async move { rx.recv().ok() });
                cx.spawn(async move |this, cx| {
                    if let Some(result) = wait.await {
                        let _ = this.update(cx, |this, cx| {
                            if this.generation != generation {
                                return;
                            }
                            if this.selftest && this.book().is_some() {
                                match &result {
                                    Ok(a) => eprintln!(
                                        "okey-gui selftest: best {} ({} moves, {}, {:.0} ms)",
                                        a.best,
                                        a.rows.len(),
                                        a.source,
                                        a.millis
                                    ),
                                    Err(e) => eprintln!("okey-gui selftest: error {e}"),
                                }
                                cx.quit();
                            }
                            this.outcome = match result {
                                Ok(advice) => Outcome::Done(advice),
                                Err(e) => Outcome::Error(e),
                            };
                            cx.notify();
                        });
                    }
                })
                .detach();
            }
        } else {
            self.refresh_idle();
        }
        cx.notify();
    }

    /// Every user edit goes through here: `f` changes the state and returns
    /// a label for the history, or an explanation shown as a hint.
    fn edit(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut GameState) -> Result<String, String>) {
        self.record(f);
        self.changed(cx);
    }

    /// Applies and records an edit without recomputing the advice.
    fn record(&mut self, f: impl FnOnce(&mut GameState) -> Result<String, String>) {
        let before = self.state.clone();
        match f(&mut self.state) {
            Ok(label) => {
                self.hint = None;
                if self.state != before {
                    self.history.record(label, before);
                }
            }
            Err(e) => {
                self.state = before;
                self.hint = Some(e);
            }
        }
    }

    fn undo(&mut self, cx: &mut Context<Self>) {
        self.hint = None;
        self.history.undo(&mut self.state);
        self.changed(cx);
    }

    fn redo(&mut self, cx: &mut Context<Self>) {
        self.hint = None;
        self.history.redo(&mut self.state);
        self.changed(cx);
    }

    fn back_to(&mut self, index: Option<usize>, cx: &mut Context<Self>) {
        self.hint = None;
        match index {
            Some(i) => self.history.back_to(i, &mut self.state),
            None => while self.history.undo(&mut self.state).is_some() {},
        }
        self.changed(cx);
    }

    fn apply(&mut self, action: Action, cx: &mut Context<Self>) {
        let label = match action {
            Action::Play(_) => {
                let names: Vec<String> = action_cards(action).into_iter().map(card_name).collect();
                format!("Played {} (+{})", names.join(", "), play_points(action).unwrap_or(0))
            }
            Action::Discard(c) => format!("Discarded {}", card_name(c)),
        };
        self.edit(cx, |s| s.apply(action).map(|_| label));
    }

    fn left_click(&mut self, card: Card, cx: &mut Context<Self>) {
        self.edit(cx, |s| {
            s.put_on_table(card).map(|_| format!("Put {} on the table", card_name(card))).map_err(String::from)
        });
    }

    fn right_click(&mut self, card: Card, cx: &mut Context<Self>) {
        self.edit(cx, |s| {
            let label = if s.place(card) == Place::Gone {
                format!("Unmarked {} (back to the deck)", card_name(card))
            } else {
                format!("Marked {} as used", card_name(card))
            };
            s.toggle_gone(card);
            Ok(label)
        });
    }

    fn advice(&self) -> Option<&Advice> {
        match &self.outcome {
            Outcome::Done(a) => Some(a),
            _ => None,
        }
    }

    // ---------------------------------------------------------- values

    /// Extra column for the selected goal, when it is not already one of the
    /// standard columns (expected score, 300+, 400+).
    fn goal_header(&self) -> Option<String> {
        match self.state.goal {
            GoalKind::Average => None,
            GoalKind::Reach if [SILVER, GOLD].contains(&self.state.target) => None,
            GoalKind::Reach => Some(format!("{}+", self.state.target)),
            GoalKind::Chest => Some("Chest".into()),
        }
    }

    /// Which standard column the selected goal optimises (highlighted).
    fn goal_column(&self) -> Option<u32> {
        match self.state.goal {
            GoalKind::Average => Some(0),
            GoalKind::Reach if self.state.target == SILVER => Some(SILVER),
            GoalKind::Reach if self.state.target == GOLD => Some(GOLD),
            _ => None,
        }
    }

    fn format_goal_value(&self, v: f64) -> String {
        match self.state.goal {
            GoalKind::Average => format!("{v:.1}"),
            GoalKind::Reach => format!("{:.1}%", 100.0 * v),
            GoalKind::Chest => format!("{v:.2}"),
        }
    }

    /// One-line summary of a move's value, e.g. "62.5% chance of 400+ - expect 371".
    fn value_summary(&self, row: &Row) -> String {
        let mut parts: Vec<String> = Vec::new();
        if let Some(v) = row.expected_score {
            parts.push(format!("expected final score {v:.1}"));
        }
        match (row.p300, row.p400) {
            (Some(a), Some(b)) => parts.push(format!("best chance of 300+ {}  ·  of 400+ {}", pct(a), pct(b))),
            (Some(a), None) => parts.push(format!("best chance of 300+ {}", pct(a))),
            _ => parts.push("chances of 300+ / 400+ appear later in the game".into()),
        }
        if self.goal_header().is_some()
            && let Some(v) = row.goal_value
        {
            parts.push(match self.state.goal {
                GoalKind::Chest => format!("chest value {v:.2}"),
                _ => format!("chance of {}+ {}", self.state.target, pct(v)),
            });
        }
        parts.join("  ·  ")
    }

    // ---------------------------------------------------------- table

    fn clickable_card(&self, card: Card, size: CardSize, face: Face, cx: &mut Context<Self>) -> Stateful<Div> {
        div()
            .id(ElementId::named_usize(
                match size {
                    CardSize::Large => "table-card",
                    _ => "tracker-card",
                },
                card.index() as usize,
            ))
            .cursor_pointer()
            .hover(|s| s.opacity(0.85))
            .child(card_face(card, size, face))
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.left_click(card, cx)))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, _: &MouseDownEvent, _, cx| this.right_click(card, cx)),
            )
    }

    fn render_table(&self, cx: &mut Context<Self>) -> Div {
        let best = self.advice().map(|a| a.best);
        let (play, discard) = match best {
            Some(Action::Play(m)) => (m, None),
            Some(Action::Discard(c)) => (0, Some(c)),
            None => (0, None),
        };

        // Row 1: the 5 cards on the table.
        let field = self.state.field_cards();
        let mut slots = div().flex().gap_3().justify_center();
        for i in 0..FIELD_SIZE as usize {
            slots = match field.get(i) {
                Some(&card) => {
                    let face = if play & card.bit() != 0 {
                        Face::Ghost
                    } else if discard == Some(card) {
                        Face::Discard
                    } else {
                        Face::Normal
                    };
                    slots.child(self.clickable_card(card, CardSize::Large, face, cx))
                }
                None => slots.child(empty_slot(CardSize::Large, "empty")),
            };
        }

        // Row 2: the combination area with the recommended play.
        let mut combo_slots = div().flex().gap_2();
        let played: Vec<Card> = best.filter(|a| matches!(a, Action::Play(_))).map(action_cards).unwrap_or_default();
        if discard.is_some() {
            let (_, h, _) = CardSize::Large.dims();
            combo_slots = combo_slots.child(
                div()
                    .h(px(h))
                    .w(px(220.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(rgb(0x9cc9b2))
                    .child("Nothing worth playing yet: discard"),
            );
        } else {
            for i in 0..3 {
                combo_slots = match played.get(i) {
                    Some(&card) => combo_slots.child(card_face(card, CardSize::Large, Face::Normal)),
                    None => combo_slots.child(empty_slot(CardSize::Large, "")),
                };
            }
        }
        let points = best.and_then(play_points);
        let combo_area = div()
            .flex()
            .items_center()
            .justify_center()
            .gap_4()
            .p_3()
            .rounded_lg()
            .bg(rgb(FELT))
            .border_2()
            .border_color(rgb(FELT_EDGE))
            .child(combo_slots)
            .child(
                div()
                    .w(px(72.))
                    .h(px(44.))
                    .rounded_md()
                    .bg(rgb(0x0d0f12))
                    .border_1()
                    .border_color(rgb(FELT_EDGE))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_xl()
                    .font_weight(FontWeight::BOLD)
                    .text_color(rgb(if points.is_some() { GOOD } else { MUTED }))
                    .child(points.map_or("—".to_string(), |p| format!("+{p}"))),
            );

        // Row 3: what to do, in words.
        let instruction = match (&self.outcome, best) {
            (_, Some(Action::Play(_))) => {
                let names: Vec<String> = played.iter().map(|c| card_name(*c)).collect();
                div().text_xl().font_weight(FontWeight::BOLD).text_color(rgb(GOOD)).child(format!(
                    "Play {} for +{}",
                    names.join(", "),
                    points.unwrap_or(0)
                ))
            }
            (_, Some(Action::Discard(c))) => div()
                .text_xl()
                .font_weight(FontWeight::BOLD)
                .text_color(rgb(ERROR))
                .child(format!("Discard {} (right-click it in the game)", card_name(c))),
            (Outcome::Computing, _) => div().text_color(rgb(MUTED)).child("Thinking…"),
            (Outcome::Idle(msg), _) => div().text_color(rgb(MUTED)).child(msg.clone()),
            (Outcome::Error(msg), _) => div().text_color(rgb(ERROR)).child(msg.clone()),
            (Outcome::Done(_), None) => div(),
        };
        let summary =
            self.advice().and_then(|a| a.rows.iter().find(|r| r.action == a.best)).map(|r| self.value_summary(r));

        // Row 4: deck, score and the confirm button.
        let mut bottom =
            div().flex().items_center().justify_between().child(deck_stack(count(self.state.deck()))).child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().text_sm().text_color(rgb(MUTED)).child("Score"))
                    .child(button("score-down", "−10", false).on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.edit(cx, |s| {
                            s.add_score(-10);
                            Ok("Score −10".into())
                        })
                    })))
                    .child(
                        div()
                            .w(px(64.))
                            .flex()
                            .justify_center()
                            .py_1()
                            .rounded_md()
                            .bg(rgb(0x0d0f12))
                            .text_lg()
                            .font_weight(FontWeight::BOLD)
                            .child(self.state.score.to_string()),
                    )
                    .child(button("score-up", "+10", false).on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.edit(cx, |s| {
                            s.add_score(10);
                            Ok("Score +10".into())
                        })
                    }))),
            );
        if let Some(action) = best {
            bottom = bottom.child(
                button("made-best", "I made this move", true)
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.apply(action, cx))),
            );
        }

        panel()
            .child(section_title("Table"))
            .child(slots)
            .child(combo_area)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .min_h(px(52.))
                    .child(instruction)
                    .when_some(summary, |d, s| d.child(div().text_sm().text_color(rgb(MUTED)).child(s))),
            )
            .when_some(self.advice().and_then(|a| a.note.clone()), |d, note| {
                d.child(div().w_full().text_sm().text_color(rgb(WARN)).child(note))
            })
            .child(bottom)
    }

    // ---------------------------------------------------------- alternatives

    fn render_moves(&self, cx: &mut Context<Self>) -> Div {
        let Some(advice) = self.advice() else {
            return panel().flex_1().child(section_title("All moves")).child(
                div().text_sm().text_color(rgb(MUTED)).child("Every possible move will be listed here, best first."),
            );
        };
        let goal_header = self.goal_header().filter(|_| advice.rows.iter().any(|r| r.goal_value.is_some()));
        let highlighted = self.goal_column();
        let col = |key: Option<u32>, text: String| {
            let d = div().w(px(60.)).child(text);
            if key.is_some() && key == highlighted {
                d.text_color(rgb(ACCENT)).font_weight(FontWeight::BOLD)
            } else {
                d
            }
        };
        let header = div()
            .flex()
            .gap_2()
            .px_2()
            .text_xs()
            .text_color(rgb(MUTED))
            .child(div().flex_1().child("MOVE"))
            .child(col(Some(0), "EXP.".into()))
            .child(col(Some(SILVER), "300+".into()))
            .child(col(Some(GOLD), "400+".into()))
            .when_some(goal_header.clone(), |d, h| {
                d.child(div().w(px(60.)).text_color(rgb(ACCENT)).font_weight(FontWeight::BOLD).child(h.to_uppercase()))
            })
            .child(div().w(px(72.)));

        let mut rows = div().id("moves").flex().flex_col().gap_1().overflow_y_scroll().flex_1();
        for (i, r) in advice.rows.iter().enumerate() {
            let action = r.action;
            let is_best = action == advice.best;
            let mut cards = div().flex().gap_1().items_center();
            for card in action_cards(action) {
                let face = if matches!(action, Action::Discard(_)) { Face::Discard } else { Face::Normal };
                cards = cards.child(card_face(card, CardSize::Small, face));
            }
            let label = match play_points(action) {
                Some(p) => div().text_sm().text_color(rgb(GOOD)).child(format!("play  +{p}")),
                None => div().text_sm().text_color(rgb(ERROR)).child("discard"),
            };
            rows = rows.child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .when(is_best, |d| d.bg(rgb(0x1d3a2c)))
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .items_center()
                            .gap_3()
                            .child(cards)
                            .child(label)
                            .when(is_best, |d| d.child(div().text_xs().text_color(rgb(GOOD)).child("★"))),
                    )
                    .child(div().w(px(60.)).text_sm().child(r.expected_score.map_or("—".into(), |v| format!("{v:.1}"))))
                    .child(div().w(px(60.)).text_sm().child(r.p300.map_or("—".into(), pct)))
                    .child(div().w(px(60.)).text_sm().child(r.p400.map_or("—".into(), pct)))
                    .when(goal_header.is_some(), |d| {
                        d.child(
                            div()
                                .w(px(60.))
                                .text_sm()
                                .child(r.goal_value.map_or("—".into(), |v| self.format_goal_value(v))),
                        )
                    })
                    .child(
                        div().w(px(72.)).flex().justify_end().child(
                            button(ElementId::named_usize("made", i), "I did this", false)
                                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.apply(action, cx))),
                        ),
                    ),
            );
        }
        panel()
            .flex_1()
            .min_h(px(0.))
            .child(section_title("All moves"))
            .child(header)
            .child(rows)
            .child(div().w_full().text_xs().text_color(rgb(MUTED)).child(
                "EXP. = expected final score · 300+ / 400+ = best chance of reaching it (Silver / Gold) \
                 if you play for it · blue = your goal · — = available later in the game",
            ))
            .child(
                div()
                    .text_xs()
                    .text_color(rgb(MUTED))
                    .child(format!("Computed from the {} in {:.0} ms.", advice.source, advice.millis)),
            )
    }

    // ---------------------------------------------------------- tracker

    fn render_tracker(&self, cx: &mut Context<Self>) -> Div {
        let mut grid = div().flex().flex_col().gap_2();
        for color in Color::ALL {
            let mut row = div()
                .flex()
                .items_center()
                .gap_2()
                .child(div().w(px(52.)).text_sm().text_color(rgb(palette(color).0)).child(color_name(color)));
            for n in 1..=8 {
                let card = Card::new(color, n);
                let face = match self.state.place(card) {
                    Place::Deck => Face::InDeck,
                    Place::Field => Face::OnTable,
                    Place::Gone => Face::Used,
                };
                row = row.child(self.clickable_card(card, CardSize::Medium, face, cx));
            }
            grid = grid.child(row);
        }
        let legend = |sample: Div, text: &'static str| {
            div().flex().items_center().gap_2().child(sample).child(div().text_xs().text_color(rgb(MUTED)).child(text))
        };
        let sample = Card::new(Color::Blue, 5);
        panel()
            .child(div().flex().justify_between().child(section_title("Card tracker")).child(
                div().text_xs().text_color(rgb(MUTED)).child(format!(
                    "on table {}/5  ·  in deck {}  ·  used {}",
                    count(self.state.field()),
                    count(self.state.deck()),
                    count(self.state.gone())
                )),
            ))
            .child(grid)
            .child(
                div()
                    .flex()
                    .gap_4()
                    .child(legend(card_face(sample, CardSize::Small, Face::InDeck), "in deck"))
                    .child(legend(card_face(sample, CardSize::Small, Face::OnTable), "on table"))
                    .child(legend(card_face(sample, CardSize::Small, Face::Used), "used")),
            )
            .child(div().text_sm().child("Left-click: put on the table  ·  Right-click: used / unused  ·  Mistake: ⌘Z"))
            .when_some(self.hint.clone(), |d, h| d.child(div().text_sm().text_color(rgb(WARN)).child(h)))
    }

    // ---------------------------------------------------------- controls

    fn stepper(
        &self,
        id: &'static str,
        value: String,
        steps: &[i32],
        on_step: impl Fn(&mut GameState, i32) -> String + Clone + 'static,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut row = div().flex().items_center().gap_1();
        let (minus, plus): (Vec<i32>, Vec<i32>) = steps.iter().partition(|s| **s < 0);
        for (i, &s) in minus.iter().enumerate() {
            let f = on_step.clone();
            row = row.child(button(ElementId::named_usize(id, i), format!("{s}"), false).on_click(cx.listener(
                move |this, _: &ClickEvent, _, cx| {
                    let f = f.clone();
                    this.edit(cx, move |st| Ok(f(st, s)));
                },
            )));
        }
        row = row.child(div().w(px(56.)).flex().justify_center().text_lg().font_weight(FontWeight::BOLD).child(value));
        for (i, &s) in plus.iter().enumerate() {
            let f = on_step.clone();
            row = row.child(button(ElementId::named_usize(id, 100 + i), format!("+{s}"), false).on_click(cx.listener(
                move |this, _: &ClickEvent, _, cx| {
                    let f = f.clone();
                    this.edit(cx, move |st| Ok(f(st, s)));
                },
            )));
        }
        row
    }

    fn render_controls(&self, cx: &mut Context<Self>) -> Div {
        let goal = self.state.goal;
        let goal_button = |kind: GoalKind, label: &'static str, cx: &mut Context<Self>| {
            button(ElementId::Name(label.into()), label, goal == kind).on_click(cx.listener(
                move |this, _: &ClickEvent, _, cx| {
                    this.edit(cx, |s| {
                        s.goal = kind;
                        Ok(match kind {
                            GoalKind::Average => "Goal: highest average score".to_string(),
                            GoalKind::Reach => format!("Goal: reach {}", s.target),
                            GoalKind::Chest => "Goal: best chest".to_string(),
                        })
                    })
                },
            ))
        };
        let mut goal_panel = panel().child(section_title("Goal")).child(
            div()
                .flex()
                .gap_2()
                .child(goal_button(GoalKind::Average, "Highest average score", cx))
                .child(goal_button(GoalKind::Reach, "Reach a target", cx))
                .child(goal_button(GoalKind::Chest, "Best chest", cx)),
        );
        match goal {
            GoalKind::Average => {}
            GoalKind::Reach => {
                let target = self.stepper(
                    "target",
                    self.state.target.to_string(),
                    &[-50, -10, 10, 50],
                    |s, d| {
                        s.add_target(d);
                        format!("Target {}", s.target)
                    },
                    cx,
                );
                goal_panel = goal_panel
                    .child(
                        div()
                            .text_sm()
                            .text_color(rgb(MUTED))
                            .child("Maximise the chance of finishing at or above this score (400 = Golden chest):"),
                    )
                    .child(target);
            }
            GoalKind::Chest => {
                let chest = self.state.chest;
                let tier = |id: &'static str,
                            name: &'static str,
                            value: f64,
                            set: fn(&mut GameState, i32) -> String,
                            cx: &mut Context<Self>| {
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(div().w(px(130.)).text_sm().child(name))
                        .child(self.stepper(id, format!("{value}"), &[-1, 1], set, cx))
                };
                goal_panel = goal_panel
                    .child(div().text_sm().text_color(rgb(MUTED)).child("What is each chest worth to you?"))
                    .child(tier(
                        "bronze",
                        "Bronze (< 300)",
                        chest.bronze,
                        |s, d| {
                            s.chest.bronze = (s.chest.bronze + d as f64).max(0.0);
                            format!("Bronze chest worth {}", s.chest.bronze)
                        },
                        cx,
                    ))
                    .child(tier(
                        "silver",
                        "Silver (300-399)",
                        chest.silver,
                        |s, d| {
                            s.chest.silver = (s.chest.silver + d as f64).max(0.0);
                            format!("Silver chest worth {}", s.chest.silver)
                        },
                        cx,
                    ))
                    .child(tier(
                        "gold",
                        "Gold (400+)",
                        chest.gold,
                        |s, d| {
                            s.chest.gold = (s.chest.gold + d as f64).max(0.0);
                            format!("Gold chest worth {}", s.chest.gold)
                        },
                        cx,
                    ));
            }
        }
        goal_panel
    }

    fn render_history(&self, cx: &mut Context<Self>) -> Div {
        let small_button = |id: &'static str, label: &'static str, enabled: bool| {
            let b = button(id, label, false);
            if enabled { b } else { b.opacity(0.35).cursor_default() }
        };
        let undo = small_button("undo", "Undo  ⌘Z", self.history.can_undo());
        let undo = if self.history.can_undo() {
            undo.on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.undo(cx)))
        } else {
            undo
        };
        let redo = small_button("redo", "Redo  ⇧⌘Z", self.history.can_redo());
        let redo = if self.history.can_redo() {
            redo.on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.redo(cx)))
        } else {
            redo
        };

        let labels: Vec<String> = self.history.labels().map(str::to_string).collect();
        let last = labels.len().checked_sub(1);
        let mut list = div().id("history").flex().flex_col().overflow_y_scroll().flex_1();
        if let Some(next) = self.history.next_redo() {
            list = list.child(div().px_2().text_sm().text_color(rgb(0x5b6270)).child(format!("undone: {next}")));
        }
        for (i, label) in labels.iter().enumerate().rev() {
            let current = Some(i) == last;
            list = list.child(
                div()
                    .id(ElementId::named_usize("history-entry", i))
                    .flex()
                    .justify_between()
                    .px_2()
                    .py(px(2.))
                    .rounded_md()
                    .text_sm()
                    .when(current, |d| d.bg(rgb(RAISED)))
                    .when(!current, |d| d.cursor_pointer().hover(|s| s.bg(rgb(RAISED))))
                    .child(div().child(label.clone()))
                    .child(div().text_xs().text_color(rgb(MUTED)).child(if current { "now" } else { "go back here" }))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.back_to(Some(i), cx))),
            );
        }
        list = list.child(
            div()
                .id("history-start")
                .flex()
                .justify_between()
                .px_2()
                .py(px(2.))
                .rounded_md()
                .text_sm()
                .text_color(rgb(MUTED))
                .when(last.is_none(), |d| d.bg(rgb(RAISED)))
                .when(last.is_some(), |d| d.cursor_pointer().hover(|s| s.bg(rgb(RAISED))))
                .child("Start")
                .child(div().text_xs().child(if last.is_none() { "now" } else { "go back here" }))
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.back_to(None, cx))),
        );

        panel()
            .flex_1()
            .min_h(px(0.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(section_title("History"))
                    .child(div().flex().gap_2().child(undo).child(redo)),
            )
            .child(list)
    }

    fn book_status(&self) -> (String, u32) {
        match &self.book {
            BookState::Loading(p) => (format!("Loading opening book {}…", p.display()), MUTED),
            BookState::Loaded(p, _) => (format!("Opening book: {}", p.display()), MUTED),
            BookState::Missing(p, e) => {
                (format!("No opening book at {} ({e}). Early positions need it: run `okey solve`.", p.display()), WARN)
            }
        }
    }
}

impl Render for OkeyApp {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (book_text, book_color) = self.book_status();
        div()
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &Undo, _, cx| this.undo(cx)))
            .on_action(cx.listener(|this, _: &Redo, _, cx| this.redo(cx)))
            .size_full()
            .flex()
            .flex_col()
            .gap_4()
            .p_4()
            .bg(rgb(BG))
            .text_color(rgb(TEXT))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .items_baseline()
                            .gap_3()
                            .child(div().text_xl().font_weight(FontWeight::BOLD).child("Okey Advisor"))
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(rgb(MUTED))
                                    .child("Mirror your game in the card tracker; the best move appears on the table."),
                            ),
                    )
                    .child(button("new-game", "New game", false).on_click(cx.listener(
                        |this, _: &ClickEvent, _, cx| {
                            this.edit(cx, |s| {
                                s.reset();
                                Ok("New game".into())
                            })
                        },
                    ))),
            )
            .child(
                div()
                    .flex()
                    .gap_4()
                    .flex_1()
                    .min_h(px(0.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_4()
                            .w(px(620.))
                            .min_h(px(0.))
                            .child(self.render_table(cx))
                            .child(self.render_controls(cx))
                            .child(self.render_history(cx)),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_4()
                            .flex_1()
                            .min_w(px(0.))
                            .min_h(px(0.))
                            .child(self.render_tracker(cx))
                            .child(self.render_moves(cx)),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_4()
                    .text_xs()
                    .child(div().text_color(rgb(book_color)).child(book_text))
                    .child(
                        div()
                            .id("credit")
                            .flex_none()
                            .text_color(rgb(MUTED))
                            .cursor_pointer()
                            .hover(|s| s.text_color(rgb(ACCENT)))
                            .child("Made by github.com/aguunu")
                            .on_click(|_: &ClickEvent, _, cx| cx.open_url("https://github.com/aguunu")),
                    ),
            )
    }
}

fn main() {
    Application::new().run(|cx: &mut App| {
        cx.on_action(|_: &Quit, cx: &mut App| cx.quit());
        cx.bind_keys([
            KeyBinding::new("cmd-q", Quit, None),
            KeyBinding::new("cmd-z", Undo, None),
            KeyBinding::new("cmd-shift-z", Redo, None),
        ]);
        cx.set_menus(vec![
            Menu { name: "Okey Advisor".into(), items: vec![MenuItem::action("Quit", Quit)] },
            Menu { name: "Edit".into(), items: vec![MenuItem::action("Undo", Undo), MenuItem::action("Redo", Redo)] },
        ]);
        cx.on_window_closed(|cx| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();

        let bounds = Bounds::centered(None, size(px(1240.), px(900.)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions { title: Some("Okey Advisor".into()), ..Default::default() }),
                ..Default::default()
            },
            |window, cx| {
                let view = cx.new(OkeyApp::new);
                view.read(cx).focus.focus(window);
                view
            },
        )
        .unwrap();
        cx.activate(true);
    });
}
