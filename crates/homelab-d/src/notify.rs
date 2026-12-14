//! Minimal `sd_notify` client for systemd readiness and watchdog pings.

use std::time::Duration;

/// Sends `READY=1` to the service manager after startup.
#[must_use]
pub fn ready() -> bool {
    notify("READY=1")
}

/// Parses `WATCHDOG_USEC` into half the configured watchdog period.
///
/// systemd expects a ping at least once per `WatchdogSec`. Half the interval
/// leaves room for scheduler jitter.
#[must_use]
pub fn watchdog_period_usec(value: Option<&str>) -> Option<Duration> {
    let micros = value?.trim().parse::<u64>().ok()?;
    (micros > 1).then(|| Duration::from_micros(micros / 2))
}

/// Sends `WATCHDOG=1` at half the configured watchdog interval until exit.
pub async fn watchdog() {
    let Ok(raw) = std::env::var("WATCHDOG_USEC") else {
        return;
    };
    let Some(period) = watchdog_period_usec(Some(&raw)) else {
        return;
    };
    let mut ticker = tokio::time::interval(period);
    loop {
        ticker.tick().await;
        // shortcut: abstract-namespace NOTIFY_SOCKET is not covered; systemd on a
        // host uses a filesystem socket. Upgrade with socket_addr support if needed.
        if !notify("WATCHDOG=1") {
            return;
        }
    }
}

/// Sends one datagram to `NOTIFY_SOCKET`. Returns false when unset or failing.
#[cfg(unix)]
#[must_use]
pub fn notify(payload: &str) -> bool {
    use std::os::unix::net::UnixDatagram;

    let Some(socket_path) = std::env::var_os("NOTIFY_SOCKET") else {
        return false;
    };
    let Ok(socket) = UnixDatagram::unbound() else {
        return false;
    };
    socket.send_to(payload.as_bytes(), socket_path).is_ok()
}

/// Not under systemd on non-Unix hosts.
#[cfg(not(unix))]
#[must_use]
pub fn notify(_payload: &str) -> bool {
    false
}
