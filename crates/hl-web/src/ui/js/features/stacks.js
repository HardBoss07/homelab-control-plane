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
  // ellipsis instead of stretching the row.
  function dataCell(columns, index, text, hl) {
    const display = hl.displayText(text);
    const cell = hl.el("td", "", display);
    if (TRUNCATED_COLUMNS.has(columns[index])) {
      cell.classList.add("truncate");
      cell.title = display;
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
    const actions = hl.el("td", "stack-actions");
    for (const action of ["start", "stop", "restart"])
      actions.appendChild(lifecycle.actionButton(stack.name, action));
    actions.appendChild(lifecycle.updateButton(stack.name));
    actions.appendChild(lifecycle.removeButton(stack.name));
    row.appendChild(actions);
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
    hl.registerRefresher("stacks", refreshAll);

    async function refreshAll() {
      await Promise.allSettled([loadStacks(), loadPresets()]);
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

    async function loadStacks() {
      if (!hl.isAuthenticated()) return;
      const seq = hl.beginRequest("stacks");
      note(tableBox, "Loading stacks...", hl);
      try {
        const value = await hl.api("/api/stacks");
        if (!hl.isCurrentRequest("stacks", seq)) return;
        const stacks = value.stacks || [];
        if (!stacks.length) {
          note(tableBox, "No stacks configured.", hl);
          return;
        }
        renderStacks(stacks);
        hl.notify(stacks.length + " stack(s) listed.", true);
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

    async function loadPresets() {
      if (!hl.isAuthenticated()) return;
      const seq = hl.beginRequest("stacks-presets");
      try {
        const value = await hl.api("/api/presets");
        if (!hl.isCurrentRequest("stacks-presets", seq)) return;
        const presets = value.presets || [];
        renderPresets(presets);
        hl.notify(presets.length + " preset(s) listed.", true);
      } catch (error) {
        if (!hl.isCurrentRequest("stacks-presets", seq)) return;
        hl.notifyError(error);
      }
    }

    async function generatePassword() {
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
