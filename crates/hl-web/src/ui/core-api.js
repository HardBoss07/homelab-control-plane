// Shared console core, transport half: the session-cookie fetch wrapper
// with structured errors, and TOTP validation. Loaded before core-dom.js,
// which adds the DOM builders, toasts, and navigation on top of this object.
// Authentication rides on the HttpOnly session cookie granted by
// POST /api/auth/login. The raw API token never enters this module, and
// no request path persists it in cookies, web storage, or the DOM.

(function () {
  const HEADER_CONTENT_TYPE = "Content-Type";
  const HEADER_ACTOR = "X-Homelab-Actor";
  const HEADER_PASSIVE = "X-Homelab-Passive";
  const HEADER_SESSION_EXPIRES = "x-homelab-session-expires";
  const JSON_CONTENT_TYPE = "application/json";
  const MAX_RAW_ERROR_CHARS = 200;
  const TOTP_PATTERN = /^[0-9]{6}$/;
  const DEFAULT_ACTOR = "web";

  for (const input of document.querySelectorAll("input.totp")) {
    input.maxLength = 6;
    input.inputMode = "numeric";
  }

  // One fetch wrapper for every console request: the same-origin
  // credentials flag lets the hardened session cookie authenticate each
  // call, and every non-2xx body is parsed once into the six-key
  // structured error shape (error, code, field, title, detail,
  // remediation) that the banner renderer consumes.
  async function api(path, options) {
    const init = Object.assign(
      { credentials: "same-origin", headers: {} },
      options || {},
    );
    if (init.passive === true) init.headers[HEADER_PASSIVE] = "1";
    delete init.passive;
    if (init.body && !init.headers[HEADER_CONTENT_TYPE]) {
      init.headers[HEADER_CONTENT_TYPE] = JSON_CONTENT_TYPE;
    }
    const response = await fetch(path, init);
    // Active authenticated responses carry the slid session expiry so the
    // header timestamp tracks the refreshed 30-minute inactivity window.
    const slidExpiry = Number(response.headers.get(HEADER_SESSION_EXPIRES));
    if (
      Number.isFinite(slidExpiry) &&
      slidExpiry > 0 &&
      typeof window.hlCore.updateSessionExpiry === "function"
    ) {
      window.hlCore.updateSessionExpiry(slidExpiry);
    }
    const text = await response.text();
    let data;
    try {
      data = text ? JSON.parse(text) : {};
    } catch (error) {
      data = {};
    }
    if (!response.ok) {
      const message =
        data.error ||
        text.slice(0, MAX_RAW_ERROR_CHARS) ||
        response.status + " " + response.statusText;
      const failure = new Error(message);
      failure.code = data.code || null;
      failure.field = data.field || null;
      // The server sends every non-2xx body with the full six-key schema,
      // so the banner renderer can show title, redacted detail, and the
      // remediation instead of a bare message line.
      failure.title = data.title || null;
      failure.detail = data.detail || null;
      failure.remediation = data.remediation || null;
      failure.status = response.status;
      throw failure;
    }
    return data;
  }

  // Builds a client-side failure with the same shape the server sends back so
  // notifyError can highlight the offending field.
  function validationError(field, message) {
    const failure = new Error(message);
    failure.code = "validation_failed";
    failure.field = field;
    return failure;
  }

  function requireTotp(value) {
    const code = String(value).trim();
    if (!TOTP_PATTERN.test(code))
      throw validationError("totp", "a 6-digit TOTP code is required");
    return code;
  }

  window.hlCore = {
    api: api,
    validationError: validationError,
    requireTotp: requireTotp,
    HEADER_ACTOR: HEADER_ACTOR,
    DEFAULT_ACTOR: DEFAULT_ACTOR,
  };
})();
