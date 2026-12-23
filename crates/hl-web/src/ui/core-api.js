// Shared console core, transport half: API token storage, the fetch wrapper
// with structured errors, and TOTP validation. Loaded before core-dom.js,
// which adds the DOM builders, toasts, and navigation on top of this object.

(function () {
  const TOKEN_STORAGE_KEY = "hl-token";
  const HEADER_AUTHORIZATION = "Authorization";
  const HEADER_CONTENT_TYPE = "Content-Type";
  const HEADER_ACTOR = "X-Homelab-Actor";
  const BEARER_PREFIX = "Bearer ";
  const JSON_CONTENT_TYPE = "application/json";
  const MAX_RAW_ERROR_CHARS = 200;
  const TOTP_PATTERN = /^[0-9]{6}$/;
  const DEFAULT_ACTOR = "web";

  const tokenInput = document.getElementById("token");

  const stored = sessionStorage.getItem(TOKEN_STORAGE_KEY);
  if (stored) tokenInput.value = stored;
  tokenInput.addEventListener("change", () =>
    sessionStorage.setItem(TOKEN_STORAGE_KEY, tokenInput.value),
  );

  for (const input of document.querySelectorAll("input.totp")) {
    input.maxLength = 6;
    input.inputMode = "numeric";
  }

  function token() {
    return tokenInput.value.trim();
  }

  async function api(path, options) {
    const init = Object.assign({ headers: {} }, options || {});
    init.headers = Object.assign(
      { [HEADER_AUTHORIZATION]: BEARER_PREFIX + token() },
      init.headers,
    );
    if (init.body && !init.headers[HEADER_CONTENT_TYPE]) {
      init.headers[HEADER_CONTENT_TYPE] = JSON_CONTENT_TYPE;
    }
    const response = await fetch(path, init);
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
    token: token,
    HEADER_ACTOR: HEADER_ACTOR,
    DEFAULT_ACTOR: DEFAULT_ACTOR,
  };
})();
