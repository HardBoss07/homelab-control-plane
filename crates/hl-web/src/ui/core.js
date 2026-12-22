// Shared console helpers: API token, fetch wrapper with structured errors,
// toast notifications, DOM builders, and the confirmation dialog. Loaded
// before every panel script; panels build the DOM with textContent only and
// must never inject raw HTML or attach inline event handlers.

(function () {
  const TOKEN_STORAGE_KEY = "hl-token";
  const HEADER_AUTHORIZATION = "Authorization";
  const HEADER_CONTENT_TYPE = "Content-Type";
  const HEADER_ACTOR = "X-Homelab-Actor";
  const BEARER_PREFIX = "Bearer ";
  const JSON_CONTENT_TYPE = "application/json";
  const TOAST_TTL_MS = 6000;
  const JSON_INDENT_SPACES = 2;
  const MAX_RAW_ERROR_CHARS = 200;
  const TOTP_PATTERN = /^[0-9]{6}$/;
  const DEFAULT_ACTOR = "web";

  const tokenInput = document.getElementById("token");
  const statusLine = document.getElementById("status");
  const toastBox = document.getElementById("toasts");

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

  function notify(message, ok) {
    statusLine.textContent = message;
    statusLine.className = ok ? "ok" : "error";
    const item = el(
      "div",
      ok ? "toast toast-ok" : "toast toast-error",
      message,
    );
    toastBox.appendChild(item);
    window.setTimeout(() => item.remove(), TOAST_TTL_MS);
  }

  function notifyError(error, scope) {
    const hints = [];
    if (error.code) hints.push("code: " + error.code);
    if (error.field) hints.push("field: " + error.field);
    if (error.field) highlightField(error.field, scope);
    const prefix = hints.length ? hints.join(" | ") + " | " : "";
    notify(prefix + error.message, false);
  }

  // Scopes the field lookup to the given container, the visible section, or
  // the whole document so a field name shared by two panels highlights the
  // input in the active view instead of the first match anywhere in the
  // document.
  function highlightField(name, container) {
    for (const node of document.querySelectorAll(".field-error"))
      node.classList.remove("field-error");
    const section = document.querySelector("main > section:not(.hidden)");
    const scope = container || section || document;
    const node =
      scope.querySelector('[data-name="' + name + '"]') ||
      document.getElementById(name);
    if (node) node.classList.add("field-error");
  }

  function el(tag, className, text) {
    const node = document.createElement(tag);
    if (className) node.className = className;
    if (text !== undefined) node.textContent = text;
    return node;
  }

  function displayText(value) {
    if (value === null || value === undefined) return "-";
    if (typeof value === "boolean") return value ? "yes" : "no";
    return String(value);
  }

  function table(columns, rows) {
    const node = el("table", "data-table");
    const head = el("thead");
    const headRow = el("tr");
    for (const column of columns) headRow.appendChild(el("th", "", column));
    head.appendChild(headRow);
    node.appendChild(head);
    const body = el("tbody");
    for (const row of rows) {
      const cells = el("tr");
      for (const cell of row)
        cells.appendChild(el("td", "", displayText(cell)));
      body.appendChild(cells);
    }
    node.appendChild(body);
    return node;
  }

  function print(id, value) {
    document.getElementById(id).textContent =
      typeof value === "string"
        ? value
        : JSON.stringify(value, null, JSON_INDENT_SPACES);
  }

  // Modal confirmation dialog. Each entry in options.fields renders one input;
  // `require` pins the exact value and `totp` enforces six digits. Resolves to
  // a name-to-value map on confirm, or null on cancel.
  function confirmDialog(options) {
    return new Promise((resolve) => {
      const overlay = el("div", "modal-overlay");
      const box = el("div", "modal-box");
      box.appendChild(el("h3", "", options.title || "Confirm this action"));
      if (options.message) box.appendChild(el("p", "muted", options.message));
      const fields = [];
      for (const spec of options.fields || []) {
        box.appendChild(el("label", "", spec.label));
        const input = el("input");
        input.type = spec.type || "text";
        input.autocomplete = "off";
        if (spec.totp) {
          input.classList.add("totp");
          input.inputMode = "numeric";
          input.maxLength = 6;
        }
        box.appendChild(input);
        input.addEventListener("input", () =>
          input.classList.remove("field-error"),
        );
        fields.push({ spec: spec, node: input });
      }
      const row = el("div", "row");
      const confirmButton = el(
        "button",
        "danger",
        options.confirmLabel || "Confirm",
      );
      confirmButton.type = "button";
      const cancelButton = el("button", "secondary", "Cancel");
      cancelButton.type = "button";
      row.appendChild(confirmButton);
      row.appendChild(cancelButton);
      box.appendChild(row);
      overlay.appendChild(box);
      document.body.appendChild(overlay);

      const close = (accepted, values) => {
        overlay.remove();
        resolve(accepted ? values : null);
      };
      confirmButton.addEventListener("click", () => {
        for (const entry of fields) entry.node.classList.remove("field-error");
        const values = {};
        for (const entry of fields) {
          const value = entry.node.value.trim();
          if (
            entry.spec.require !== undefined &&
            value !== entry.spec.require
          ) {
            entry.node.classList.add("field-error");
            notify(
              "The confirmation text must match exactly. Try again.",
              false,
            );
            return;
          }
          if (entry.spec.totp && !TOTP_PATTERN.test(value)) {
            entry.node.classList.add("field-error");
            notify("TOTP codes are exactly 6 digits. Try again.", false);
            return;
          }
          values[entry.spec.name] = value;
        }
        close(true, values);
      });
      cancelButton.addEventListener("click", () => close(false));
      overlay.addEventListener("click", (event) => {
        if (event.target === overlay) close(false);
      });
      const first = fields[0];
      if (first) first.node.focus();
    });
  }

  const refreshers = {};
  function registerRefresher(view, fn) {
    refreshers[view] = fn;
  }

  function show(view) {
    // Clear stale inline errors and the previous status banner so switching
    // tabs never carries an outdated message into the next view.
    for (const node of document.querySelectorAll(".field-error"))
      node.classList.remove("field-error");
    statusLine.textContent = "";
    statusLine.className = "muted";
    for (const section of document.querySelectorAll("main > section")) {
      section.classList.toggle("hidden", section.id !== "view-" + view);
    }
    for (const button of document.querySelectorAll("nav button")) {
      button.classList.toggle("active", button.dataset.view === view);
    }
    const refresher = refreshers[view];
    if (refresher && token()) refresher();
  }

  for (const button of document.querySelectorAll("nav button")) {
    button.addEventListener("click", () => show(button.dataset.view));
  }

  window.hlCore = {
    api: api,
    print: print,
    notify: notify,
    notifyError: notifyError,
    validationError: validationError,
    requireTotp: requireTotp,
    el: el,
    displayText: displayText,
    table: table,
    confirmDialog: confirmDialog,
    registerRefresher: registerRefresher,
    show: show,
    token: token,
    HEADER_ACTOR: HEADER_ACTOR,
    DEFAULT_ACTOR: DEFAULT_ACTOR,
  };
})();
