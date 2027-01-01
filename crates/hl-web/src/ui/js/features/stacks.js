// Stack inventory panel: the preset catalog and the strong password
// generator. The lifecycle action button builders (start, stop, restart,
// update, remove) live in features/stacks-actions.js, which loads before
// this file.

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
    "backup hook",
    "update",
    "status",
    "actions",
  ];
  const PRESET_COLUMNS = [
    "name",
    "image",
    "services",
    "secrets",
    "backup hook",
  ];
  // Columns whose content can grow unbounded: they clip with an ellipsis
  // instead of stretching the row.
  const TRUNCATED_COLUMNS = new Set(["secrets", "backup hook"]);
  // Columns that hold long tokens (image digests, registry URLs): the cell
  // wraps with .wrap-anywhere instead of relying on a column index in CSS.
  const WRAP_COLUMNS = new Set(["image"]);

  // Muted placeholder for a table box: loading, empty, or failed states.
  function note(box, text, hl) {
    box.replaceChildren(hl.el("p", "muted", text));
  }

  function headRow(columns, hl) {
    const row = hl.el("thead");
    const cells = hl.el("tr");
    for (const column of columns) cells.appendChild(hl.el("th", "", column));
    row.appendChild(cells);
    return row;
  }

  // Long secret lists and backup hooks get the truncate class plus a
  // title attribute carrying the full text, so the cell clips with an
  // ellipsis instead of stretching the row. Long image refs get the
  // wrap-anywhere class so they break across lines instead of overflowing.
  function dataCell(columns, index, text, hl) {
    const display = hl.displayText(text);
    const cell = hl.el("td", "", display);
    if (TRUNCATED_COLUMNS.has(columns[index])) {
      cell.classList.add("truncate");
      cell.title = display;
    }
    if (WRAP_COLUMNS.has(columns[index])) {
      cell.classList.add("wrap-anywhere");
    }
    return cell;
  }

  // Only the manifest hook runs; a preset-only hook is shown as reference.
  function backupHookText(stack) {
    if (stack.backup_hook) return stack.backup_hook;
    if (stack.preset_backup_hook)
      return stack.preset_backup_hook + " (preset, not run)";
    return null;
  }

  function statusCell(status, hl) {
    const value = String(status || "unknown").toLowerCase();
    const tone =
      value === "running" || value === "healthy"
        ? "badge-ok"
        : value === "unhealthy"
          ? "badge-error"
          : value === "stopped" || value === "unknown"
            ? "badge-info"
            : "badge-warn";
    const cell = hl.el("td");
    cell.appendChild(hl.el("span", "badge " + tone, value));
    return cell;
  }

  function stackRow(stack, lifecycle, hl) {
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
      backupHookText(stack),
      stack.update_mode,
    ];
    for (const [index, text] of values.entries())
      row.appendChild(dataCell(STACK_COLUMNS, index, text, hl));
    row.appendChild(statusCell(stack.status, hl));
    const cell = hl.el("td");
    const actions = hl.el("div", "stack-actions");
    for (const action of ["start", "stop", "restart"])
      actions.appendChild(lifecycle.actionButton(stack.name, action));
    actions.appendChild(lifecycle.updateButton(stack.name));
    actions.appendChild(lifecycle.removeButton(stack.name));
    cell.appendChild(actions);
    row.appendChild(cell);
    return row;
  }

  function presetRow(preset, hl) {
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
    for (const [index, text] of cells.entries())
      row.appendChild(dataCell(PRESET_COLUMNS, index, text, hl));
    return row;
  }

  function validatePasswordLength(input, raw, hl) {
    if (!raw) {
      input.classList.remove("field-error");
      return null;
    }
    const length = Number(raw);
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
      return undefined;
    }
    input.classList.remove("field-error");
    return length;
  }

  window.hlStacks = function (hl) {
    hl = hl || window.hlCore;
    const tableBox = document.getElementById("stacks-table");
    const presetBox = document.getElementById("presets-table");
    const passwordOutput = document.getElementById("password-output");
    const lifecycle = window.hlStacksActions(hl, refreshAll);

    hl.wire("load-stacks", loadStacks);
    hl.wire("load-presets", loadPresets);
    hl.wire("generate-password", generatePassword);
    // Switching to the stacks tab re-fetches both tables in the background.
    // Keep that refresh silent so the count toasts do not repeat on every
    // tab switch; the Refresh buttons below stay non-silent for explicit
    // feedback.
    hl.registerRefresher("stacks", () => refreshAll({ silent: true }));

    async function refreshAll(options) {
      const silent = Boolean(options && options.silent);
      await Promise.allSettled([
        loadStacks({ silent }),
        loadPresets({ silent }),
      ]);
    }

    function renderStacks(stacks) {
      if (!stacks.length) return note(tableBox, "No stacks configured.", hl);
      const node = hl.el("table", "data-table");
      node.appendChild(headRow(STACK_COLUMNS, hl));
      const body = hl.el("tbody");
      for (const stack of stacks)
        body.appendChild(stackRow(stack, lifecycle, hl));
      node.appendChild(body);
      tableBox.replaceChildren(node);
    }

    async function loadStacks(options) {
      if (!hl.isAuthenticated()) return;
      const silent = Boolean(options && options.silent);
      const seq = hl.beginRequest("stacks");
      if (!silent) note(tableBox, "Loading stacks...", hl);
      try {
        const value = await hl.api("/api/stacks");
        if (!hl.isCurrentRequest("stacks", seq)) return;
        const stacks = value.stacks || [];
        if (!stacks.length) {
          note(tableBox, "No stacks configured.", hl);
          return;
        }
        renderStacks(stacks);
        if (!silent) hl.notify(stacks.length + " stack(s) listed.", true);
      } catch (error) {
        if (!hl.isCurrentRequest("stacks", seq)) return;
        note(tableBox, "Stacks failed to load.", hl);
        hl.notifyError(error);
      }
    }

    function renderPresets(presets) {
      const node = hl.el("table", "data-table");
      node.appendChild(headRow(PRESET_COLUMNS, hl));
      const body = hl.el("tbody");
      for (const preset of presets) body.appendChild(presetRow(preset, hl));
      node.appendChild(body);
      presetBox.replaceChildren(node);
    }

    async function loadPresets(options) {
      if (!hl.isAuthenticated()) return;
      const silent = Boolean(options && options.silent);
      const seq = hl.beginRequest("stacks-presets");
      try {
        const value = await hl.api("/api/presets");
        if (!hl.isCurrentRequest("stacks-presets", seq)) return;
        const presets = value.presets || [];
        renderPresets(presets);
        if (!silent) hl.notify(presets.length + " preset(s) listed.", true);
      } catch (error) {
        if (!hl.isCurrentRequest("stacks-presets", seq)) return;
        hl.notifyError(error);
      }
    }

    async function generatePassword() {
      // The generator is a client-side convenience that POSTs to the API;
      // keep it behind the same auth gate as the inventory loaders so an
      // expired or signed-out session never fires a request.
      if (!hl.isAuthenticated()) return;
      const input = document.getElementById("password-length");
      const length = validatePasswordLength(input, input.value.trim(), hl);
      if (length === undefined) return;
      const body = length === null ? {} : { length: length };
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
