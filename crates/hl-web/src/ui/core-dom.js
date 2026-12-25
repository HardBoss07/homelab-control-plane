// Shared console core, DOM half: one toast at a time, tab-scoped error
// banners, DOM builders, field highlighting, the confirmation dialog, and
// view switching. Loaded right after core-api.js, which creates
// window.hlCore; this file adds the remaining surface to that object.

(function () {
  const TOAST_TTL_MS = 6000;
  const JSON_INDENT_SPACES = 2;
  const TOTP_PATTERN = /^[0-9]{6}$/;

  const statusLine = document.getElementById("status");
  const toastBox = document.getElementById("toasts");
  let toastNode = null;
  let toastTimer = null;

  // One toast at a time: every notify() rewrites the same node instead of
  // stacking, so a burst of refreshes never leaves a wall of toasts. The
  // status line keeps the latest message as a plain-text fallback.
  function notify(message, ok) {
    statusLine.textContent = message;
    statusLine.className = ok ? "ok" : "error";
    if (!toastNode) {
      toastNode = el("div", "toast");
      toastBox.appendChild(toastNode);
    }
    toastNode.className = ok ? "toast toast-ok" : "toast toast-error";
    toastNode.textContent = message;
    if (toastTimer !== null) window.clearTimeout(toastTimer);
    toastTimer = window.setTimeout(() => {
      toastNode.textContent = "";
      toastTimer = null;
    }, TOAST_TTL_MS);
  }

  // Renders a structured failure exactly once, as a banner inside the
  // visible section the error came from: title, redacted detail, and
  // remediation, each its own line built with textContent only. Reporting
  // another failure replaces the banner instead of stacking a second one,
  // so errors never bleed across tabs and never double-render.
  function notifyError(error, scope) {
    if (error.field) highlightField(error.field, scope);
    const section = document.querySelector("main > section:not(.hidden)");
    if (!section) {
      notify(error.message || "Request failed.", false);
      return;
    }
    for (const stale of section.querySelectorAll(".error-banner"))
      stale.remove();
    const banner = errorBanner(error);
    const heading = section.querySelector("h2");
    if (heading) section.insertBefore(banner, heading.nextSibling);
    else section.prepend(banner);
  }

  function errorBanner(error) {
    const box = el("div", "error-banner");
    box.setAttribute("data-state", "on");
    const title = error.title || error.message || "Request failed";
    box.appendChild(el("div", "banner-title", title));
    const detail = error.detail && error.detail !== title ? error.detail : null;
    if (detail) box.appendChild(el("div", "banner-detail", detail));
    if (error.remediation)
      box.appendChild(el("div", "banner-remediation", error.remediation));
    return box;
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
    let node = null;
    for (const candidate of scope.querySelectorAll("[data-name]")) {
      if (candidate.dataset.name === name) {
        node = candidate;
        break;
      }
    }
    if (!node) node = document.getElementById(name);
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
    // Clear stale inline errors, the previous status banner, the toast, and
    // any error banners so switching tabs never carries an outdated message
    // into the next view.
    for (const node of document.querySelectorAll(".field-error"))
      node.classList.remove("field-error");
    statusLine.textContent = "";
    statusLine.className = "muted";
    if (toastNode) {
      toastNode.textContent = "";
      if (toastTimer !== null) window.clearTimeout(toastTimer);
      toastTimer = null;
    }
    for (const node of document.querySelectorAll(".error-banner"))
      node.remove();
    for (const section of document.querySelectorAll("main > section")) {
      section.classList.toggle("hidden", section.id !== "view-" + view);
    }
    for (const button of document.querySelectorAll("nav button")) {
      const active = button.dataset.view === view;
      button.classList.toggle("active", active);
      button.setAttribute("data-state", active ? "on" : "off");
    }
    const refresher = refreshers[view];
    // auth.js owns the session state and exposes isAuthenticated on hlCore.
    if (refresher && window.hlCore.isAuthenticated()) refresher();
  }

  for (const button of document.querySelectorAll("nav button")) {
    button.addEventListener("click", () => show(button.dataset.view));
  }

  window.hlCore.notify = notify;
  window.hlCore.notifyError = notifyError;
  window.hlCore.el = el;
  window.hlCore.displayText = displayText;
  window.hlCore.table = table;
  window.hlCore.print = print;
  window.hlCore.confirmDialog = confirmDialog;
  window.hlCore.registerRefresher = registerRefresher;
  window.hlCore.show = show;
})();
