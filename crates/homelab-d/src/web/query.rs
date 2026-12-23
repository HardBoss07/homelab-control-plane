//! Shared query parsing and validation helpers for console filter endpoints.

use hl_log::SearchMode;

use super::ApiError;

/// Parses an optional search mode, defaulting to regex when absent.
pub(super) fn parse_search_mode(raw: Option<&str>) -> Result<SearchMode, ApiError> {
    match raw {
        None => Ok(SearchMode::Regex),
        Some(raw) => SearchMode::parse(raw)
            .ok_or_else(|| ApiError::bad_request(format!("unknown search mode '{raw}'"))),
    }
}

/// Validates an optional stack filter name when present.
pub(super) fn validate_optional_stack(stack: Option<&str>) -> Result<(), ApiError> {
    if let Some(stack) = stack
        && !hl_core::is_valid_stack_name(stack)
    {
        return Err(ApiError::bad_request(format!(
            "invalid stack name '{stack}'"
        )));
    }
    Ok(())
}
