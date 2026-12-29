use hl_core::terminal_config::{
    SEVERITY_DEBUG, SEVERITY_ERROR, SEVERITY_INFO, SEVERITY_TRACE, SEVERITY_WARN,
};

/// Ordered log severity. `Trace` is the lowest threshold.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Severity {
    Trace,
    Debug,
    Info,
    Warn,
    Error,
}

impl Severity {
    /// Parses a case-insensitive severity label.
    #[must_use]
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_uppercase().as_str() {
            "TRACE" | "TRC" => Some(Self::Trace),
            "DEBUG" | "DBG" => Some(Self::Debug),
            "INFO" | "INF" | "INFORMATION" => Some(Self::Info),
            "WARN" | "WARNING" | "WRN" => Some(Self::Warn),
            "ERROR" | "ERR" | "FATAL" | "CRIT" | "CRITICAL" => Some(Self::Error),
            _ => None,
        }
    }

    /// Returns the canonical uppercase label.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Trace => "TRACE",
            Self::Debug => "DEBUG",
            Self::Info => "INFO",
            Self::Warn => "WARN",
            Self::Error => "ERROR",
        }
    }

    /// Returns the ANSI color code used for the severity label.
    #[must_use]
    pub const fn color_code(self) -> u8 {
        match self {
            Self::Trace => SEVERITY_TRACE,
            Self::Debug => SEVERITY_DEBUG,
            Self::Info => SEVERITY_INFO,
            Self::Warn => SEVERITY_WARN,
            Self::Error => SEVERITY_ERROR,
        }
    }
}
