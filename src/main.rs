use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use clap::{Args, Parser, Subcommand, ValueEnum};
use rand::SeedableRng;
use rand::rngs::SmallRng;
use rand::seq::SliceRandom;

use okey::card::{Card, FULL_DECK, Mask, count, format_mask};
use okey::combo::{self, ComboKind};
use okey::exact::book;
use okey::exact::mode::{Additive, Levels, Mode, Q16};
use okey::exact::solver::{SolveOptions, solve, sparse_table_entries, table_entries};
use okey::exact::universe::Universe;
use okey::exact::{ExactPolicy, Source};
use okey::game::Observation;
use okey::goal::{ChestValues, Goal};
use okey::policy::{self, DEFAULT_POLICIES, PolicyConfig};
use okey::sim::{self, BUCKET, Stats};

#[derive(Parser)]
#[command(name = "okey", version, about = "Simulator and baselines for the Metin2 Okey card game")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Evaluate policies over many simulated games.
    Simulate(SimulateArgs),
    /// Print one game move by move.
    Trace(TraceArgs),
    /// Print the scoring table.
    Combos,
    /// Solve the whole game exactly (average goal) and save the opening book.
    Solve(SolveArgs),
    /// Rank every action in a position by its exact value for the goal.
    Analyze(AnalyzeArgs),
    /// Time on-demand exact solves for different numbers of live cards.
    Bench(BenchArgs),
}

#[derive(Clone, Copy, ValueEnum)]
enum GoalKind {
    /// Maximise the mean final score.
    Average,
    /// Maximise P(final score >= --target).
    Reach,
    /// Maximise the expected value of the chest earned (--bronze/--silver/--gold).
    Chest,
}

#[derive(Args)]
struct GoalArgs {
    /// What to optimise for. Ranks the policies and drives goal-aware policies (rollout).
    #[arg(long, value_enum, default_value_t = GoalKind::Average)]
    goal: GoalKind,
    /// Target score for --goal reach.
    #[arg(long, default_value_t = 400)]
    target: u32,
    /// Value of a Bronze chest (score < 300) for --goal chest.
    #[arg(long, default_value_t = ChestValues::default().bronze)]
    bronze: f64,
    /// Value of a Silver chest (300-399) for --goal chest.
    #[arg(long, default_value_t = ChestValues::default().silver)]
    silver: f64,
    /// Value of a Golden chest (400+) for --goal chest.
    #[arg(long, default_value_t = ChestValues::default().gold)]
    gold: f64,
}

impl GoalArgs {
    fn goal(&self) -> Goal {
        match self.goal {
            GoalKind::Average => Goal::AverageScore,
            GoalKind::Reach => Goal::ReachTarget { target: self.target },
            GoalKind::Chest => {
                Goal::ChestValue(ChestValues { bronze: self.bronze, silver: self.silver, gold: self.gold })
            }
        }
    }
}

#[derive(Args)]
struct PolicyArgs {
    /// Sampled deck orders per action for `rollout` and for the exact policy's fallback.
    #[arg(long, default_value_t = 64)]
    rollouts: usize,
    /// Opening book from `okey solve` (used by the exact policy for the average goal).
    #[arg(long)]
    book: Option<PathBuf>,
    /// Memory budget in MB for one on-demand exact solve.
    #[arg(long, default_value_t = 256)]
    budget_mb: u64,
    #[command(flatten)]
    goal: GoalArgs,
}

impl PolicyArgs {
    fn config(&self) -> Result<PolicyConfig, String> {
        let book = match &self.book {
            Some(path) => {
                let start = Instant::now();
                let b = book::load(path).map_err(|e| format!("cannot load book {}: {e}", path.display()))?;
                eprintln!("Loaded book {} in {:.1}s", path.display(), start.elapsed().as_secs_f64());
                Some(Arc::new(b))
            }
            None => None,
        };
        Ok(PolicyConfig {
            goal: self.goal.goal(),
            rollouts: self.rollouts,
            book,
            exact_budget_bytes: self.budget_mb << 20,
        })
    }
}

#[derive(Args)]
struct SimulateArgs {
    /// Comma-separated policies: random, greedy, patient-<N>, rollout, rollout-<N>, exact.
    #[arg(long, value_delimiter = ',', default_values_t = DEFAULT_POLICIES.iter().map(|s| s.to_string()))]
    policies: Vec<String>,
    /// Games per cheap policy.
    #[arg(long, default_value_t = 200_000)]
    games: u64,
    /// Games per expensive policy (rollout, exact).
    #[arg(long, default_value_t = 5_000)]
    expensive_games: u64,
    #[arg(long, default_value_t = 1)]
    seed: u64,
    /// Also print the score distribution.
    #[arg(long)]
    histogram: bool,
    #[command(flatten)]
    policy: PolicyArgs,
}

