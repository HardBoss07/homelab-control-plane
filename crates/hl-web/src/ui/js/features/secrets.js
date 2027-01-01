// Secrets panel: key-name inventory, write-once value entry, and TOTP-gated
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
    admin: "SECRET_KEY_NAME",
    stack: "APP_API_KEY",
  };
  function secretTarget(body) {
    return body.stack ? body.key + " on stack " + body.stack : body.key;
  }
  function clearSecretsDom() {
    const list = document.getElementById("secrets-list");
    if (list) list.replaceChildren();
    const output = document.getElementById("secrets-output");
    if (output) output.textContent = "";
  }
  function secretConfirmation(body, isRotate) {
    const message = isRotate
      ? "This replaces the stored value with a new generated one. The current value cannot be recovered."
      : "This stores a new secret key. If the key already exists, the request fails with HTTP 409 and the stored value is not overwritten.";
    return {
      title:
        (isRotate ? "Rotate secret " : "Store secret ") + secretTarget(body),
      message: message,
      fields: [
        {
          name: "confirm",
          label: "Type the key name exactly",
          require: body.key,
        },
      ],
    };
  }
  function keyExistsConflict(error, hl) {
    if (!error || error.status !== 409 || error.code !== "key_exists")
      return null;
    const conflict = hl.validationError(
      "key",
      "Secret key already exists and was not overwritten.",
    );
    conflict.title = "Secret key already exists";
    conflict.detail =
      "The stored value was not overwritten. Use Rotate for daemon-generated secrets.";
    conflict.remediation =
      "Replacing an existing key with a user-supplied external value is not supported by this endpoint yet.";
    conflict.status = 409;
    return conflict;
  }
  window.hlSecrets = function (hl) {
    hl = hl || window.hlCore;
    const listBox = document.getElementById("secrets-list");
    // Cache of the key-name inventory for the rotate key helper. The API
    // returns names only, so no secret value can ever reach this state.
    let inventory = { admin: [], stacks: [] };
    window.hlSecrets = {
      clear: function () {
        inventory = { admin: [], stacks: [] };
        clearSecretsDom();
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
    wireKeyHelper();
    // The rotate Key placeholder follows the chosen scope from first render.
    refreshRotatePlaceholder();
    hl.registerRefresher("secrets", refreshAll);
    async function refreshAll() {
      await Promise.allSettled([loadSecrets(), loadStackNames()]);
    }
    function wireKeyHelper() {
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
    function renderInventory() {
      listBox.replaceChildren();
      listBox.appendChild(keyGroup("admin", inventory.admin));
      for (const entry of inventory.stacks)
        listBox.appendChild(keyGroup(entry.stack, entry.keys || []));
      refreshKeyHelper();
    }
    async function loadSecrets() {
      if (!hl.isAuthenticated()) return;
      const seq = hl.beginRequest("secrets");
      try {
        const value = await hl.api("/api/secrets");
        if (!hl.isCurrentRequest("secrets", seq)) return;
        inventory = { admin: value.admin || [], stacks: value.stacks || [] };
        renderInventory();
        hl.notify("Secret key names listed. Values are write-only.", true);
      } catch (error) {
        if (!hl.isCurrentRequest("secrets", seq)) return;
        hl.notifyError(error);
      }
    }
    function renderStackOptions(stacks) {
      for (const prefix of ["secret-set", "secret-rotate"]) {
        const select = document.getElementById(prefix + "-stack");
        select.replaceChildren();
        for (const stack of stacks) {
          const option = hl.el("option", "", stack.name);
          option.value = stack.name;
          select.appendChild(option);
        }
      }
    }
    async function loadStackNames() {
      if (!hl.isAuthenticated()) return;
      const seq = hl.beginRequest("secrets-stacks");
      try {
        const value = await hl.api("/api/stacks");
        if (!hl.isCurrentRequest("secrets-stacks", seq)) return;
        renderStackOptions(value.stacks || []);
        refreshKeyHelper();
      } catch (error) {
        if (!hl.isCurrentRequest("secrets-stacks", seq)) return;
        hl.notifyError(error);
      }
    }
    function stackKeys(name) {
      const entry = inventory.stacks.find((item) => item.stack === name);
      return (entry && entry.keys) || [];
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
    function collectScope(prefix, body) {
      const scope = document.getElementById(prefix + "-scope").value;
      if (SCOPES.indexOf(scope) === -1)
        throw hl.validationError("scope", "scope must be admin or stack");
      body.scope = scope;
      if (scope !== "stack") return;
      const stack = document.getElementById(prefix + "-stack").value.trim();
      if (!stack)
        throw hl.validationError("stack", "choose a stack for stack scope");
      body.stack = stack;
    }
    function collectKey(prefix, body) {
      const key = document.getElementById(prefix + "-key").value.trim();
      if (!ENV_KEY_PATTERN.test(key))
        throw hl.validationError(
          "key",
          "keys use letters, digits, and underscore, and start with a letter or underscore",
        );
      body.key = key;
    }
    function collectBody(prefix, isRotate) {
      const body = {};
      collectScope(prefix, body);
      collectKey(prefix, body);
      // Admin scope requires a TOTP code for both set and rotate, matching the
      // server gate. Stack scope skips it. The value is only sent for set.
      if (body.scope === "admin") {
        body.totp = hl.requireTotp(
          document.getElementById(prefix + "-code").value,
        );
      }
      if (!isRotate) {
        const value = document.getElementById(prefix + "-value").value;
        if (!value.trim())
          throw hl.validationError("value", "enter the secret value");
        body.value = value;
      }
      return body;
    }
    function clearSecretInputs(prefix) {
      const valueInput = document.getElementById(prefix + "-value");
      const codeInput = document.getElementById(prefix + "-code");
      if (valueInput) valueInput.value = "";
      if (codeInput) codeInput.value = "";
    }
    async function submitSecret(path, isRotate) {
      const prefix = isRotate ? "secret-rotate" : "secret-set";
      try {
        const body = collectBody(prefix, isRotate);
        const confirmed = await hl.confirmDialog(
          secretConfirmation(body, isRotate),
        );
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
        clearSecretInputs(prefix);
        hl.notify(isRotate ? "Secret rotated." : "Secret stored.", true);
        loadSecrets();
      } catch (error) {
        const keyInput = document.getElementById(prefix + "-key");
        const conflict = isRotate ? null : keyExistsConflict(error, hl);
        hl.notifyError(conflict || error, keyInput && keyInput.closest(".row"));
      }
    }
  };
  window.hlSecrets.clear = clearSecretsDom;
})();
