//! Password-free healthcheck commands for database engine images.

use hl_inspect::DatabaseEngine;

/// Returns the shell healthcheck command and start period for a database engine.
///
/// The command never places a password on argv. Engines without an established
/// password-free probe return `None`, so the service joins the per-stack network
/// but is never gated on `service_healthy`.
#[must_use]
pub fn engine_healthcheck(engine: DatabaseEngine) -> Option<(&'static str, &'static str)> {
    match engine {
        DatabaseEngine::Postgres => Some(("pg_isready -U \"${POSTGRES_USER:-postgres}\"", "60s")),
        DatabaseEngine::Mariadb => Some(("healthcheck.sh --connect --innodb_initialized", "60s")),
        DatabaseEngine::Redis => Some(("redis-cli ping", "30s")),
        DatabaseEngine::Mysql => None,
    }
}
