// Shared console core, transport half: the session-cookie fetch wrapper
// with structured errors, and TOTP validation. Loaded before core/dom.js,
// which adds DOM helpers, toasts, and navigation on top of this object.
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

  function buildInit(options) {
    const init = Object.assign(
      { credentials: "same-origin", headers: {}, redirect: "manual" },
      options || {},
    );
    if (init.redirect === undefined) init.redirect = "manual";
    if (init.passive === true) init.headers[HEADER_PASSIVE] = "1";
    delete init.passive;
    if (init.body && !init.headers[HEADER_CONTENT_TYPE]) {
      init.headers[HEADER_CONTENT_TYPE] = JSON_CONTENT_TYPE;
    }
    return init;
  }

  // Keeps the local session expiry in step with active responses.
  function updateSlidExpiry(response) {
    const slidExpiry = Number(response.headers.get(HEADER_SESSION_EXPIRES));
    if (
      Number.isFinite(slidExpiry) &&
      slidExpiry > 0 &&
      typeof window.hlCore.updateSessionExpiry === "function"
    ) {
      window.hlCore.updateSessionExpiry(slidExpiry);
    }
  }

  function parseResponseBody(text) {
    try {
      return text ? JSON.parse(text) : {};
    } catch (error) {
      return {};
    }
  }

  function responseFailure(response, data, text) {
    const message =
      data.error ||
      parseErrorBody(response, text, response.status) ||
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
    // The apply conflict body carries the active job id so the console
    // can follow the in-flight job instead of failing on the conflict.
    failure.active_job_id = data.active_job_id || null;
    return failure;
  }

  // One fetch wrapper for every console request: the same-origin
  // credentials flag lets the hardened session cookie authenticate each
  // call, and every non-2xx body is parsed once into the six-key
  // structured error shape (error, code, field, title, detail,
  // remediation) that the banner renderer consumes.
  async function api(path, options) {
    const response = await fetch(path, buildInit(options));
    if (response.type === "opaqueredirect") throw cloudflareAccessError();
    updateSlidExpiry(response);
    const text = await response.text();
    const data = parseResponseBody(text);
    if (!response.ok) throw responseFailure(response, data, text);
    return data;
  }

  function cloudflareAccessError() {
    const failure = new Error("Cloudflare Access session expired.");
    failure.code = "cloudflare_access_required";
    failure.title = "Cloudflare Access session expired";
    failure.detail = "The request was redirected by Cloudflare Access.";
    failure.remediation =
      "Your Cloudflare Access session expired. Reload the page to re-authenticate.";
    failure.status = 401;
    return failure;
  }

  // Structured fallback for non-JSON bodies. Raw HTML from an upstream
  // Cloudflare challenge or error page is never passed through verbatim:
  // the helper maps it to one plain-language line instead. Exported on
  // window.hlCore as parseErrorBody(response, text, status) -> string|null.
  function parseErrorBody(response, text, status) {
    const mitigated = response.headers.get("cf-mitigated");
    if (mitigated && mitigated.toLowerCase() === "challenge") {
      return (
        "Cloudflare security challenge blocked this request (HTTP " +
        status +
        "). Reload the page or check Cloudflare Bot/WAF settings."
      );
    }
    const contentType = (
      response.headers.get("content-type") || ""
    ).toLowerCase();
    if (contentType.indexOf(JSON_CONTENT_TYPE) !== -1) {
      // JSON bodies are parsed by the caller into data.error; nothing safe
      // to surface from a non-JSON-shaped JSON body.
      return null;
    }
    const head = text.trim().toLowerCase();
    if (
      contentType.indexOf("text/html") !== -1 ||
      head.startsWith("<!doctype") ||
      head.startsWith("<html")
    ) {
      return (
        "Upstream returned HTTP " +
        status +
        " HTML error page (possible proxy or tunnel issue)."
      );
    }
    return text.slice(0, MAX_RAW_ERROR_CHARS) || null;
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
    parseErrorBody: parseErrorBody,
    HEADER_ACTOR: HEADER_ACTOR,
    DEFAULT_ACTOR: DEFAULT_ACTOR,
  };
})();
