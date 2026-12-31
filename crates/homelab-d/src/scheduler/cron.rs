//! Five-field cron matching against the current UTC minute.

use super::{SECONDS_PER_DAY, SECONDS_PER_HOUR, SECONDS_PER_MINUTE};

const MINUTES_PER_HOUR: u64 = 60;
const DAYS_PER_WEEK: u64 = 7;
/// Weekday of the Unix epoch, where Sunday is 0.
const EPOCH_WEEKDAY: u64 = 4;
const CRON_FIELDS: usize = 5;
const MINUTE_MIN: u64 = 0;
const MINUTE_MAX: u64 = 59;
const HOUR_MIN: u64 = 0;
const HOUR_MAX: u64 = 23;
const DAY_MIN: u64 = 1;
const DAY_MAX: u64 = 31;
const MONTH_MIN: u64 = 1;
const MONTH_MAX: u64 = 12;
const WEEKDAY_MIN: u64 = 0;
const WEEKDAY_MAX: u64 = 6;

// Civil-date constants for Howard Hinnant's days-from-epoch algorithm.
const CIVIL_EPOCH: i64 = 719_468;
const DAYS_PER_ERA: i64 = 146_097;
const ERA_DAYS_BEFORE: i64 = 146_096;
const DAYS_PER_400_YEARS: i64 = 146_096;
const DAYS_PER_100_YEARS: i64 = 36_524;
const DAYS_PER_4_YEARS: i64 = 1_460;
const DAYS_PER_YEAR: i64 = 365;
const YEARS_PER_ERA: i64 = 400;
const MONTH_SHIFT: i64 = 3;
const MONTH_CYCLE_DAYS: i64 = 153;
const MONTH_CYCLE_SHIFT: i64 = 2;
const MONTH_CYCLE_LENGTH: i64 = 5;
const MONTHS_IN_YEAR: i64 = 12;
const FEBRUARY: i64 = 2;
const MONTH_PART_THRESHOLD: i64 = 10;
const DAY_OFFSET: i64 = 1;
/// Bound for searching the next matching minute (covers leap-day schedules).
const MAX_SCAN_MINUTES: u64 = DAYS_PER_WEEK * 366 * 24 * 60;

/// Returns true when `expression` matches the UTC minute containing `timestamp`.
#[must_use]
pub fn is_due(expression: &str, timestamp: u64) -> bool {
    let fields: Vec<&str> = expression.split_whitespace().collect();
    if fields.len() != CRON_FIELDS {
        tracing::warn!(%expression, "unrecognized update schedule");
        return false;
    }
    matches_fields(&fields, timestamp)
}

/// Returns the first matching UTC minute strictly after `timestamp`.
#[must_use]
pub fn next_due_after(expression: &str, timestamp: u64) -> Option<u64> {
    let fields: Vec<&str> = expression.split_whitespace().collect();
    if fields.len() != CRON_FIELDS {
        return None;
    }
    let mut candidate = timestamp
        .checked_div(SECONDS_PER_MINUTE)?
        .checked_add(1)?
        .checked_mul(SECONDS_PER_MINUTE)?;
    for _ in 0..MAX_SCAN_MINUTES {
        if matches_fields(&fields, candidate) {
            return Some(candidate);
        }
        candidate = candidate.checked_add(SECONDS_PER_MINUTE)?;
    }
    None
}

fn matches_fields(fields: &[&str], timestamp: u64) -> bool {
    let (minute, hour, day, month, weekday) = utc_parts(timestamp);
    field_matches(fields[0], minute, MINUTE_MIN, MINUTE_MAX)
        && field_matches(fields[1], hour, HOUR_MIN, HOUR_MAX)
        && field_matches(fields[3], month, MONTH_MIN, MONTH_MAX)
        && day_matches(fields[2], fields[4], day, weekday)
}

fn utc_parts(timestamp: u64) -> (u64, u64, u64, u64, u64) {
    let days = timestamp / SECONDS_PER_DAY;
    let seconds_of_day = timestamp % SECONDS_PER_DAY;
    let minute = (seconds_of_day / SECONDS_PER_MINUTE) % MINUTES_PER_HOUR;
    let hour = seconds_of_day / SECONDS_PER_HOUR;
    let (_, month, day) = civil_from_days(days as i64);
    let weekday = (days + EPOCH_WEEKDAY) % DAYS_PER_WEEK;
    (minute, hour, day as u64, month as u64, weekday)
}

fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let shifted = days + CIVIL_EPOCH;
    let era = if shifted >= 0 {
        shifted
    } else {
        shifted - ERA_DAYS_BEFORE
    } / DAYS_PER_ERA;
    let day_of_era = shifted - era * DAYS_PER_ERA;
    let year_of_era = (day_of_era - day_of_era / DAYS_PER_4_YEARS
        + day_of_era / DAYS_PER_100_YEARS
        - day_of_era / DAYS_PER_400_YEARS)
        / DAYS_PER_YEAR;
    let year = year_of_era + era * YEARS_PER_ERA;
    let day_of_year = day_of_era
        - (DAYS_PER_YEAR * year_of_era + year_of_era / DAYS_PER_4_YEARS
            - year_of_era / DAYS_PER_100_YEARS);
    let month_part = (MONTH_CYCLE_LENGTH * day_of_year + MONTH_CYCLE_SHIFT) / MONTH_CYCLE_DAYS;
    let day = day_of_year
        - (MONTH_CYCLE_DAYS * month_part + MONTH_CYCLE_SHIFT) / MONTH_CYCLE_LENGTH
        + DAY_OFFSET;
    let month = if month_part < MONTH_PART_THRESHOLD {
        month_part + MONTH_SHIFT
    } else {
        month_part - (MONTHS_IN_YEAR - MONTH_SHIFT)
    };
    (year + i64::from(month <= FEBRUARY), month, day)
}

fn day_matches(day_field: &str, weekday_field: &str, day: u64, weekday: u64) -> bool {
    match (day_field == "*", weekday_field == "*") {
        (true, true) => true,
        (true, false) => field_matches(weekday_field, weekday, WEEKDAY_MIN, WEEKDAY_MAX),
        (false, true) => field_matches(day_field, day, DAY_MIN, DAY_MAX),
        (false, false) => {
            field_matches(day_field, day, DAY_MIN, DAY_MAX)
                || field_matches(weekday_field, weekday, WEEKDAY_MIN, WEEKDAY_MAX)
        }
    }
}

fn field_matches(field: &str, value: u64, min: u64, max: u64) -> bool {
    field
        .split(',')
        .any(|term| term_matches(term, value, min, max))
}

fn term_matches(term: &str, value: u64, min: u64, max: u64) -> bool {
    let (range, step, has_step) = match term.split_once('/') {
        Some((range, step)) => match step.parse::<u64>() {
            Ok(step) if step > 0 => (range, step, true),
            _ => return false,
        },
        None => (term, 1, false),
    };
    let (start, end) = match range {
        "*" => (min, max),
        _ => match range.split_once('-') {
            Some((start, end)) => match (start.parse(), end.parse()) {
                (Ok(start), Ok(end)) => (start, end),
                _ => return false,
            },
            None => match range.parse() {
                Ok(value) if has_step => (value, max),
                Ok(value) => (value, value),
                Err(_) => return false,
            },
        },
    };
    if start > end || value < start || value > end {
        return false;
    }
    (value - start).is_multiple_of(step)
}
