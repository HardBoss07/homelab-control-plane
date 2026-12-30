// Rolling session activity controller: tracks the daemon-reported expiry,
// signs the console out when the 30-minute idle window lapses, and sends a
// throttled active session read on local user interactions. Passive polls
// never call into this module.

window.hlAuthActivity = function (deps) {
  const SESSION_PATH = "/api/auth/session";
  const ACTIVITY_PING_MS = 60 * 1000;
  const EXPIRY_CHECK_MAX_MS = 2147483647;
  let expiryTimer = null;
  let lastActivityPing = 0;

  function stop() {
    if (expiryTimer !== null) {
      window.clearTimeout(expiryTimer);
      expiryTimer = null;
    }
  }

  function checkExpiry() {
    expiryTimer = null;
    if (!deps.isAuthenticated()) return;
    const current = deps.getExpiresAt();
    if (typeof current !== "number") return;
    if (Date.now() >= current * 1000) {
      deps.expired();
      return;
    }
    schedule();
  }

  function schedule() {
    stop();
    const expiresAt = deps.getExpiresAt();
    if (!deps.isAuthenticated() || typeof expiresAt !== "number") return;
    const remaining = expiresAt * 1000 - Date.now();
    const delay = Math.min(
      Math.max(remaining, 0) + 250,
      EXPIRY_CHECK_MAX_MS,
    );
    expiryTimer = window.setTimeout(checkExpiry, delay);
  }

  function updateExpiry(expiresAt) {
    if (!deps.isAuthenticated() || typeof expiresAt !== "number") return;
    deps.setExpiresAt(expiresAt);
    deps.showExpiry(expiresAt);
    schedule();
  }

  function start(expiresAt) {
    lastActivityPing = Date.now();
    deps.setExpiresAt(expiresAt);
    schedule();
  }

  function reset() {
    stop();
    lastActivityPing = 0;
  }

  function handleActivityResponse(value) {
    if (value && value.authenticated === false) deps.expired();
    else if (value && value.authenticated) updateExpiry(value.expires_at);
  }

  // Local pointer and keyboard interactions count as user-initiated
  // activity. A throttled active session read slides the server window and
  // refreshes the displayed expiry, while passive polls stay non-sliding.
  function noteUserActivity() {
    if (!deps.isAuthenticated()) return;
    const now = Date.now();
    if (now - lastActivityPing < ACTIVITY_PING_MS) return;
    lastActivityPing = now;
    deps
      .api(SESSION_PATH)
      .then(handleActivityResponse)
      .catch((error) => {
        if (error && error.status === 401) deps.expired();
      });
  }

  window.addEventListener("pointerdown", noteUserActivity, { passive: true });
  window.addEventListener("keydown", noteUserActivity, { passive: true });

  return {
    updateExpiry: updateExpiry,
    start: start,
    reset: reset,
    stop: stop,
  };
};
