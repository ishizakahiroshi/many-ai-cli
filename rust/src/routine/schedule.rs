//! Civil-time routine scheduling, including the Go time.Date ambiguity choice.
use crate::proto::time::Timestamp;
use jiff::{
    ToSpan,
    civil::{Time, Weekday},
    tz::{AmbiguousOffset, Offset},
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Schedule {
    pub kind: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub time: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub timezone: String,
}
pub fn next(schedule: &Schedule, after: Timestamp) -> Result<Option<Timestamp>, String> {
    if schedule.kind == "manual" {
        return Ok(None);
    }
    if !matches!(schedule.kind.as_str(), "daily" | "weekdays") {
        return Err("schedule kind must be manual, daily, or weekdays".into());
    }
    let parts: Vec<_> = schedule.time.split(':').collect();
    let parsed = if parts.len() == 2
        && (1..=2).contains(&parts[0].len())
        && parts[1].len() == 2
        && parts.iter().all(|p| p.bytes().all(|b| b.is_ascii_digit()))
    {
        parts[0]
            .parse::<i8>()
            .ok()
            .zip(parts[1].parse::<i8>().ok())
            .and_then(|(h, m)| Time::new(h, m, 0, 0).ok())
    } else {
        None
    };
    let clock = parsed.ok_or("schedule time must be HH:MM")?;
    if schedule.timezone.is_empty() || schedule.timezone == "Local" {
        return Err("schedule timezone is required".into());
    }
    // The bundled database matches names without regard to case; Go's
    // LoadLocation takes only the exact name, so a differently cased one is
    // unknown here too.
    let zone = jiff::tz::db()
        .get(&schedule.timezone)
        .ok()
        .filter(|zone| zone.iana_name() == Some(schedule.timezone.as_str()))
        .ok_or("unknown schedule timezone")?;
    let after = crate::proto::time::utc(after).map_err(|e| e.to_string())?;
    let first = after.to_zoned_datetime(zone.clone()).date();
    for offset in 0..9 {
        let date = first
            .checked_add(offset.days())
            .map_err(|_| "no next schedule time")?;
        if schedule.kind == "weekdays"
            && matches!(date.weekday(), Weekday::Saturday | Weekday::Sunday)
        {
            continue;
        }
        let wall = date.to_datetime(clock);
        let chosen = match zone.to_ambiguous_timestamp(wall).offset() {
            AmbiguousOffset::Unambiguous { offset } => offset,
            AmbiguousOffset::Gap { .. } => continue,
            AmbiguousOffset::Fold { before, after } => {
                // Go first looks up the wall-clock seconds as though they were UTC.
                // This selects early US and late European fall-back occurrences.
                let as_utc = Offset::UTC
                    .to_timestamp(wall)
                    .map_err(|_| "no next schedule time")?;
                if zone.to_offset(as_utc) == before {
                    before
                } else {
                    after
                }
            }
        };
        let candidate = chosen
            .to_timestamp(wall)
            .map_err(|_| "no next schedule time")?;
        if candidate > after {
            return Ok(Some(
                crate::proto::time::from_utc(candidate).map_err(|e| e.to_string())?,
            ));
        }
    }
    Err("no next schedule time".into())
}
