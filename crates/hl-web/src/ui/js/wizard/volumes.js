// Structured volume mapping editor for the volume-mapping wizard step.
// Rows parse from existing lines or the selected preset's persistent paths
// and serialize back into the exact `service container_path host_subpath
// [uid gid]` format consumed by wizard/collect.js and the daemon.

(function () {
  const COLUMNS = ["service", "container_path", "host_subpath", "uid", "gid"];
  const HEADERS = [
    "Service",
    "Container path",
    "Host subpath",
    "UID (optional)",
    "GID (optional)",
  ];
  const PLACEHOLDERS = {
    service: "service",
    container_path: "/var/www/html",
    host_subpath: "var-www-html",
    uid: "optional",
    gid: "optional",
  };
  const OWNERSHIP_HINT =
    "Ownership hints: 33 = www-data (web), 999 = mysql (database), 1000 = regular user.";
  const ARIA_LABELS = {
    service: "Service name for this volume mapping",
    container_path: "Container path for this volume mapping",
    host_subpath: "Host subpath for this volume mapping",
    uid: "Optional UID for this volume mapping",
    gid: "Optional GID for this volume mapping",
  };

  function parse(text) {
    return String(text || "")
      .split("\n")
      .map((line) => line.trim())
      .filter(Boolean)
      .map((line) => {
        const parts = line.split(/\s+/);
        return {
          service: parts[0] || "",
          container_path: parts[1] || "",
          host_subpath: parts[2] || "",
          uid: parts[3] || "",
          gid: parts[4] || "",
        };
      });
  }

  function rowValues(row) {
    const values = {};
    for (const column of COLUMNS) {
      const node = row.querySelector('[data-column="' + column + '"]');
      values[column] = node ? node.value.trim() : "";
    }
    return values;
  }

  function rowIsPopulated(values) {
    return Boolean(
      values.container_path || values.host_subpath || values.uid || values.gid,
    );
  }

  function serializeRow(row) {
    const values = rowValues(row);
    if (!rowIsPopulated(values)) return "";
    if (!values.service || !values.container_path || !values.host_subpath)
      return "";
    if (values.gid && !values.uid) return "";
    const ordered = [
      values.service,
      values.container_path,
      values.host_subpath,
    ];
    if (values.uid) ordered.push(values.uid);
    if (values.gid) ordered.push(values.gid);
    return ordered.join(" ");
  }

  function validate(container, hl) {
    const rows = container.querySelectorAll('[data-role="volume-row"]');
    for (let index = 0; index < rows.length; index += 1) {
      const values = rowValues(rows[index]);
      if (!rowIsPopulated(values)) continue;
      const label = "volume row " + (index + 1);
      for (const column of ["service", "container_path", "host_subpath"]) {
        if (!values[column])
          throw hl.validationError(
            "volumes",
            label + ": " + column + " is required",
          );
        if (/\s/.test(values[column]))
          throw hl.validationError(
            "volumes",
            label + ": " + column + " cannot contain whitespace",
          );
      }
      if (values.gid && !values.uid)
        throw hl.validationError(
          "volumes",
          label + ": gid cannot be set without uid",
        );
      for (const column of ["uid", "gid"]) {
        const value = values[column];
        if (!value) continue;
        if (!/^\d+$/.test(value) || Number(value) > 4294967295)
          throw hl.validationError(
            "volumes",
            label +
              ": " +
              column +
              " must be a whole number between 0 and 4294967295",
          );
      }
    }
  }

  function serialize(wrapper) {
    return Array.from(wrapper.querySelectorAll('[data-role="volume-row"]'))
      .map(serializeRow)
      .filter(Boolean)
      .join("\n");
  }

  function sync(wrapper) {
    const hidden = wrapper.querySelector('[data-name="volumes"]');
    if (hidden) hidden.value = serialize(wrapper);
  }

  function collectServices(state, initial) {
    const names = [];
    const add = (value) => {
      const name = String(value || "").trim();
      if (name && !names.includes(name)) names.push(name);
    };
    for (const name of state.selectedServices || []) add(name);
    const preset =
      window.hlWizardSource &&
      window.hlWizardSource.presetEntry(state.presetName);
    for (const name of (preset && preset.services) || []) add(name);
    const discovered = state.details && state.details.discovered;
    for (const service of (discovered && discovered.services) || [])
      add(service.name);
    for (const row of initial) add(row.service);
    return names;
  }

  function serviceControl(hl, value, candidates) {
    if (!candidates.length) {
      const input = hl.el("input");
      input.type = "text";
      input.dataset.column = "service";
      input.placeholder = PLACEHOLDERS.service;
      input.setAttribute("aria-label", ARIA_LABELS.service);
      input.value = value || "";
      return input;
    }
    const options = candidates.slice();
    if (value && !options.includes(value)) options.push(value);
    const select = hl.el("select");
    select.dataset.column = "service";
    select.setAttribute("aria-label", ARIA_LABELS.service);
    for (const name of options) {
      const option = hl.el("option", "", name);
      option.value = name;
      select.appendChild(option);
    }
    if (value) select.value = value;
    return select;
  }

  function buildRow(hl, data, candidates, wrapper) {
    const row = hl.el("div", "volume-row");
    row.dataset.role = "volume-row";
    row.appendChild(serviceControl(hl, data.service || "", candidates));
    for (const column of COLUMNS.slice(1)) {
      const input = hl.el("input");
      input.type = "text";
      input.dataset.column = column;
      input.placeholder = PLACEHOLDERS[column];
      input.setAttribute("aria-label", ARIA_LABELS[column]);
      input.value = data[column] || "";
      if (column === "uid" || column === "gid") input.inputMode = "numeric";
      row.appendChild(input);
    }
    const remove = hl.el("button", "secondary", "Remove");
    remove.type = "button";
    remove.setAttribute("aria-label", "Remove volume mapping");
    remove.addEventListener("click", () => {
      row.remove();
      sync(wrapper);
    });
    row.appendChild(remove);
    return row;
  }

  function presetRows(state) {
    const preset =
      window.hlWizardSource &&
      window.hlWizardSource.presetEntry(state.presetName);
    const paths = (preset && preset.persistent_paths) || [];
    return paths.map((path) => ({
      service: path.service || "",
      container_path: path.container_path || "",
      host_subpath: path.host_subpath || "",
      uid: String(path.uid ?? ""),
      gid: String(path.gid ?? ""),
    }));
  }

  function render(fields, spec) {
    const hl = window.hlCore;
    const state = window.hlWizardState || {};
    const wrapper = hl.el("div", "field volume-editor");
    const label = hl.el("label", "", spec.label || "Volume mappings");
    wrapper.appendChild(label);
    const existing = fields.querySelector('[data-name="volumes"]');
    const initialText = (existing && existing.value) || spec.value || "";
    const initial = initialText ? parse(initialText) : presetRows(state);
    const candidates = collectServices(state, initial);
    const hidden = hl.el("textarea");
    hidden.classList.add("hidden");
    hidden.dataset.name = spec.name || "volumes";
    hidden.setAttribute("aria-hidden", "true");
    hidden.tabIndex = -1;
    wrapper.appendChild(hidden);
    const rows = hl.el("div", "volume-rows");
    const head = hl.el("div", "volume-row volume-head");
    for (const title of HEADERS) {
      head.appendChild(hl.el("span", "", title));
    }
    head.appendChild(hl.el("span", "", ""));
    rows.appendChild(head);
    for (const data of initial)
      rows.appendChild(buildRow(hl, data, candidates, wrapper));
    wrapper.appendChild(rows);
    const add = hl.el("button", "secondary", "Add mapping");
    add.type = "button";
    add.addEventListener("click", () => {
      rows.appendChild(buildRow(hl, {}, candidates, wrapper));
      sync(wrapper);
    });
    wrapper.appendChild(add);
    wrapper.appendChild(hl.el("div", "hint", spec.hint || OWNERSHIP_HINT));
    rows.addEventListener("input", () => sync(wrapper));
    rows.addEventListener("change", () => sync(wrapper));
    fields.appendChild(wrapper);
    sync(wrapper);
  }

  window.hlWizardVolumes = {
    render: render,
    parse: parse,
    serialize: serialize,
    sync: sync,
    validate: validate,
  };
})();
