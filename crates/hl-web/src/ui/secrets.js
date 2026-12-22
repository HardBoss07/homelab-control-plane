// Secrets panel: key-name inventory, write-only value entry, and TOTP-gated
// rotation. Secret values are never read back from the API or shown in the DOM.

(function () {
  const ENV_KEY_PATTERN = /^[A-Za-z_][A-Za-z0-9_]*$/;
  const SCOPES = ["admin", "stack"];

  window.hlSecrets = function (hl) {
    hl = hl || window.hlCore;
    const listBox = document.getElementById("secrets-list");
    const output = document.getElementById("secrets-output");

    document
      .getElementById("load-secrets")
      .addEventListener("click", loadSecrets);
    document
      .getElementById("do-secret-set")
      .addEventListener("click", () => submitSecret("/api/secrets/set", false));
    document
      .getElementById("do-secret-rotate")
      .addEventListener("click", () =>
        submitSecret("/api/secrets/rotate", true),
      );
    for (const prefix of ["secret-set", "secret-rotate"]) {
      document
        .getElementById(prefix + "-scope")
        .addEventListener("change", () => toggleStackField(prefix));
    }
    hl.registerRefresher("secrets", refreshAll);

    async function refreshAll() {
      await Promise.allSettled([loadSecrets(), loadStackNames()]);
    }

    async function loadSecrets() {
      try {
        const value = await hl.api("/api/secrets");
        listBox.replaceChildren();
        listBox.appendChild(keyGroup("admin", value.admin || []));
        for (const entry of value.stacks || [])
          listBox.appendChild(keyGroup(entry.stack, entry.keys || []));
        hl.notify("Secret key names listed. Values are write-only.", true);
      } catch (error) {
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
      try {
        const value = await hl.api("/api/stacks");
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
        hl.notifyError(error);
      }
    }

    function toggleStackField(prefix) {
      const scope = document.getElementById(prefix + "-scope").value;
      const wrapper = document.getElementById(prefix + "-stack-wrap");
      wrapper.classList.toggle("hidden", scope !== "stack");
    }

    function collectBody(prefix, withTotp) {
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
      if (withTotp) {
        body.totp = hl.requireTotp(
          document.getElementById(prefix + "-code").value,
        );
      } else {
        const value = document.getElementById(prefix + "-value").value;
        if (!value) throw hl.validationError("value", "enter the secret value");
        body.value = value;
      }
      return body;
    }

    async function submitSecret(path, withTotp) {
      const prefix = withTotp ? "secret-rotate" : "secret-set";
      try {
        const body = collectBody(prefix, withTotp);
        const value = await hl.api(path, {
          method: "POST",
          body: JSON.stringify(body),
        });
        hl.print("secrets-output", value);
        const valueInput = document.getElementById(prefix + "-value");
        if (valueInput) valueInput.value = "";
        const codeInput = document.getElementById(prefix + "-code");
        if (codeInput) codeInput.value = "";
        hl.notify(withTotp ? "Secret rotated." : "Secret stored.", true);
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
