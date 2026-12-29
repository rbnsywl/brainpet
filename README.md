# BrainPet

Local-first second brain with a desktop Tamagotchi, for Windows. Written in Rust.

Status: Milestone 1 (core library + `pet` CLI). The desktop widget is not built yet.

## Build

```sh
cargo build --release
# -> target/release/pet(.exe)
```

## Usage

```sh
pet note "Cek optimasi query SQLite" --tag dev   # +15 satiety, +10 XP
pet todo add "Tulis PRD"
pet todo list            # --all to include completed
pet todo done 1          # +20 mood, +25 XP
pet search sqlite        # FTS5 over notes and todos, prefix match
pet focus 25             # Pomodoro; +50 XP when it finishes
pet focus --stop         # cancel, no XP
pet status               # default when no command is given
pet path                 # print the data directory
```

## Data

Stored in `%APPDATA%\BrainPet\` (override with the `BRAINPET_HOME` env var):

- `brainpet.db`: SQLite in WAL mode with `busy_timeout=5000`
- `config.toml`: sleep hours, widget settings, hotkey
- `vault\YYYY-MM-DD.md`: daily Markdown copy of every note

## Pet rules

- Satiety drops 2/hour and mood drops 1.5/hour. Both range from 0 to 100.
- Level = 1 + XP / 100. Stages: Hatchling (1-4), Junior Scribbler (5-14), Scholar Beast (15-29), Archivist Sage (30+).
- State priority: Focusing > Hibernating > Sleepy > Hungry > Happy > Idle.
- The pet never dies. When a stat reaches 0 it hibernates, and the next note wakes it with both stats raised to at least 30.

## Layout

- `crates/brainpet-core`: storage, pet engine, Markdown vault
- `crates/brainpet-cli`: `pet` binary (clap)
