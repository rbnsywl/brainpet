//! Tamagotchi engine: attribute decay, rewards, state machine, evolution.

use std::fmt;

use chrono::{Duration, Timelike};

use crate::{config::PetConfig, time::Timestamp};

pub const STAT_MAX: f64 = 100.0;
pub const SATIETY_DECAY_PER_HOUR: f64 = 2.0;
pub const MOOD_DECAY_PER_HOUR: f64 = 1.5;
pub const NOTE_SATIETY: f64 = 15.0;
pub const TODO_MOOD: f64 = 20.0;
pub const XP_NOTE: u32 = 10;
pub const XP_TODO: u32 = 25;
pub const XP_FOCUS: u32 = 50;
/// Flat XP per level: level = 1 + total_xp / XP_PER_LEVEL.
pub const XP_PER_LEVEL: u32 = 100;
/// When a hibernating pet wakes up, both stats are raised to at least this.
pub const WAKE_FLOOR: f64 = 30.0;
pub const HAPPY_THRESHOLD: f64 = 70.0;
pub const HUNGRY_THRESHOLD: f64 = 30.0;
pub const INACTIVITY_SLEEP_HOURS: i64 = 24;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PetState {
    Happy,
    Idle,
    Hungry,
    Sleepy,
    Focusing,
    /// Anti-death policy: a stat hit 0, so the pet sleeps until the next note.
    Hibernating,
}

impl fmt::Display for PetState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            PetState::Happy => "Happy",
            PetState::Idle => "Idle",
            PetState::Hungry => "Hungry",
            PetState::Sleepy => "Sleepy",
            PetState::Focusing => "Focusing",
            PetState::Hibernating => "Hibernating",
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Stage {
    Hatchling,
    JuniorScribbler,
    ScholarBeast,
    ArchivistSage,
}

impl Stage {
    pub fn for_level(level: u32) -> Self {
        match level {
            0..=4 => Stage::Hatchling,
            5..=14 => Stage::JuniorScribbler,
            15..=29 => Stage::ScholarBeast,
            _ => Stage::ArchivistSage,
        }
    }
}

impl fmt::Display for Stage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Stage::Hatchling => "Egg / Hatchling",
            Stage::JuniorScribbler => "Junior Scribbler",
            Stage::ScholarBeast => "Scholar Beast",
            Stage::ArchivistSage => "Archivist Sage",
        })
    }
}

/// What changed after an action, for user feedback.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Reaction {
    pub satiety_gained: f64,
    pub mood_gained: f64,
    pub xp_gained: u32,
    pub woke_up: bool,
    pub level_up: Option<u32>,
    pub evolved_to: Option<Stage>,
}

#[derive(Debug, Clone)]
pub struct Pet {
    pub name: String,
    pub species: String,
    /// Total accumulated XP.
    pub xp: u32,
    pub satiety: f64,
    pub mood: f64,
    pub last_updated_at: Timestamp,
    pub last_interaction_at: Timestamp,
}

fn clamp_stat(v: f64) -> f64 {
    v.clamp(0.0, STAT_MAX)
}

impl Pet {
    pub fn level(&self) -> u32 {
        1 + self.xp / XP_PER_LEVEL
    }

    /// (XP into the current level, XP needed for the next level).
    pub fn xp_progress(&self) -> (u32, u32) {
        (self.xp % XP_PER_LEVEL, XP_PER_LEVEL)
    }

    pub fn stage(&self) -> Stage {
        Stage::for_level(self.level())
    }

    pub fn is_hibernating(&self) -> bool {
        self.satiety <= 0.0 || self.mood <= 0.0
    }

    /// Apply time-based decay from `last_updated_at` up to `now`.
    pub fn decay_to(&mut self, now: Timestamp) {
        let elapsed = now.signed_duration_since(self.last_updated_at);
        if elapsed <= Duration::zero() {
            return;
        }
        let hours = elapsed.num_milliseconds() as f64 / 3_600_000.0;
        self.satiety = clamp_stat(self.satiety - SATIETY_DECAY_PER_HOUR * hours);
        self.mood = clamp_stat(self.mood - MOOD_DECAY_PER_HOUR * hours);
        self.last_updated_at = now;
    }

