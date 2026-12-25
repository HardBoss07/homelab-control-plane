// Session cookie auth flow for the console header. Sign in sends the
// daemon API token once to POST /api/auth/login, which trades it for a
// hardened HttpOnly session cookie. A reload restores the cookie state
// from GET /api/auth/session, and Sign Out revokes the session through
// POST /api/auth/logout. Every request uses credentials: same-origin.
// The raw token is never persisted in web storage or cookies, and it is
// cleared from the input after a successful login.

(function () {
  const LOGIN_PATH = "/api/auth/login";
  const SESSION_PATH = "/api/auth/session";
  const LOGOUT_PATH = "/api/auth/logout";
  const HEADER_AUTHORIZATION = "Authorization";
  const BEARER_PREFIX = "Bearer ";
  const TLS_NOTICE_TEXT =
    "Plain HTTP detected. Reach this console over HTTPS, or front it " +
    "with Cloudflare Access, so the API token and the session cookie " +
    "never cross the network unencrypted.";

  // Sign-out scrub list: only these inputs can hold session secrets.
  const SESSION_SENSITIVE_INPUT_IDS = [
    "secret-set-value", "secret-set-key", "secret-set-code", "secret-rotate-key", "secret-rotate-code", "backup-totp", "status-totp", "restore-code", "rollback-code",
  ];

  const tokenLabel = document.getElementById("auth-token-label");
  const tokenInput = document.getElementById("auth-token");
  const signInButton = document.getElementById("auth-signin");
  const statusLine = document.getElementById("auth-status");
  const signOutButton = document.getElementById("auth-signout");
  const tlsNotice = document.getElementById("tls-notice");

  const hl = window.hlCore;
  let authenticated = false;

  function isAuthenticated() {
    return authenticated;
  }

  // Compact signed-in status: the daemon-reported session expiry.
  function expiryText(expiresAt) {
    if (!expiresAt) return "Signed in.";
    const date = new Date(expiresAt * 1000);
    const pad = (value) => String(value).padStart(2, "0");
    return (
      "Signed in. Session expires at " +
      pad(date.getHours()) +
      ":" +
      pad(date.getMinutes()) +
      "."
    );
  }

  function renderSignedOut() {
    authenticated = false;
    tokenLabel.classList.remove("hidden");
    tokenInput.classList.remove("hidden");
    signInButton.classList.remove("hidden");
    statusLine.className = "muted hidden";
    statusLine.textContent = "";
    signOutButton.classList.add("hidden");
  }

  function clearSessionScopedDom() {
    // Scrub the secret inputs before the panel cache reset below.
    for (const id of SESSION_SENSITIVE_INPUT_IDS) {
      const input = document.getElementById(id);
      if (input) input.value = "";
    }
    if (window.hlSecrets && typeof window.hlSecrets.clear === "function")
      window.hlSecrets.clear();
    const fields = document.getElementById("wizard-fields");
    if (fields) fields.replaceChildren();
    const debugJson = document.getElementById("wizard-debug-json");
    if (debugJson) debugJson.textContent = "";
    const debug = document.getElementById("wizard-debug");
    if (debug) debug.classList.add("hidden");
    for (const id of ["wizard-id", "wizard-step"]) {
      const node = document.getElementById(id);
      if (node) node.textContent = "none";
    }
    for (const id of [
      "logs-output",
      "wizard-output",
      "journal-output",
      "status-output",
      "log-result",
      "stream-state",
      "rollback-output",
      "restore-output",
      "secrets-output",
      "password-output",
      "apply-output",
      "backup-output",
      "plan-summary",
      "doctor-health",
    ]) {
      const node = document.getElementById(id);
      if (node) node.textContent = "";
    }
    for (const id of [
      "wizard-pending",
      "stacks-table",
      "presets-table",
      "status-cards",
      "doctor-table",
      "plan-table",
      "secrets-list",
      "routes-output",
    ]) {
      const node = document.getElementById(id);
      if (node) node.replaceChildren();
    }
    for (const id of [
      "log-stack",
      "apply-stack",
      "rollback-stack",
      "restore-stack",
      "journal-stack",
      "restore-snapshot",
      "secret-rotate-stack",
    ]) {
      const select = document.getElementById(id);
      if (!select) continue;
      select.replaceChildren();
      if (id === "restore-snapshot") {
        const latest = document.createElement("option");
        latest.value = "";
        latest.textContent = "latest";
        select.appendChild(latest);
      }
    }
    for (const banner of document.querySelectorAll(".error-banner"))
      banner.remove();
  }

  function renderSignedIn(expiresAt) {
    authenticated = true;
    tokenLabel.classList.add("hidden");
    tokenInput.classList.add("hidden");
    signInButton.classList.add("hidden");
    // Never leave the raw token sitting in the DOM after the grant.
    tokenInput.value = "";
    statusLine.classList.remove("hidden");
    statusLine.className = "ok";
    statusLine.textContent = expiryText(expiresAt);
    signOutButton.classList.remove("hidden");
  }

  // Re-runs the current view after a cookie restore or sign in, because
  // the initial show() ran before authentication was known.
  function refreshCurrentView() {
    const section = document.querySelector("main > section:not(.hidden)");
    if (section && section.id.indexOf("view-") === 0)
      hl.show(section.id.slice(5));
  }

  async function signIn() {
    const value = tokenInput.value.trim();
    if (!value)
      throw hl.validationError("auth-token", "enter the API token first");
    const granted = await hl.api(LOGIN_PATH, {
      method: "POST",
      headers: { [HEADER_AUTHORIZATION]: BEARER_PREFIX + value },
    });
    renderSignedIn(granted.expires_at);
    refreshCurrentView();
    hl.notify(
      "Signed in. The session cookie now authenticates every request.",
      true,
    );
  }

  async function signOut() {
    // Drop in-flight responses so nothing renders after sign out.
    hl.invalidateRequests();
    stopLogsActivity();
    try {
      const result = await hl.api(LOGOUT_PATH, { method: "POST" });
      if (result && result.revoked === true)
        hl.notify("Signed out. The server-side session was revoked.", true);
      else
        hl.notify(
          "Signed out locally. No active server session remained.",
          true,
        );
    } catch (error) {
      if (error && error.status === 401)
        hl.notify(
          "Signed out locally. No active server session remained.",
          true,
        );
      else {
        const summary =
          error && error.status ? "HTTP " + error.status : "network error";
        hl.notify(
          "Local view state cleared, but server-side session revocation failed (" +
            summary +
            ").",
          false,
        );
      }
    } finally {
      renderSignedOut();
      clearSessionScopedDom();
    }
  }

  function stopLogsActivity() {
    const logs = window.hlLogsPanel;
    if (!logs) return;
    if (typeof logs.stopStream === "function") logs.stopStream();
    if (typeof logs.stopAuto === "function") logs.stopAuto();
  }

  function renderTlsNotice() {
    if (window.location.protocol === "http:" && tlsNotice) {
      tlsNotice.textContent = TLS_NOTICE_TEXT;
      tlsNotice.classList.remove("hidden");
    }
  }

  async function restoreSession() {
    try {
      const value = await hl.api(SESSION_PATH);
      if (value.authenticated) {
        renderSignedIn(value.expires_at);
        refreshCurrentView();
      } else {
        renderSignedOut();
      }
    } catch (error) {
      // A 401 is the normal signed-out state. Any other failure falls back
      // to the sign-in form so the operator can retry.
      renderSignedOut();
    }
    renderTlsNotice();
  }

  signInButton.addEventListener("click", () =>
    hl.withBusy(signInButton, signIn),
  );
  signOutButton.addEventListener("click", () =>
    hl.withBusy(signOutButton, signOut),
  );

  window.hlCore.isAuthenticated = isAuthenticated;

  restoreSession();
})();
