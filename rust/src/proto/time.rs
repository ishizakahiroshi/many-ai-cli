//! Go-compatible timestamp helpers. Storage/approval use local RFC3339 seconds;
//! JSON time values use RFC3339Nano. Callers must select precision explicitly.
//!
//! Calendar fields come from plain proleptic-Gregorian arithmetic, so Go's
//! display layout keeps years past 9999. jiff answers only the local zone's
//! offset and the bounded `utc` view.
use std::{fmt, sync::OnceLock, time::Duration};
mod clock;
pub use clock::{EarlierTimestamp, Timestamp, UNIX_EPOCH};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TimestampError;
impl fmt::Display for TimestampError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("timestamp is invalid or outside the supported range")
    }
}
impl std::error::Error for TimestampError {}

/// The years the calendar helpers accept: the range they had before, when a
/// calendar crate did this work. Go would print further; nothing real needs it.
const MIN_YEAR: i64 = -262_144;
const MAX_YEAR: i64 = 262_143;

/// One instant's calendar fields at some offset.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Civil {
    pub year: i64,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
    pub nanosecond: u32,
}

/// Days since 1970-01-01 of a proleptic-Gregorian date (Hinnant's algorithm).
fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let y = year - i64::from(month <= 2);
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let m = i64::from(month);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + i64::from(day) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn days_in_month(year: i64, month: u32) -> u32 {
    let leap = year.rem_euclid(4) == 0 && (year.rem_euclid(100) != 0 || year.rem_euclid(400) == 0);
    match month {
        2 if leap => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// Calendar fields of `seconds` since the epoch (already shifted by any
/// offset), or an error outside `MIN_YEAR..=MAX_YEAR`.
fn civil_at(seconds: i64, nanosecond: u32) -> Result<Civil, TimestampError> {
    let days = seconds.div_euclid(86_400);
    let of_day = seconds.rem_euclid(86_400) as u32;
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let year = yoe + era * 400 + i64::from(month <= 2);
    if !(MIN_YEAR..=MAX_YEAR).contains(&year) {
        return Err(TimestampError);
    }
    Ok(Civil {
        year,
        month,
        day,
        hour: of_day / 3_600,
        minute: of_day / 60 % 60,
        second: of_day % 60,
        nanosecond,
    })
}

/// The calendar fields of `time` seen at `offset_seconds` east of UTC.
pub(crate) fn civil(time: Timestamp, offset_seconds: i32) -> Result<Civil, TimestampError> {
    let shifted = time
        .unix_seconds()
        .checked_add(i64::from(offset_seconds))
        .ok_or(TimestampError)?;
    civil_at(shifted, time.subsec_nanos())
}

/// The UTC instant of a calendar date and wall time at `offset_seconds`,
/// rejecting days the month does not have and out-of-range clock fields.
pub(crate) fn from_civil(date: Civil, offset_seconds: i64) -> Result<Timestamp, TimestampError> {
    let Civil {
        year,
        month,
        day,
        hour,
        minute,
        second,
        nanosecond,
    } = date;
    if !(MIN_YEAR..=MAX_YEAR).contains(&year)
        || !(1..=12).contains(&month)
        || day == 0
        || day > days_in_month(year, month)
        || hour > 23
        || minute > 59
        || second > 59
        || nanosecond > 999_999_999
    {
        return Err(TimestampError);
    }
    let seconds = days_from_civil(year, month, day) * 86_400
        + i64::from(hour * 3_600 + minute * 60 + second)
        - offset_seconds;
    Timestamp::from_unix(seconds, nanosecond)
}

/// The same instant as a jiff timestamp. jiff covers the years -9999 to 9999;
/// outside that this is an error.
pub fn utc(time: Timestamp) -> Result<jiff::Timestamp, TimestampError> {
    // `subsec_nanos` is below one second, so it always fits an i32.
    jiff::Timestamp::new(time.unix_seconds(), time.subsec_nanos() as i32)
        .map_err(|_| TimestampError)
}
/// Civil-time scheduling boundary; never converts through OS clock precision.
pub fn from_utc(time: jiff::Timestamp) -> Result<Timestamp, TimestampError> {
    let nanos = time.as_nanosecond();
    let seconds = i64::try_from(nanos.div_euclid(1_000_000_000)).map_err(|_| TimestampError)?;
    Timestamp::from_unix(seconds, nanos.rem_euclid(1_000_000_000) as u32)
}
/// The runtime's local offset at `time`, like Go's time.Local: jiff reads the
/// system zone (`TZ`, then the OS setting) against the IANA rules. Outside
/// jiff's years the nearest instant it has answers (the zone's first or last
/// rule, which is what applies there).
pub fn local_offset_seconds(time: Timestamp) -> i32 {
    let at = utc(time).unwrap_or(if time.unix_seconds() < 0 {
        jiff::Timestamp::MIN
    } else {
        jiff::Timestamp::MAX
    });
    jiff::tz::TimeZone::system().to_offset(at).seconds()
}
/// The local calendar date of `time` in the runtime's zone.
pub fn local_date(time: Timestamp) -> Result<jiff::civil::Date, TimestampError> {
    Ok(utc(time)?
        .to_zoned_datetime(jiff::tz::TimeZone::system())
        .date())
}
/// `time` at the runtime's local offset as RFC 3339 with a numeric offset,
/// `+00:00` on a UTC machine and never `Z`; offset seconds round to the
/// nearest minute. `fraction` adds sub-seconds in groups of three digits
/// (milli-, micro- or nanoseconds, none when zero). This is the text the Hub
/// log lines, lock listings and session registrations have always carried.
fn local_numeric(time: Timestamp, fraction: bool) -> Result<String, TimestampError> {
    numeric_rfc3339(time, local_offset_seconds(time), fraction)
}
fn numeric_rfc3339(time: Timestamp, offset: i32, fraction: bool) -> Result<String, TimestampError> {
    let date = civil(time, offset)?;
    if !(0..=9999).contains(&date.year) {
        return Err(TimestampError);
    }
    let mut out = format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}",
        date.year, date.month, date.day, date.hour, date.minute, date.second
    );
    let nano = date.nanosecond;
    if fraction && nano != 0 {
        if nano % 1_000_000 == 0 {
            out.push_str(&format!(".{:03}", nano / 1_000_000));
        } else if nano % 1_000 == 0 {
            out.push_str(&format!(".{:06}", nano / 1_000));
        } else {
            out.push_str(&format!(".{nano:09}"));
        }
    }
    let minutes = ((offset.unsigned_abs() + 30) / 60).min(24 * 60 - 1);
    out.push(if offset < 0 { '-' } else { '+' });
    out.push_str(&format!("{:02}:{:02}", minutes / 60, minutes % 60));
    Ok(out)
}
/// Local RFC 3339 seconds with a numeric offset (see `local_numeric`).
pub fn format_local_rfc3339_numeric(time: Timestamp) -> Result<String, TimestampError> {
    local_numeric(time, false)
}
/// Local RFC 3339 with grouped sub-seconds, for the Hub's log lines.
pub fn format_local_rfc3339_log(time: Timestamp) -> Result<String, TimestampError> {
    local_numeric(time, true)
}
/// An HTTP date in UTC (IMF-fixdate), such as `Sun, 06 Nov 1994 08:49:37 GMT`.
pub fn format_http_date(time: Timestamp) -> Result<String, TimestampError> {
    const DAYS: [&str; 7] = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"];
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let date = civil(time, 0)?;
    if !(0..=9999).contains(&date.year) {
        return Err(TimestampError);
    }
    // 1970-01-01 was a Thursday.
    let weekday = DAYS[time.unix_seconds().div_euclid(86_400).rem_euclid(7) as usize];
    Ok(format!(
        "{weekday}, {:02} {} {:04} {:02}:{:02}:{:02} GMT",
        date.day,
        MONTHS[date.month as usize - 1],
        date.year,
        date.hour,
        date.minute,
        date.second
    ))
}
/// Format with the runtime's local timezone, like time.Now().Format(RFC3339).
pub fn format_rfc3339(time: Timestamp) -> Result<String, TimestampError> {
    format_with_offset(time, local_offset_seconds(time), false)
}
pub fn format_rfc3339_nano(time: Timestamp) -> Result<String, TimestampError> {
    format_with_offset(time, local_offset_seconds(time), true)
}
/// Deterministic explicit-offset formatter for provider/source timestamps and tests.
/// Zone seconds are truncated to minutes in the suffix, as in Go's RFC3339 layout.
pub fn format_with_offset(
    time: Timestamp,
    offset_seconds: i32,
    nano: bool,
) -> Result<String, TimestampError> {
    // RFC3339 offsets stay under a day, as the serialization boundary requires.
    if offset_seconds.unsigned_abs() >= 86_400 {
        return Err(TimestampError);
    }
    let date = civil(time, offset_seconds)?;
    if !(0..=9999).contains(&date.year) {
        return Err(TimestampError);
    }
    let mut out = format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}",
        date.year, date.month, date.day, date.hour, date.minute, date.second
    );
    if nano && date.nanosecond != 0 {
        out.push('.');
        out.push_str(format!("{:09}", date.nanosecond).trim_end_matches('0'));
    }
    if offset_seconds == 0 {
        out.push('Z');
    } else {
        let minutes = offset_seconds.unsigned_abs() / 60;
        out.push(if offset_seconds / 60 < 0 { '-' } else { '+' });
        out.push_str(&format!("{:02}:{:02}", minutes / 60, minutes % 60));
    }
    Ok(out)
}
/// Match Go's time.Format RFC3339 layouts, including signed/extended years and
/// FixedZone offsets outside RFC3339's parsing range. This is a display layout,
/// not the stricter RFC3339 serialization boundary used by format_with_offset.
pub fn format_go_rfc3339_layout(
    time: Timestamp,
    offset_seconds: i32,
    nano: bool,
) -> Result<String, TimestampError> {
    let offset = Duration::from_secs(u64::from(offset_seconds.unsigned_abs()));
    let local = if offset_seconds < 0 {
        time.checked_sub(offset)
    } else {
        time.checked_add(offset)
    }
    .ok_or(TimestampError)?;
    let date = civil(local, 0)?;
    let year = date.year;
    let mut out = format!(
        "{}{:04}-{:02}-{:02}T{:02}:{:02}:{:02}",
        if year < 0 { "-" } else { "" },
        year.unsigned_abs(),
        date.month,
        date.day,
        date.hour,
        date.minute,
        date.second
    );
    if nano && date.nanosecond != 0 {
        out.push('.');
        out.push_str(format!("{:09}", date.nanosecond).trim_end_matches('0'));
    }
    if offset_seconds == 0 {
        out.push('Z');
    } else {
        // Go determines the sign after truncation to minutes, even for -30s.
        let minutes = offset_seconds / 60;
        let magnitude = minutes.unsigned_abs();
        out.push(if minutes < 0 { '-' } else { '+' });
        out.push_str(&format!("{:02}:{:02}", magnitude / 60, magnitude % 60));
    }
    Ok(out)
}
/// Match time.Parse(RFC3339), including comma fractions, one-digit hours, and
/// its tolerated 24-hour/60-minute numeric offsets. Leap seconds are rejected.
pub fn parse_rfc3339(value: &str) -> Result<Timestamp, TimestampError> {
    parse_rfc3339_with_offset(value).map(|(time, _)| time)
}
/// `parse_rfc3339` that also returns the offset the value was written at.
pub fn parse_rfc3339_with_offset(value: &str) -> Result<(Timestamp, i32), TimestampError> {
    static RE: OnceLock<regex::Regex> = OnceLock::new();
    let re=RE.get_or_init(||regex::Regex::new(r"\A([0-9]{4})-([0-9]{2})-([0-9]{2})T([0-9]{1,2}):([0-9]{2}):([0-9]{2})(?:[.,]([0-9]+))?(Z|[+-][0-9]{2}:[0-9]{2})\z").expect("constant timestamp regex"));
    let c = re.captures(value).ok_or(TimestampError)?;
    let n = |i: usize| c[i].parse::<u32>().map_err(|_| TimestampError);
    let mut nanos = 0u32;
    if let Some(fraction) = c.get(7) {
        let s = fraction.as_str();
        for i in 0..9 {
            nanos = nanos * 10 + u32::from(s.as_bytes().get(i).copied().unwrap_or(b'0') - b'0');
        }
    }
    if n(6)? > 59 {
        return Err(TimestampError);
    }
    let zone = &c[8];
    let offset = if zone == "Z" {
        0
    } else {
        let h = zone[1..3].parse::<i64>().map_err(|_| TimestampError)?;
        let m = zone[4..6].parse::<i64>().map_err(|_| TimestampError)?;
        if h > 24 || m > 60 {
            return Err(TimestampError);
        }
        (h * 3600 + m * 60) * if zone.starts_with('-') { -1 } else { 1 }
    };
    let written = i32::try_from(offset).map_err(|_| TimestampError)?;
    let date = Civil {
        year: i64::from(n(1)?),
        month: n(2)?,
        day: n(3)?,
        hour: n(4)?,
        minute: n(5)?,
        second: n(6)?,
        nanosecond: nanos,
    };
    Ok((from_civil(date, offset)?, written))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(seconds: i64, nanos: u32) -> Timestamp {
        Timestamp::from_unix(seconds, nanos).unwrap()
    }

    // The texts the Hub has always written, from the rules of the calendar
    // crate it used before: sub-seconds in groups of three, a numeric offset
    // rounded to the minute and never `Z`. A run of the old and new code side
    // by side over 157,431 local instants (1970-2200) found no difference.
    #[test]
    fn numeric_rfc3339_keeps_the_grouped_fraction_and_the_numeric_offset() {
        let base = 1_700_000_000;
        for (nanos, offset, fraction, text) in [
            (0, 0, true, "2023-11-14T22:13:20+00:00"),
            (4_000_000, 0, true, "2023-11-14T22:13:20.004+00:00"),
            (
                123_456_000,
                32_400,
                true,
                "2023-11-15T07:13:20.123456+09:00",
            ),
            (
                123_456_700,
                -18_000,
                true,
                "2023-11-14T17:13:20.123456700-05:00",
            ),
            (123_456_700, -18_000, false, "2023-11-14T17:13:20-05:00"),
            (0, 30, false, "2023-11-14T22:13:50+00:01"),
            (0, -29, false, "2023-11-14T22:12:51-00:00"),
            (0, 19_800, false, "2023-11-15T03:43:20+05:30"),
        ] {
            assert_eq!(
                numeric_rfc3339(at(base, nanos), offset, fraction).unwrap(),
                text
            );
        }
    }

    #[test]
    fn http_dates_name_the_weekday_and_month_in_english() {
        assert_eq!(
            format_http_date(at(0, 0)).unwrap(),
            "Thu, 01 Jan 1970 00:00:00 GMT"
        );
        assert_eq!(
            format_http_date(at(784_111_777, 999_999_999)).unwrap(),
            "Sun, 06 Nov 1994 08:49:37 GMT"
        );
        assert_eq!(
            format_http_date(at(-62_135_596_800, 0)).unwrap(),
            "Mon, 01 Jan 0001 00:00:00 GMT"
        );
        assert!(format_http_date(at(253_402_300_800, 0)).is_err());
    }

    #[test]
    fn calendar_arithmetic_knows_leap_days_and_the_old_year_range() {
        let day = |year, month, day| Civil {
            year,
            month,
            day,
            hour: 0,
            minute: 0,
            second: 0,
            nanosecond: 0,
        };
        assert_eq!(
            from_civil(day(2024, 2, 29), 0).unwrap().unix_seconds(),
            1_709_164_800
        );
        assert!(from_civil(day(2026, 2, 29), 0).is_err());
        assert!(from_civil(day(1900, 2, 29), 0).is_err());
        assert!(from_civil(day(2000, 2, 29), 0).is_ok());
        assert!(from_civil(day(2026, 4, 31), 0).is_err());
        let far = from_civil(day(262_143, 12, 31), 0).unwrap();
        assert_eq!(civil(far, 0).unwrap(), day(262_143, 12, 31));
        assert!(from_civil(day(262_144, 1, 1), 0).is_err());
        assert!(civil(at(i64::MAX, 0), 0).is_err());
    }

    #[test]
    fn a_parsed_value_keeps_the_offset_it_was_written_at() {
        let (time, offset) = parse_rfc3339_with_offset("2026-10-05T01:02:03.5+09:30").unwrap();
        assert_eq!(
            (time.unix_seconds(), time.subsec_nanos(), offset),
            (1_791_127_923, 500_000_000, 34_200)
        );
        let (_, offset) = parse_rfc3339_with_offset("2026-10-05T01:02:03-05:00").unwrap();
        assert_eq!(offset, -18_000);
        assert!(parse_rfc3339_with_offset("2026-10-05 01:02:03Z").is_err());
    }
}