    /// Record user activity (used for the 24h-inactivity Sleepy rule).
    pub fn touch(&mut self, at: Timestamp) {
        if at > self.last_interaction_at {
            self.last_interaction_at = at;
        }
    }

    /// A new note was captured: +satiety, +XP, and wakes a hibernating pet.
    pub fn feed_note(&mut self, now: Timestamp) -> Reaction {
        let mut r = Reaction::default();
        if self.is_hibernating() {
            r.woke_up = true;
            self.satiety = self.satiety.max(WAKE_FLOOR);
            self.mood = self.mood.max(WAKE_FLOOR);
        }
        let before = self.satiety;
        self.satiety = clamp_stat(self.satiety + NOTE_SATIETY);
        r.satiety_gained = self.satiety - before;
        self.gain_xp(XP_NOTE, &mut r);
        self.touch(now);
        r
    }

    /// A todo was completed: +mood, +XP.
    pub fn complete_todo(&mut self, now: Timestamp) -> Reaction {
        let mut r = Reaction::default();
        let before = self.mood;
        self.mood = clamp_stat(self.mood + TODO_MOOD);
        r.mood_gained = self.mood - before;
        self.gain_xp(XP_TODO, &mut r);
        self.touch(now);
        r
    }

    /// A focus session ran to completion: +XP.
    pub fn finish_focus(&mut self, at: Timestamp) -> Reaction {
        let mut r = Reaction::default();
        self.gain_xp(XP_FOCUS, &mut r);
        self.touch(at);
        r
    }

    fn gain_xp(&mut self, amount: u32, r: &mut Reaction) {
        let (level, stage) = (self.level(), self.stage());
        self.xp = self.xp.saturating_add(amount);
        r.xp_gained += amount;
        if self.level() > level {
            r.level_up = Some(self.level());
        }
        if self.stage() != stage {
            r.evolved_to = Some(self.stage());
        }
    }

    /// Visual state, highest priority first:
    /// Focusing > Hibernating > Sleepy > Hungry > Happy > Idle.
    pub fn state(&self, now: Timestamp, focusing: bool, cfg: &PetConfig) -> PetState {
        if focusing {
            return PetState::Focusing;
        }
        if self.is_hibernating() {
            return PetState::Hibernating;
        }
        let inactive = now.signed_duration_since(self.last_interaction_at)
            > Duration::hours(INACTIVITY_SLEEP_HOURS);
        if inactive || in_sleep_hours(now.hour(), cfg.sleep_start_hour, cfg.sleep_end_hour) {
            return PetState::Sleepy;
        }
        if self.satiety < HUNGRY_THRESHOLD {
            return PetState::Hungry;
        }
        if self.satiety > HAPPY_THRESHOLD && self.mood > HAPPY_THRESHOLD {
            return PetState::Happy;
        }
        PetState::Idle
    }
}

