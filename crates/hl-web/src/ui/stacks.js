// Stack inventory panel: lifecycle actions, TOTP-confirmed removal, the
// vendored preset catalog, and the strong password generator.

(function () {
  const PASSWORD_MIN = 12;
  const PASSWORD_MAX = 128;
  const STACK_COLUMNS = [
    "name",
    "source",
    "image",
    "build",
    "deploy",
    "secrets",
    "routes",
    "volumes",
    "update",
    "actions",
  ];
  const PRESET_COLUMNS = [
    "name",
    "image",
    "services",
    "secrets",
    "backup hook",
  ];

  window.hlStacks = function (hl) {
    hl = hl || window.hlCore;
    const tableBox = document.getElementById("stacks-table");
    const presetBox = document.getElementById("presets-table");
    const passwordOutput = document.getElementById("password-output");

    document
      .getElementById("load-stacks")
      .addEventListener("click", loadStacks);
    document
      .getElementById("load-presets")
      .addEventListener("click", loadPresets);
    document
      .getElementById("generate-password")
      .addEventListener("click", generatePassword);
    hl.registerRefresher("stacks", refreshAll);

    async function refreshAll() {
      await Promise.allSettled([loadStacks(), loadPresets()]);
    }

    async function loadStacks() {
      try {
        const value = await hl.api("/api/stacks");
        const stacks = value.stacks || [];
        const node = hl.el("table", "data-table");
        node.appendChild(headRow(STACK_COLUMNS));
        const body = hl.el("tbody");
        for (const stack of stacks) body.appendChild(stackRow(stack));
        node.appendChild(body);
        tableBox.replaceChildren(node);
        hl.notify(stacks.length + " stack(s) listed.", true);
      } catch (error) {
        hl.notifyError(error);
      }
    }

    function headRow(columns) {
      const row = hl.el("thead");
      const cells = hl.el("tr");
      for (const column of columns) cells.appendChild(hl.el("th", "", column));
      row.appendChild(cells);
      return row;
    }

    function stackRow(stack) {
      const row = hl.el("tr");
      const values = [
        stack.name,
        stack.source_type,
        stack.image || stack.preset,
        stack.build_mode,
        stack.auto_deploy,
        (stack.secret_keys || []).join(", "),
        stack.route_count,
        stack.volume_count,
        stack.update_mode,
      ];
      for (const text of values)
        row.appendChild(hl.el("td", "", hl.displayText(text)));
      const actions = hl.el("td", "stack-actions");
      for (const action of ["start", "stop", "restart"])
        actions.appendChild(actionButton(stack.name, action));
      actions.appendChild(updateButton(stack.name));
      actions.appendChild(removeButton(stack.name));
      row.appendChild(actions);
      return row;
    }

    function actionButton(stack, action) {
      const button = hl.el("button", action === "stop" ? "danger" : "", action);
      button.type = "button";
      button.addEventListener("click", async () => {
        try {
          const value = await hl.api(
            "/api/stacks/" + encodeURIComponent(stack) + "/" + action,
            { method: "POST" },
          );
          hl.notify("Stack " + value.stack + " " + value.action + ".", true);
        } catch (error) {
          hl.notifyError(error);
        }
      });
      return button;
    }

    function updateButton(stack) {
      const button = hl.el("button", "", "update image");
      button.type = "button";
      button.addEventListener("click", async () => {
        const values = await hl.confirmDialog({
          title: "Update image for " + stack,
          message:
            "This redeploys the stack at its pinned digest and runs the pre-update backup when configured. A current 6-digit TOTP code is required.",
          fields: [{ name: "code", label: "TOTP code", totp: true }],
        });
        if (!values) return;
        try {
          const value = await hl.api(
            "/api/update/" + encodeURIComponent(stack),
            {
              method: "POST",
              body: JSON.stringify({ code: values.code }),
            },
          );
          const label = value.changed
            ? "updated to " + value.digest
            : "already current";
          hl.notify("Stack " + value.stack + " " + label + ".", true);
        } catch (error) {
          hl.notifyError(error);
        }
      });
      return button;
    }

    function removeButton(stack) {
      const button = hl.el("button", "danger", "remove");
      button.type = "button";
      button.addEventListener("click", async () => {
        const values = await hl.confirmDialog({
          title: "Remove stack " + stack,
          message:
            "This stops every container of the stack, deletes it from the manifest, and removes its scoped .env file.",
          fields: [
            {
              name: "confirm",
              label: "Type the stack name exactly",
              require: stack,
            },
            { name: "code", label: "TOTP code", totp: true },
          ],
        });
        if (!values) return;
        try {
          const value = await hl.api(
            "/api/stacks/" + encodeURIComponent(stack) + "/remove",
            {
              method: "POST",
              body: JSON.stringify({
                code: values.code,
                confirm: values.confirm,
              }),
            },
          );
          hl.notify("Stack " + value.stack + " removed.", true);
          refreshAll();
        } catch (error) {
          hl.notifyError(error);
        }
      });
      return button;
    }

    async function loadPresets() {
      try {
        const value = await hl.api("/api/presets");
        const presets = value.presets || [];
        const node = hl.el("table", "data-table");
        node.appendChild(headRow(PRESET_COLUMNS));
        const body = hl.el("tbody");
        for (const preset of presets) {
          const row = hl.el("tr");
          const cells = [
            preset.name,
            preset.image,
            (preset.services || []).join(", "),
            (preset.secrets || [])
              .map((secret) => secret.env_key + (secret.required ? "*" : ""))
              .join(", "),
            preset.backup_hook,
          ];
          for (const text of cells)
            row.appendChild(hl.el("td", "", hl.displayText(text)));
          body.appendChild(row);
        }
        node.appendChild(body);
        presetBox.replaceChildren(node);
        hl.notify(presets.length + " preset(s) listed.", true);
      } catch (error) {
        hl.notifyError(error);
      }
    }

    async function generatePassword() {
      const input = document.getElementById("password-length");
      const requested = input.value.trim();
      const body = {};
      if (requested) {
        const length = Number(requested);
        if (
          !Number.isInteger(length) ||
          length < PASSWORD_MIN ||
          length > PASSWORD_MAX
        ) {
          input.classList.add("field-error");
          hl.notify(
            "Password length must be a whole number between 12 and 128.",
            false,
          );
          return;
        }
        body.length = length;
      }
      input.classList.remove("field-error");
      try {
        const value = await hl.api("/api/presets/password", {
          method: "POST",
          body: JSON.stringify(body),
        });
        passwordOutput.textContent = value.password;
        passwordOutput.classList.add("secret-value");
        hl.notify(
          "Generated a " +
            value.length +
            " character password. Copy it now; it is never stored.",
          true,
        );
      } catch (error) {
        hl.notifyError(error);
      }
    }
  };
})();