#[derive(Args)]
struct TraceArgs {
    #[arg(long = "policy", default_value = "greedy")]
    policy_name: String,
    #[arg(long, default_value_t = 1)]
    seed: u64,
    /// Which game of the seeded sequence to show.
    #[arg(long, default_value_t = 0)]
    game: u64,
    #[command(flatten)]
    policy: PolicyArgs,
}

#[derive(Args)]
struct SolveArgs {
    /// Where to write the opening book.
    #[arg(long, default_value = "data/book-average.bin")]
    save: PathBuf,
    /// Do not write the book; only report the optimal expected score.
    #[arg(long)]
    no_save: bool,
    /// The book answers positions with at least this many live cards (field + deck).
    /// Lower = bigger file, fewer on-demand solves.
    #[arg(long, default_value_t = 19)]
    book_min_live: u32,
}

#[derive(Args)]
struct AnalyzeArgs {
    /// The 5 cards on the field, e.g. "R1 Y2 B3 R4 R5".
    #[arg(long)]
    field: String,
    /// Cards already played or discarded.
    #[arg(long, default_value = "")]
    gone: String,
    /// Points scored so far.
    #[arg(long, default_value_t = 0)]
    score: u32,
    #[command(flatten)]
    policy: PolicyArgs,
}

#[derive(Args)]
struct BenchArgs {
    /// Comma-separated numbers of live cards to time.
    #[arg(long, value_delimiter = ',', default_values_t = vec![12, 14, 16, 17, 18])]
    sizes: Vec<u32>,
    /// Score at which threshold goals start (sets the number of score levels).
    #[arg(long, default_value_t = 150)]
    score: u32,
    /// Use all cores (the simulator uses one core per game instead).
    #[arg(long)]
    parallel: bool,
    /// Store every score level instead of only the reachable ones (threshold goals).
    #[arg(long)]
    dense_levels: bool,
    #[arg(long, default_value_t = 1)]
    seed: u64,
    #[command(flatten)]
    goal: GoalArgs,
}

fn main() {
    let cli = Cli::parse();
    let result = match cli.command {
        Command::Simulate(args) => simulate(args),
        Command::Trace(args) => trace(args),
        Command::Combos => {
            print_combos();
            Ok(())
        }
        Command::Solve(args) => solve_full(args),
        Command::Analyze(args) => analyze(args),
        Command::Bench(args) => bench(args),
    };
    if let Err(e) = result {
        eprintln!("error: {e}");
        std::process::exit(2);
    }
}

fn simulate(args: SimulateArgs) -> Result<(), String> {
    let cfg = args.policy.config()?;
    let goal = cfg.goal;
    let policies = args.policies.iter().map(|name| policy::by_name(name, &cfg)).collect::<Result<Vec<_>, _>>()?;

    println!("Goal: {goal}");
    println!("Seed: {}\n", args.seed);

    let mut all_stats: Vec<Stats> = Vec::new();
    for p in &policies {
        let games = if p.is_expensive() { args.expensive_games } else { args.games };
        let start = Instant::now();
        let stats = sim::simulate(p.as_ref(), games, args.seed, goal);
        eprintln!("  {:<12} {games:>8} games in {:>6.1}s", stats.policy, start.elapsed().as_secs_f64());
        all_stats.push(stats);
    }
    all_stats.sort_by(|a, b| b.goal_value.total_cmp(&a.goal_value));

    print_stats_table(&all_stats, goal);
    if args.histogram {
        println!();
        print_histogram(&all_stats);
    }
    Ok(())
}

fn print_stats_table(stats: &[Stats], goal: Goal) {
    let metric = goal.metric_label();
    println!("| policy | games | {metric} | mean score | std | P(>=300) | P(>=400) | min | max | plays | discards |");
    println!("|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|");
    for s in stats {
        let goal_cell = match goal {
            Goal::ReachTarget { .. } => format!("{:.2}% +- {:.2}", 100.0 * s.goal_value, 100.0 * s.goal_std_err),
            _ => format!("{:.2} +- {:.2}", s.goal_value, s.goal_std_err),
        };
        println!(
            "| {} | {} | {} | {:.1} +- {:.1} | {:.1} | {:.2}% | {:.2}% | {} | {} | {:.2} | {:.2} |",
            s.policy,
            s.games,
            goal_cell,
            s.mean,
            s.std_err(),
            s.std_dev,
            100.0 * s.p_silver,
            100.0 * s.p_gold,
            s.min,
            s.max,
            s.mean_plays,
            s.mean_discards,
        );
    }
}