/// Whether `hour` falls in [start, end), wrapping past midnight (e.g. 22 -> 6).
pub fn in_sleep_hours(hour: u32, start: u32, end: u32) -> bool {
    match start.cmp(&end) {
        std::cmp::Ordering::Equal => false,
        std::cmp::Ordering::Less => hour >= start && hour < end,
        std::cmp::Ordering::Greater => hour >= start || hour < end,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::DateTime;

    fn ts(s: &str) -> Timestamp {
        DateTime::parse_from_rfc3339(s).unwrap()
    }

    fn pet_at(t: Timestamp) -> Pet {
        Pet {
            name: "Bit".into(),
            species: "blob".into(),
            xp: 0,
            satiety: 80.0,
            mood: 80.0,
            last_updated_at: t,
            last_interaction_at: t,
        }
    }

    #[test]
    fn decays_per_hour_and_clamps_at_zero() {
        let t0 = ts("2026-12-07T10:00:00+07:00");
        let mut p = pet_at(t0);
        p.decay_to(t0 + Duration::hours(10));
        assert!((p.satiety - 60.0).abs() < 1e-9);
        assert!((p.mood - 65.0).abs() < 1e-9);
        p.decay_to(t0 + Duration::hours(1000));
        assert_eq!(p.satiety, 0.0);
        assert_eq!(p.mood, 0.0);
    }

    #[test]
    fn decay_ignores_clock_going_backwards() {
        let t0 = ts("2026-12-07T10:00:00+07:00");
        let mut p = pet_at(t0);
        p.decay_to(t0 - Duration::hours(5));
        assert_eq!(p.satiety, 80.0);
        assert_eq!(p.last_updated_at, t0);
    }

    #[test]
    fn rewards_and_caps() {
        let t0 = ts("2026-12-07T10:00:00+07:00");
        let mut p = pet_at(t0);
        let r = p.feed_note(t0);
        assert_eq!(p.satiety, 95.0);
        assert_eq!(r.xp_gained, XP_NOTE);
        let r = p.feed_note(t0);
        assert_eq!(p.satiety, 100.0);
        assert_eq!(r.satiety_gained, 5.0);
        p.complete_todo(t0);
        assert_eq!(p.mood, 100.0);
        p.finish_focus(t0);
        assert_eq!(p.xp, 2 * XP_NOTE + XP_TODO + XP_FOCUS);
    }

    #[test]
    fn level_up_and_evolution() {
        let t0 = ts("2026-12-07T10:00:00+07:00");
        let mut p = pet_at(t0);
        p.xp = 399; // level 4
        assert_eq!(p.stage(), Stage::Hatchling);
        let r = p.feed_note(t0);
        assert_eq!(r.level_up, Some(5));
        assert_eq!(r.evolved_to, Some(Stage::JuniorScribbler));
        assert_eq!(Stage::for_level(15), Stage::ScholarBeast);
        assert_eq!(Stage::for_level(30), Stage::ArchivistSage);
    }

    #[test]
    fn hibernation_and_wake_up() {
        let t0 = ts("2026-12-07T10:00:00+07:00");
        let cfg = PetConfig::default();
        let mut p = pet_at(t0);
        p.decay_to(t0 + Duration::days(60));
        let later = t0 + Duration::days(60);
        assert_eq!(p.state(later, false, &cfg), PetState::Hibernating);
        let r = p.feed_note(later);
        assert!(r.woke_up);
        assert_eq!(p.satiety, WAKE_FLOOR + NOTE_SATIETY);
        assert_eq!(p.mood, WAKE_FLOOR);
        assert_ne!(p.state(later, false, &cfg), PetState::Hibernating);
    }

    #[test]
    fn state_machine() {
        let cfg = PetConfig::default();
        let noon = ts("2026-12-07T12:00:00+07:00");
        let mut p = pet_at(noon);
        assert_eq!(p.state(noon, false, &cfg), PetState::Happy);
        assert_eq!(p.state(noon, true, &cfg), PetState::Focusing);
        p.mood = 50.0;
        assert_eq!(p.state(noon, false, &cfg), PetState::Idle);
        p.satiety = 20.0;
        assert_eq!(p.state(noon, false, &cfg), PetState::Hungry);
        let night = ts("2026-12-07T23:00:00+07:00");
        assert_eq!(p.state(night, false, &cfg), PetState::Sleepy);
        p.satiety = 80.0;
        p.mood = 80.0;
        assert_eq!(p.state(noon + Duration::hours(25), false, &cfg), PetState::Sleepy);
    }

    #[test]
    fn sleep_window_wraps_midnight() {
        assert!(in_sleep_hours(22, 22, 6));
        assert!(in_sleep_hours(3, 22, 6));
        assert!(!in_sleep_hours(6, 22, 6));
        assert!(!in_sleep_hours(12, 22, 6));
        assert!(in_sleep_hours(13, 13, 14));
        assert!(!in_sleep_hours(5, 5, 5));
    }
}
