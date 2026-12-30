// Shared console core, DOM half: one toast at a time, tab-scoped error
// banners, field highlighting, the confirmation dialog, and view
// switching. The DOM builders (el, displayText, table, print) live in
// core/dom-builders.js, which loads before this file.

(function () {
  const TOAST_TTL_MS = 6000;
  const TOTP_PATTERN = /^[0-9]{6}$/;
  const el = window.hlCore.el;

  const statusLine = document.getElementById("status");
  const toastBox = document.getElementById("toasts");
  let toastNode = null;
  let toastTimer = null;

  // One toast at a time: every notify() rewrites the same node instead of
  // stacking, and it is the single status surface, so no duplicate plain
  // status line appears. When the toast expires or is cleared, the node is
  // removed and the container is hidden again so no empty green box persists.
  function clearToast() {
    if (toastTimer !== null) {
      window.clearTimeout(toastTimer);
      toastTimer = null;
    }
    if (toastNode) {
      toastNode.remove();
      toastNode = null;
    }
    toastBox.classList.add("hidden");
  }

  function notify(message, ok) {
    if (!toastNode) {
      toastNode = el("div", "toast");
      toastBox.appendChild(toastNode);
    }
    toastBox.classList.remove("hidden");
    toastNode.className = ok ? "toast toast-ok" : "toast toast-error";
    toastNode.textContent = message;
    if (toastTimer !== null) window.clearTimeout(toastTimer);
    toastTimer = window.setTimeout(clearToast, TOAST_TTL_MS);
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

  function buildConfirmField(spec) {
    const label = el("label", "", spec.label);
    const input = el("input");
    input.type = spec.type || "text";
    input.autocomplete = "off";
    if (spec.totp) {
      input.classList.add("totp");
      input.inputMode = "numeric";
      input.maxLength = 6;
    }
    input.addEventListener("input", () =>
      input.classList.remove("field-error"),
    );
    return { label: label, entry: { spec: spec, node: input } };
  }

  function validateConfirmField(entry) {
    const value = entry.node.value.trim();
    if (entry.spec.require !== undefined && value !== entry.spec.require) {
      entry.node.classList.add("field-error");
      notify("The confirmation text must match exactly. Try again.", false);
      return null;
    }
    if (entry.spec.totp && !TOTP_PATTERN.test(value)) {
      entry.node.classList.add("field-error");
      notify("TOTP codes are exactly 6 digits. Try again.", false);
      return null;
    }
    return value;
  }

  function buildConfirmButtons(options, onConfirm, onCancel) {
    const row = el("div", "row");
    const confirmButton = el(
      "button",
      "danger",
      options.confirmLabel || "Confirm",
    );
    confirmButton.type = "button";
    const cancelButton = el("button", "secondary", "Cancel");
    cancelButton.type = "button";
    confirmButton.addEventListener("click", onConfirm);
    cancelButton.addEventListener("click", onCancel);
    row.appendChild(confirmButton);
    row.appendChild(cancelButton);
    return row;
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
        const built = buildConfirmField(spec);
        box.appendChild(built.label);
        box.appendChild(built.entry.node);
        fields.push(built.entry);
      }
      const close = (accepted, values) => {
        overlay.remove();
        resolve(accepted ? values : null);
      };
      const confirm = () => {
        for (const entry of fields) entry.node.classList.remove("field-error");
        const values = {};
        for (const entry of fields) {
          const value = validateConfirmField(entry);
          if (value === null) return;
          values[entry.spec.name] = value;
        }
        close(true, values);
      };
      box.appendChild(
        buildConfirmButtons(
          options,
          confirm,
          () => close(false),
        ),
      );
      overlay.appendChild(box);
      document.body.appendChild(overlay);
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

  // Per-target request tokens: beginRequest(target) mints the next token
  // and invalidates every older in-flight request for that target, so
  // out-of-order responses from overlapping refreshes are dropped.
  // isCurrentRequest is true only while a captured token is still the
  // latest for its target and the session is authenticated. Sign out
  // calls invalidateRequests() to drop every in-flight response at once.
  const requestTokens = {};

  function beginRequest(target) {
    const seq = (requestTokens[target] || 0) + 1;
    requestTokens[target] = seq;
    return seq;
  }

  function isCurrentRequest(target, seq) {
    return requestTokens[target] === seq && window.hlCore.isAuthenticated();
  }

  function invalidateRequests() {
    const targets = Object.keys(requestTokens);
    for (const target of targets) requestTokens[target] += 1;
  }

  function clearViewMessages() {
    // Clear stale inline errors, the previous status banner, the toast, and
    // any error banners so switching tabs never carries an outdated message
    // into the next view.
    for (const node of document.querySelectorAll(".field-error"))
      node.classList.remove("field-error");
    statusLine.textContent = "";
    statusLine.className = "muted";
    clearToast();
    for (const node of document.querySelectorAll(".error-banner"))
      node.remove();
  }

  function activateView(view) {
    for (const section of document.querySelectorAll("main > section")) {
      section.classList.toggle("hidden", section.id !== "view-" + view);
    }
    for (const button of document.querySelectorAll("nav button")) {
      const active = button.dataset.view === view;
      button.classList.toggle("active", active);
      button.setAttribute("data-state", active ? "on" : "off");
    }
  }

  function show(view) {
    clearViewMessages();
    activateView(view);
    const refresher = refreshers[view];
    // auth.js owns the session state and exposes isAuthenticated on hlCore.
    if (refresher && window.hlCore.isAuthenticated()) refresher();
  }

  // Only buttons that carry a data-view switch views. The nav trigger
  // buttons in the grouped header are owned by the ui-polish layer, which
  // wires their sub-menus; binding them here would call show(undefined).
  for (const button of document.querySelectorAll("nav button[data-view]")) {
    button.addEventListener("click", () => show(button.dataset.view));
  }

  window.hlCore.notify = notify;
  window.hlCore.notifyError = notifyError;
  window.hlCore.confirmDialog = confirmDialog;
  window.hlCore.registerRefresher = registerRefresher;
  window.hlCore.show = show;
  window.hlCore.beginRequest = beginRequest;
  window.hlCore.isCurrentRequest = isCurrentRequest;
  window.hlCore.invalidateRequests = invalidateRequests;
})();