/// Score distribution in 50-point bands, as percentages.
fn print_histogram(stats: &[Stats]) {
    const BAND: u32 = 50;
    let per_band = (BAND / BUCKET) as usize;
    let bands = stats[0].histogram.len().div_ceil(per_band);
    let header: Vec<&str> = stats.iter().map(|s| s.policy.as_str()).collect();
    println!("| score | {} |", header.join(" | "));
    println!("|---|{}", "---:|".repeat(stats.len()));
    for band in 0..bands {
        let cells: Vec<String> = stats
            .iter()
            .map(|s| {
                let n: u64 = s.histogram.iter().skip(band * per_band).take(per_band).sum();
                format!("{:.2}%", 100.0 * n as f64 / s.games as f64)
            })
            .collect();
        if cells.iter().all(|c| c == "0.00%") {
            continue;
        }
        let lo = band as u32 * BAND;
        println!("| {lo}-{} | {} |", lo + BAND - 1, cells.join(" | "));
    }
}

fn trace(args: TraceArgs) -> Result<(), String> {
    let cfg = args.policy.config()?;
    let goal = cfg.goal;
    let p = policy::by_name(&args.policy_name, &cfg)?;
    println!("Policy: {}   Goal: {goal}   Seed: {}   Game: {}\n", p.name(), args.seed, args.game);
    let mut turn = 0;
    let result = sim::play_game_with(p.as_ref(), args.seed, args.game, |obs, action, _| {
        turn += 1;
        println!(
            "{turn:>2}. deck {:>2} | score {:>3} | field [{}] -> {action}",
            obs.deck_len(),
            obs.score,
            format_mask(obs.hand)
        );
    });
    println!("\nFinal score: {} ({} plays, {} discards)", result.score, result.plays, result.discards);
    Ok(())
}

fn print_combos() {
    let kinds = [
        (ComboKind::SameNumber, "Same number, 3 colours"),
        (ComboKind::SameColorRun, "Run, same colour"),
        (ComboKind::MixedRun, "Run, mixed colours"),
    ];
    for (kind, title) in kinds {
        println!("{title}:");
        let mut seen = Vec::new();
        for c in combo::all().iter().filter(|c| c.kind == kind) {
            if !seen.contains(&c.low) {
                seen.push(c.low);
            }
        }
        seen.sort();
        for low in seen {
            let c = combo::all().iter().find(|c| c.kind == kind && c.low == low).unwrap();
            let label = if kind == ComboKind::SameNumber {
                format!("{low}-{low}-{low}")
            } else {
                format!("{}-{}-{}", low, low + 1, low + 2)
            };
            println!("  {label:<6} {:>3}   e.g. {}", c.score, format_mask(c.mask));
        }
    }
    println!("\nTotal distinct combos: {}", combo::all().len());
}

fn solve_full(args: SolveArgs) -> Result<(), String> {
    let min_live = args.book_min_live.clamp(7, 24);
    let opts = SolveOptions {
        parallel: true,
        keep_c4_from: min_live - 1,
        keep_c2_from: min_live - 3,
        root_mean: true,
        progress: true,
        dense_levels: false,
    };
    eprintln!("Solving the full game (average goal, 16-bit tables) on {} threads...", rayon::current_num_threads());
    let start = Instant::now();
    let tables = solve::<Q16, _>(Universe::new(FULL_DECK), &Additive, opts);
    let elapsed = start.elapsed().as_secs_f64();
    let root = tables.root_mean.as_ref().expect("root mean")[0];
    println!("Optimal expected score: {root:.2}  (solved in {:.1} min)", elapsed / 60.0);

    if !args.no_save {
        let cells: usize = tables.c4.iter().chain(&tables.c2).flatten().map(Vec::len).sum();
        book::save(&tables, &args.save).map_err(|e| format!("cannot save book: {e}"))?;
        println!(
            "Saved book to {} ({:.0} MB, answers positions with >= {min_live} live cards)",
            args.save.display(),
            (cells * 2) as f64 / 1e6
        );
    }
    Ok(())
}

