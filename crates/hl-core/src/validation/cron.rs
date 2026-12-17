//! Five-field cron expression validation with numeric ranges.

use crate::error::{CoreError, CoreResult};

const CRON_FIELD_COUNT: usize = 5;
const CRON_MINUTE_RANGE: (u32, u32) = (0, 59);
const CRON_HOUR_RANGE: (u32, u32) = (0, 23);
const CRON_DAY_OF_MONTH_RANGE: (u32, u32) = (1, 31);
const CRON_MONTH_RANGE: (u32, u32) = (1, 12);
const CRON_DAY_OF_WEEK_RANGE: (u32, u32) = (0, 6);

/// Validates a five-field cron expression with numeric ranges.
pub fn validate_cron(expression: &str) -> CoreResult<()> {
    let fields: Vec<&str> = expression.split_whitespace().collect();
    if fields.len() != CRON_FIELD_COUNT {
        return Err(invalid("cron expression must have exactly five fields"));
    }
    for (field, (min, max)) in fields.iter().zip([
        CRON_MINUTE_RANGE,
        CRON_HOUR_RANGE,
        CRON_DAY_OF_MONTH_RANGE,
        CRON_MONTH_RANGE,
        CRON_DAY_OF_WEEK_RANGE,
    ]) {
        for term in field.split(',') {
            validate_cron_term(term, min, max)?;
        }
    }
    Ok(())
}

fn validate_cron_term(term: &str, min: u32, max: u32) -> CoreResult<()> {
    if term.is_empty() {
        return Err(invalid("cron field contains an empty term"));
    }
    let range = match term.split_once('/') {
        Some((range, step)) => {
            let step: u32 = step
                .parse()
                .map_err(|_| invalid("cron step must be a number"))?;
            if step == 0 {
                return Err(invalid("cron step must be greater than zero"));
            }
            range
        }
        None => term,
    };
    if range == "*" {
        return Ok(());
    }
    let (start, end) = match range.split_once('-') {
        Some((start, end)) => (
            parse_cron_number(start, min, max)?,
            parse_cron_number(end, min, max)?,
        ),
        None => {
            let value = parse_cron_number(range, min, max)?;
            (value, value)
        }
    };
    if start > end {
        return Err(invalid("cron range start must not exceed its end"));
    }
    Ok(())
}

fn parse_cron_number(raw: &str, min: u32, max: u32) -> CoreResult<u32> {
    let value: u32 = raw
        .parse()
        .map_err(|_| invalid("cron value must be a number"))?;
    if !(min..=max).contains(&value) {
        return Err(invalid(format!("cron value must be {min}-{max}")));
    }
    Ok(value)
}

fn invalid(message: impl Into<String>) -> CoreError {
    CoreError::Validation(message.into())
}
