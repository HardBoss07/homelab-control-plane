// Secrets panel: key-name inventory, write-only value entry, and TOTP-gated
// rotation. Secret values are never read back from the API or shown in the
// DOM. The rotate key helper offers stored key names only, and every store
// or rotate request passes an exact-key confirmation dialog before it is
// sent, because the vault is write-only and old values cannot be recovered.

(function () {
  const SCOPES = ["admin", "stack"];
  const KEY_HELPER_PLACEHOLDER = "select a key to fill the Key field";
  // Example key names for the rotate Key placeholder: the admin vault holds
  // global service passwords, stack scope holds per-service keys.
  const ROTATE_KEY_EXAMPLES = {
    admin: "NEXTCLOUD_ADMIN_PASSWORD",
    stack: "APP_API_KEY",
  };

  window.hlSecrets = function (hl) {
    hl = hl || window.hlCore;
    const listBox = document.getElementById("secrets-list");
    const output = document.getElementById("secrets-output");
    // Cache of the key-name inventory for the rotate key helper. The API
    // returns names only, so no secret value can ever reach this state.
    let inventory = { admin: [], stacks: [] };
    window.hlSecrets = {
      clear: function () {
        inventory = { admin: [], stacks: [] };
        refreshKeyHelper();
        const keyInput = document.getElementById("secret-rotate-key");
        if (keyInput) keyInput.value = "";
      },
    };

    hl.wire("load-secrets", loadSecrets);
    hl.wire("do-secret-set", () => submitSecret("/api/secrets/set", false));
    hl.wire("do-secret-rotate", () =>
      submitSecret("/api/secrets/rotate", true),
    );
    for (const prefix of ["secret-set", "secret-rotate"]) {
      document
        .getElementById(prefix + "-scope")
        .addEventListener("change", () => toggleScopeFields(prefix));
    }
    // Key helper: picking a stored key name fills the free-text Key field.
    document
      .getElementById("secret-rotate-key-helper")
      .addEventListener("change", (event) => {
        const keyInput = document.getElementById("secret-rotate-key");
        if (event.target.value) keyInput.value = event.target.value;
      });
    // The helper list follows the chosen stack.
    document
      .getElementById("secret-rotate-stack")
      .addEventListener("change", () => refreshKeyHelper());
    // The rotate Key placeholder follows the chosen scope from first render.
    refreshRotatePlaceholder();
    hl.registerRefresher("secrets", refreshAll);

    async function refreshAll() {
      await Promise.allSettled([loadSecrets(), loadStackNames()]);
    }

    async function loadSecrets() {
      if (!hl.isAuthenticated()) return;
      const seq = hl.beginRequest("secrets");
      try {
        const value = await hl.api("/api/secrets");
        if (!hl.isCurrentRequest("secrets", seq)) return;
        inventory = { admin: value.admin || [], stacks: value.stacks || [] };
        listBox.replaceChildren();
        listBox.appendChild(keyGroup("admin", inventory.admin));
        for (const entry of inventory.stacks)
          listBox.appendChild(keyGroup(entry.stack, entry.keys || []));
        refreshKeyHelper();
        hl.notify("Secret key names listed. Values are write-only.", true);
      } catch (error) {
        if (!hl.isCurrentRequest("secrets", seq)) return;
        hl.notifyError(error);
      }
    }

    function keyGroup(label, keys) {
      const group = hl.el("div", "secret-group");
      group.appendChild(hl.el("h4", "", label));
      const chips = hl.el("div", "chips");
      if (!keys.length)
        chips.appendChild(hl.el("span", "muted", "no keys stored"));
      for (const key of keys) chips.appendChild(hl.el("span", "chip", key));
      group.appendChild(chips);
      return group;
    }

    async function loadStackNames() {
      if (!hl.isAuthenticated()) return;
      const seq = hl.beginRequest("secrets-stacks");
      try {
        const value = await hl.api("/api/stacks");
        if (!hl.isCurrentRequest("secrets-stacks", seq)) return;
        for (const prefix of ["secret-set", "secret-rotate"]) {
          const select = document.getElementById(prefix + "-stack");
          select.replaceChildren();
          for (const stack of value.stacks || []) {
            const option = hl.el("option", "", stack.name);
            option.value = stack.name;
            select.appendChild(option);
          }
        }
      } catch (error) {
        if (!hl.isCurrentRequest("secrets-stacks", seq)) return;
        hl.notifyError(error);
      }
    }

    // Rebuilds the rotate key helper from the cached inventory for the
    // current scope and stack. Names only; values never reach the DOM.
    function refreshKeyHelper() {
      const select = document.getElementById("secret-rotate-key-helper");
      select.replaceChildren();
      const placeholder = hl.el("option", "", KEY_HELPER_PLACEHOLDER);
      placeholder.value = "";
      select.appendChild(placeholder);
      const scope = document.getElementById("secret-rotate-scope").value;
      const stack = document.getElementById("secret-rotate-stack").value;
      const keys = scope === "admin" ? inventory.admin : stackKeys(stack);
      for (const key of keys) {
        const option = hl.el("option", "", key);
        option.value = key;
        select.appendChild(option);
      }
    }

    function stackKeys(name) {
      const entry = inventory.stacks.find((item) => item.stack === name);
      return (entry && entry.keys) || [];
    }

    // Scope-aware example key for the rotate Key placeholder: the example
    // follows the selected scope so it always matches the vault layout.
    function refreshRotatePlaceholder() {
      const keyInput = document.getElementById("secret-rotate-key");
      const scope = document.getElementById("secret-rotate-scope").value;
      keyInput.placeholder = ROTATE_KEY_EXAMPLES[scope] || "APP_API_KEY";
    }

    // Show the stack picker only for stack scope and the TOTP field only for
    // admin scope, matching the server gate that only admin mutations need a
    // second factor. The rotate key helper follows the scope switch.
    function toggleScopeFields(prefix) {
      const scope = document.getElementById(prefix + "-scope").value;
      const stackWrap = document.getElementById(prefix + "-stack-wrap");
      stackWrap.classList.toggle("hidden", scope !== "stack");
      const codeWrap = document.getElementById(prefix + "-code-wrap");
      codeWrap.classList.toggle("hidden", scope !== "admin");
      if (prefix === "secret-rotate") {
        refreshKeyHelper();
        refreshRotatePlaceholder();
      }
    }

    function collectBody(prefix, isRotate) {
      const scope = document.getElementById(prefix + "-scope").value;
      const key = document.getElementById(prefix + "-key").value.trim();
      const body = { scope: scope };
      if (SCOPES.indexOf(scope) === -1)
        throw hl.validationError("scope", "scope must be admin or stack");
      if (scope === "stack") {
        const stack = document.getElementById(prefix + "-stack").value.trim();
        if (!stack)
          throw hl.validationError("stack", "choose a stack for stack scope");
        body.stack = stack;
      }
      if (!ENV_KEY_PATTERN.test(key))
        throw hl.validationError(
          "key",
          "keys use letters, digits, and underscore, and start with a letter or underscore",
        );
      body.key = key;
      // Admin scope requires a TOTP code for both set and rotate, matching the
      // server gate. Stack scope skips it. The value is only sent for set.
      if (scope === "admin") {
        body.totp = hl.requireTotp(
          document.getElementById(prefix + "-code").value,
        );
      }
      if (!isRotate) {
        const value = document.getElementById(prefix + "-value").value;
        if (!value) throw hl.validationError("value", "enter the secret value");
        body.value = value;
      }
      return body;
    }

    // Destructive overwrite guard: the dialog names the exact key (and stack)
    // being replaced and requires the key to be typed back before the request
    // is sent. Cancel resolves to null and aborts the submit.
    function confirmSecret(body, isRotate) {
      const target = body.stack
        ? body.key + " on stack " + body.stack
        : body.key;
      return hl.confirmDialog({
        title: (isRotate ? "Rotate secret " : "Overwrite secret ") + target,
        message:
          (isRotate
            ? "This replaces the stored value with a new generated one. "
            : "This replaces the stored value. ") +
          "The current value cannot be recovered.",
        fields: [
          {
            name: "confirm",
            label: "Type the key name exactly",
            require: body.key,
          },
        ],
      });
    }

    async function submitSecret(path, isRotate) {
      const prefix = isRotate ? "secret-rotate" : "secret-set";
      try {
        const body = collectBody(prefix, isRotate);
        const confirmed = await confirmSecret(body, isRotate);
        if (!confirmed) {
          hl.notify(
            isRotate ? "Secret rotation cancelled." : "Secret store cancelled.",
            true,
          );
          return;
        }
        const value = await hl.api(path, {
          method: "POST",
          body: JSON.stringify(body),
        });
        hl.print("secrets-output", value);
        const valueInput = document.getElementById(prefix + "-value");
        if (valueInput) valueInput.value = "";
        const codeInput = document.getElementById(prefix + "-code");
        if (codeInput) codeInput.value = "";
        hl.notify(isRotate ? "Secret rotated." : "Secret stored.", true);
        loadSecrets();
      } catch (error) {
        // Store and Rotate share data-name="key" in one section, so scope
        // the highlight to the row of the form that was submitted.
        const keyInput = document.getElementById(prefix + "-key");
        hl.notifyError(error, keyInput && keyInput.closest(".row"));
      }
    }
  };
})();
