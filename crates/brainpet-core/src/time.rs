use chrono::{DateTime, FixedOffset, Local, SecondsFormat, Timelike};

/// All timestamps are local time with an explicit UTC offset (ISO-8601 / RFC 3339).
pub type Timestamp = DateTime<FixedOffset>;

/// Current local time, truncated to whole seconds so stored and in-memory values match.
pub fn now() -> Timestamp {
    let t = Local::now().fixed_offset();
    t.with_nanosecond(0).unwrap_or(t)
}

/// Format a timestamp for storage, e.g. `2026-12-07T09:30:00+07:00`.
pub fn format_ts(t: &Timestamp) -> String {
    t.to_rfc3339_opts(SecondsFormat::Secs, false)
}
