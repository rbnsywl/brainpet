use std::process::ExitCode;

use anyhow::Result;
use brainpet_core::{BrainPet, PetState, Reaction, SearchKind, Status, store::MAX_FOCUS_MINUTES};
use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(name = "pet", version, about = "BrainPet: quick-capture second brain with a desktop pet")]
struct Cli {
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Capture a note (feeds the pet: +15 satiety, +10 XP)
    Note {
        /// Note text. Multiple words are joined, so quotes are optional.
        #[arg(required = true, num_args = 1..)]
        content: Vec<String>,
        /// Tag for the note (default: general)
        #[arg(short, long)]
        tag: Option<String>,
    },
    /// Manage todos
    Todo {
        #[command(subcommand)]
        action: TodoAction,
    },
    /// Full-text search across notes and todos
    Search {
        #[arg(required = true, num_args = 1..)]
        query: Vec<String>,
        /// Maximum number of results
        #[arg(short = 'n', long, default_value_t = 20)]
        limit: u32,
    },
    /// Start a focus (Pomodoro) session; +50 XP when it completes
    Focus {
        /// Duration in minutes
        #[arg(default_value_t = 25, value_parser = clap::value_parser!(u32).range(1..=MAX_FOCUS_MINUTES as i64))]
        minutes: u32,
        /// Cancel the running session (no XP)
        #[arg(long, conflicts_with = "minutes")]
        stop: bool,
    },
    /// Show the pet's status (default command)
    Status,
    /// Print the data directory path
    Path,
}

#[derive(Subcommand)]
enum TodoAction {
    /// Add a todo
    Add {
        #[arg(required = true, num_args = 1..)]
        title: Vec<String>,
    },
    /// List pending todos
    #[command(alias = "ls")]
    List {
        /// Include completed todos
        #[arg(short, long)]
        all: bool,
    },
    /// Mark a todo as done (+20 mood, +25 XP)
    Done { id: i64 },
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    match run(cli) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run(cli: Cli) -> Result<()> {
    let mut bp = BrainPet::open()?;
    let command = cli.command.unwrap_or(Command::Status);

    // Report focus sessions that finished while nobody was looking.
    if !matches!(command, Command::Status | Command::Path) {
        for s in bp.status()?.finished_focus {
            println!("Focus session of {} min completed. +50 XP", s.duration_minutes);
        }
    }

    match command {
        Command::Note { content, tag } => {
            let (note, r) = bp.add_note(&content.join(" "), tag.as_deref())?;
            println!("Saved note #{} [#{}]", note.id, note.tag);
            print_reaction(&r);
        }
        Command::Todo { action } => match action {
            TodoAction::Add { title } => {
                let todo = bp.add_todo(&title.join(" "))?;
                println!("Added todo #{}: {}", todo.id, todo.title);
            }
            TodoAction::List { all } => {
                let todos = bp.list_todos(all)?;
                if todos.is_empty() {
                    println!("{}", if all { "No todos yet." } else { "No pending todos." });
                }
                for t in todos {
                    let mark = if t.is_done { "x" } else { " " };
                    println!("[{mark}] #{:<4} {}", t.id, t.title);
                }
            }
            TodoAction::Done { id } => {
                let (todo, r) = bp.complete_todo(id)?;
                println!("Done: #{} {}", todo.id, todo.title);
                print_reaction(&r);
            }
        },
        Command::Search { query, limit } => {
            let hits = bp.search(&query.join(" "), limit)?;
            if hits.is_empty() {
                println!("No matches.");
            }
            for h in hits {
                let date = h.created_at.format("%Y-%m-%d %H:%M");
                match h.kind {
                    SearchKind::Note => println!(
                        "note #{:<4} {date} #{}  {}",
                        h.id,
                        h.tag.unwrap_or_default(),
                        first_line(&h.text)
                    ),
                    SearchKind::Todo => println!(
                        "todo #{:<4} {date} [{}] {}",
                        h.id,
                        if h.is_done { "x" } else { " " },
                        h.text
                    ),
                }
            }
        }
        Command::Focus { minutes, stop } => {
            if stop {
                match bp.stop_focus()? {
                    Some(_) => println!("Focus session cancelled."),
                    None => println!("No focus session is running."),
                }
            } else {
                let s = bp.start_focus(minutes)?;
                println!(
                    "Focus started: {} min, ends at {}. The pet is studying with you.",
                    s.duration_minutes,
                    s.ends_at.format("%H:%M")
                );
            }
        }
        Command::Status => print_status(&bp.status()?),
        Command::Path => println!("{}", bp.paths().root().display()),
    }
    Ok(())
}

fn first_line(s: &str) -> &str {
    s.lines().next().unwrap_or_default()
}

fn print_reaction(r: &Reaction) {
    if r.woke_up {
        println!("Your pet woke up from hibernation!");
    }
    let mut gains = Vec::new();
    if r.satiety_gained > 0.0 {
        gains.push(format!("+{:.0} satiety", r.satiety_gained));
    }
    if r.mood_gained > 0.0 {
        gains.push(format!("+{:.0} mood", r.mood_gained));
    }
    if r.xp_gained > 0 {
        gains.push(format!("+{} XP", r.xp_gained));
    }
    if !gains.is_empty() {
        println!("  {}", gains.join(", "));
    }
    if let Some(level) = r.level_up {
        println!("  Level up! Now level {level}.");
    }
    if let Some(stage) = r.evolved_to {
        println!("  Your pet evolved into {stage}!");
    }
}

fn bar(value: f64) -> String {
    let filled = (value / 10.0).round().clamp(0.0, 10.0) as usize;
    format!("[{}{}] {:>3.0}%", "#".repeat(filled), "-".repeat(10 - filled), value)
}

fn face(state: PetState) -> &'static str {
    match state {
        PetState::Happy => "(^o^)",
        PetState::Idle => "(._.)",
        PetState::Hungry => "(;_;)  feed me a note...",
        PetState::Sleepy => "(-_-) zZ",
        PetState::Focusing => "(o_o)=[]  studying",
        PetState::Hibernating => "(-.-) zZzZ  add a note to wake me up",
    }
}

fn print_status(s: &Status) {
    let p = &s.pet;
    let (into, need) = p.xp_progress();
    println!("{}  {}", p.name, face(s.state));
    println!("  State    {}", s.state);
    println!("  Stage    {}", p.stage());
    println!("  Level    {}  ({into}/{need} XP)", p.level());
    println!("  Satiety  {}", bar(p.satiety));
    println!("  Mood     {}", bar(p.mood));
    println!("  Todos    {} pending", s.pending_todos);
    println!("  Notes    {} today", s.notes_today);
    if let Some(f) = &s.active_focus {
        let left = f.remaining(s.now);
        println!(
            "  Focus    {}:{:02} left (ends {})",
            left.num_minutes(),
            left.num_seconds() % 60,
            f.ends_at.format("%H:%M")
        );
    }
    for f in &s.finished_focus {
        println!("  Focus session of {} min completed. +50 XP", f.duration_minutes);
    }
}
