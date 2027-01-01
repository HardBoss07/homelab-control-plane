//! Command failure error carrying the subprocess exit code for CI summaries.

use std::fmt;

#[derive(Debug)]
pub struct CommandFailed {
    pub message: String,
    pub exit_code: Option<i32>,
}

impl CommandFailed {
    pub fn new(message: String, exit_code: Option<i32>) -> Self {
        Self { message, exit_code }
    }

    pub fn code(&self) -> i32 {
        self.exit_code.unwrap_or(1)
    }
}

impl fmt::Display for CommandFailed {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for CommandFailed {}