fn parse_cards(text: &str) -> Result<Mask, String> {
    let mut mask = 0;
    for token in text.split(|c: char| c.is_whitespace() || c == ',').filter(|t| !t.is_empty()) {
        let card: Card = token.parse()?;
        if mask & card.bit() != 0 {
            return Err(format!("card {card} listed twice"));
        }
        mask |= card.bit();
    }
    Ok(mask)
}

fn analyze(args: AnalyzeArgs) -> Result<(), String> {
    let hand = parse_cards(&args.field)?;
    let gone = parse_cards(&args.gone)?;
    if hand & gone != 0 {
        return Err(format!("cards both on the field and gone: {}", format_mask(hand & gone)));
    }
    if !args.score.is_multiple_of(10) {
        return Err("score must be a multiple of 10".into());
    }
    let deck = FULL_DECK & !(hand | gone);
    if count(hand) != 5 && deck != 0 {
        return Err(format!("the field must have 5 cards while the deck is not empty (got {})", count(hand)));
    }
    let obs = Observation { hand, deck, score: args.score };
    if obs.is_terminal() {
        println!("The game is over: no combination on the field and the deck is empty.");
        return Ok(());
    }

    let cfg = args.policy.config()?;
    let goal = cfg.goal;
    let mut exact = ExactPolicy::new(goal, cfg.exact_budget_bytes, cfg.book.clone(), cfg.rollouts);
    exact.parallel_solve = true;
    println!("Goal: {goal}");
    println!("Field: {}   Deck: {} cards   Score: {}\n", format_mask(hand), count(deck), args.score);

    let start = Instant::now();
    let Some(eval) = exact.evaluate(&obs) else {
        let need = match Levels::new(&goal, args.score) {
            Some(l) => sparse_table_entries(&Universe::new(hand | deck), l.k()) * 4,
            None => table_entries(count(hand | deck), 1) * 4,
        };
        return Err(format!(
            "no exact answer: this position needs about {} MB (budget {} MB). Raise --budget-mb{}.",
            need >> 20,
            args.policy.budget_mb,
            if matches!(goal, Goal::AverageScore) { " or pass --book" } else { "" }
        ));
    };
    let source = match eval.source {
        Source::Book => "opening book",
        Source::Solved => "exact solve",
    };
    println!("Source: {source} ({:.2}s)\n", start.elapsed().as_secs_f64());

    let label = match goal {
        Goal::AverageScore => "expected final score",
        Goal::ReachTarget { .. } => "P(reach target)",
        Goal::ChestValue(_) => "expected chest value",
    };
    let best = eval.best();
    println!("| | action | {label} |");
    println!("|---|---|---:|");
    for (action, value) in eval.sorted() {
        let mark = if action == best { "*" } else { "" };
        let cell = match goal {
            Goal::ReachTarget { .. } => format!("{:.2}%", 100.0 * value),
            _ => format!("{value:.3}"),
        };
        println!("| {mark} | {action} | {cell} |");
    }
    Ok(())
}

fn bench(args: BenchArgs) -> Result<(), String> {
    let goal = args.goal.goal();
    let levels = Levels::new(&goal, args.score);
    let k = levels.as_ref().map_or(1, |l| l.k());
    println!("Goal: {goal}   score levels: {k}   parallel: {}\n", args.parallel);
    println!("| live cards | deck | tables (MB) | time (s) |");
    println!("|---:|---:|---:|---:|");
    let mut rng = SmallRng::seed_from_u64(args.seed);
    for &n in &args.sizes {
        if !(5..=24).contains(&n) {
            return Err(format!("live card count must be 5..=24, got {n}"));
        }
        let mut cards: Vec<Card> = Card::all().collect();
        cards.shuffle(&mut rng);
        let live = cards[..n as usize].iter().fold(0, |m, c| m | c.bit());
        let opts =
            SolveOptions { parallel: args.parallel, dense_levels: args.dense_levels, ..SolveOptions::on_demand() };
        let start = Instant::now();
        let cells: usize = match &levels {
            None => {
                let t = solve::<f32, _>(Universe::new(live), &Additive, opts);
                t.c4.iter().chain(&t.c2).flatten().map(Vec::len).sum()
            }
            Some(l) => {
                let t = solve::<f32, _>(Universe::new(live), l, opts);
                t.c4.iter().chain(&t.c2).flatten().map(Vec::len).sum()
            }
        };
        let elapsed = start.elapsed().as_secs_f64();
        let mb = (cells * 4) as f64 / (1 << 20) as f64;
        println!("| {n} | {} | {mb:.1} | {elapsed:.2} |", n.saturating_sub(5));
    }
    Ok(())
}
