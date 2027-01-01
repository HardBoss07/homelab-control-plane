// Offline unit tests for the structured wizard volume mapping editor.
import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import test from "node:test";
import vm from "node:vm";

const sourcePath = path.resolve(
  import.meta.dirname,
  "../../crates/hl-web/src/ui/js/wizard/volumes.js",
);
const source = fs.readFileSync(sourcePath, "utf8");
// serviceControl() is module-internal, so the harness exposes it through a
// test-only copy of the source. The production file is never modified.
const instrumentedSource = source.replace(
  "window.hlWizardVolumes = {",
  "window.hlWizardVolumesTestHook = { serviceControl: serviceControl };\n  window.hlWizardVolumes = {",
);

function matches(node, selector) {
  const data = /^\[data-([a-z-]+)="([^"]+)"\]$/.exec(selector);
  if (data) {
    const key = data[1].replace(/-([a-z])/g, (_, letter) =>
      letter.toUpperCase(),
    );
    return node.dataset[key] === data[2];
  }
  return node.tagName.toLowerCase() === selector.toLowerCase();
}

function descendants(node, found = []) {
  for (const child of node.children) {
    found.push(child);
    descendants(child, found);
  }
  return found;
}

function makeElement(tag) {
  const node = {
    tagName: tag.toUpperCase(),
    attributes: {},
    children: [],
    dataset: {},
    listeners: {},
    className: "",
    placeholder: "",
    tabIndex: 0,
    textContent: "",
    type: "",
    value: "",
    classList: {
      add(name) {
        const names = node.className.split(" ").filter(Boolean);
        if (!names.includes(name)) names.push(name);
        node.className = names.join(" ");
      },
      contains(name) {
        return node.className.split(" ").includes(name);
      },
    },
    setAttribute(name, value) {
      this.attributes[name] = String(value);
    },
    appendChild(child) {
      child.parent = node;
      this.children.push(child);
      return child;
    },
    addEventListener(type, handler) {
      this.listeners[type] = handler;
    },
    querySelector(selector) {
      return (
        descendants(this).find((child) => matches(child, selector)) || null
      );
    },
    querySelectorAll(selector) {
      return descendants(this).filter((child) => matches(child, selector));
    },
    remove() {
      if (this.parent) {
        this.parent.children = this.parent.children.filter(
          (child) => child !== this,
        );
      }
    },
  };
  return node;
}

function loadVolumes(options = {}) {
  const { presetName = null, selectedServices = [], preset = null } = options;
  const context = {
    window: {
      hlCore: {
        el(tag, className, text) {
          const node = makeElement(tag);
          if (className) node.className = className;
          if (text !== undefined) node.textContent = text;
          return node;
        },
        validationError(field, message) {
          const error = new Error(message);
          error.field = field;
          return error;
        },
      },
      hlWizardState: { presetName, selectedServices, details: {} },
      hlWizardSource: { presetEntry: () => preset },
    },
  };
  vm.runInNewContext(instrumentedSource, context, { filename: sourcePath });
  return {
    volumes: context.window.hlWizardVolumes,
    hl: context.window.hlCore,
    serviceControl: context.window.hlWizardVolumesTestHook.serviceControl,
  };
}

function renderEditor(volumes, existingText = "") {
  const fields = makeElement("div");
  if (existingText) {
    const existing = makeElement("textarea");
    existing.dataset.name = "volumes";
    existing.value = existingText;
    fields.appendChild(existing);
  }
  volumes.render(fields, { name: "volumes", placeholder: "", hint: "" });
  const wrapper = fields.children.find(
    (child) => child.className === "field volume-editor",
  );
  const hidden = wrapper.querySelector('[data-name="volumes"]');
  return { fields, wrapper, hidden };
}

function addRow(wrapper) {
  const add = descendants(wrapper).find(
    (node) => node.tagName === "BUTTON" && node.textContent === "Add mapping",
  );
  add.listeners.click();
  const rows = wrapper.querySelectorAll('[data-role="volume-row"]');
  return rows[rows.length - 1];
}

function setRow(row, values) {
  for (const [column, value] of Object.entries(values)) {
    const input = row.querySelector('[data-column="' + column + '"]');
    input.value = value;
  }
}

test("non-preset stack starts with zero rows and no placeholder services", () => {
  const { volumes } = loadVolumes({ selectedServices: ["web_app"] });
  const fields = makeElement("div");
  volumes.render(fields, {
    name: "volumes",
    placeholder:
      "nextcloud /var/www/html var-www-html 33 33\nnextcloud_db /var/lib/mysql var-lib-mysql 999 999",
    hint: "",
  });
  const wrapper = fields.children[0];
  const hidden = wrapper.querySelector('[data-name="volumes"]');
  assert.equal(hidden.value, "");
  assert.equal(wrapper.querySelectorAll('[data-role="volume-row"]').length, 0);
  const add = descendants(wrapper).find(
    (node) => node.tagName === "BUTTON" && node.textContent === "Add mapping",
  );
  add.listeners.click();
  const options = wrapper
    .querySelectorAll("option")
    .map((option) => option.value);
  assert.deepEqual(options, ["web_app"]);
  assert.equal(options.includes("nextcloud"), false);
  assert.equal(options.includes("nextcloud_db"), false);
});

test("add mapping with candidate service emits no stray service line", () => {
  const { volumes, hl } = loadVolumes({ selectedServices: ["web_app"] });
  const { wrapper, hidden } = renderEditor(volumes);
  const row = addRow(wrapper);
  // The candidate select defaults to its first option in a browser.
  row.querySelector('[data-column="service"]').value = "web_app";
  volumes.sync(wrapper);
  assert.equal(hidden.value, "");
  volumes.validate(wrapper, hl);
  setRow(row, {
    container_path: "/var/www/html",
    host_subpath: "var-www-html",
    uid: "33",
    gid: "33",
  });
  volumes.sync(wrapper);
  assert.equal(hidden.value, "web_app /var/www/html var-www-html 33 33");
});

test("gid without uid fails validation instead of shifting columns", () => {
  const { volumes, hl } = loadVolumes({ selectedServices: ["web_app"] });
  const { wrapper, hidden } = renderEditor(volumes);
  const row = addRow(wrapper);
  setRow(row, {
    service: "web_app",
    container_path: "/var/www/html",
    host_subpath: "var-www-html",
    gid: "2000",
  });
  volumes.sync(wrapper);
  assert.equal(hidden.value, "");
  assert.throws(
    () => volumes.validate(wrapper, hl),
    /volume row 1: gid cannot be set without uid/,
  );
});

test("partially populated rows fail validation naming row and field", () => {
  const { volumes, hl } = loadVolumes({ selectedServices: ["web_app"] });
  const { wrapper } = renderEditor(volumes);
  const row = addRow(wrapper);
  setRow(row, { service: "web_app", container_path: "/var/www/html" });
  assert.throws(
    () => volumes.validate(wrapper, hl),
    /volume row 1: host_subpath is required/,
  );
  setRow(row, { host_subpath: "var-www-html", service: "" });
  assert.throws(
    () => volumes.validate(wrapper, hl),
    /volume row 1: service is required/,
  );
  setRow(row, {
    service: "web_app",
    container_path: "",
    host_subpath: "var-www-html",
  });
  assert.throws(
    () => volumes.validate(wrapper, hl),
    /volume row 1: container_path is required/,
  );
});

test("valid 3, 4, and 5 column rows serialize by exact position", () => {
  const { volumes } = loadVolumes();
  const text =
    "web /var/www/html var-www-html\n" +
    "web /data data 1000\n" +
    "web /cache cache 1000 1000";
  const { hidden } = renderEditor(volumes, text);
  assert.equal(hidden.value, text);
});

test("preset stack loads structured persistent paths into rows", () => {
  const preset = {
    services: ["nextcloud", "nextcloud_db"],
    persistent_paths: [
      {
        service: "nextcloud",
        container_path: "/var/www/html",
        host_subpath: "var-www-html",
        uid: 33,
        gid: 33,
      },
      {
        service: "nextcloud_db",
        container_path: "/var/lib/mysql",
        host_subpath: "var-lib-mysql",
        uid: 999,
        gid: 999,
      },
    ],
  };
  const { volumes } = loadVolumes({ presetName: "nextcloud", preset });
  const fields = makeElement("div");
  volumes.render(fields, { name: "volumes", placeholder: "", hint: "" });
  const wrapper = fields.children[0];
  const hidden = wrapper.querySelector('[data-name="volumes"]');
  assert.equal(wrapper.querySelectorAll('[data-role="volume-row"]').length, 2);
  assert.equal(
    hidden.value,
    "nextcloud /var/www/html var-www-html 33 33\nnextcloud_db /var/lib/mysql var-lib-mysql 999 999",
  );
});

test("a service value outside the candidate list stays in its own row select", () => {
  const { volumes } = loadVolumes({ selectedServices: ["web_app"] });
  const { wrapper } = renderEditor(volumes, "web_app /data data");
  const rows = wrapper.querySelectorAll('[data-role="volume-row"]');
  assert.equal(rows.length, 1, "one initial row");
  const firstSelect = rows[0].querySelector('[data-column="service"]');
  // render() folds initial-row services into the shared candidate list, so a
  // value outside that list can only be expressed by setting the select after
  // render. serviceControl() must not push it back into the shared array.
  firstSelect.value = "custom_svc";
  const second = addRow(wrapper);
  const third = addRow(wrapper);
  assert.equal(firstSelect.value, "custom_svc");
  const secondOptions = second
    .querySelector('[data-column="service"]')
    .children.map((option) => option.value);
  const thirdOptions = third
    .querySelector('[data-column="service"]')
    .children.map((option) => option.value);
  assert.equal(
    secondOptions.includes("custom_svc"),
    false,
    "added row must not inherit the out-of-list service",
  );
  assert.equal(
    thirdOptions.includes("custom_svc"),
    false,
    "added row must not inherit the out-of-list service",
  );
  assert.deepEqual(secondOptions, ["web_app"]);
  assert.deepEqual(thirdOptions, ["web_app"]);
});

test("serviceControl keeps an out-of-list custom service as an option and selects it", () => {
  const { hl, serviceControl } = loadVolumes();
  const candidates = ["web_app"];
  const select = serviceControl(hl, "custom_svc", candidates);
  const options = select.children.map((option) => option.value);
  assert.equal(select.tagName, "SELECT");
  assert.equal(select.dataset.column, "service");
  assert.equal(
    select.attributes["aria-label"],
    "Service name for this volume mapping",
  );
  assert.deepEqual(
    options,
    ["web_app", "custom_svc"],
    "custom service is preserved as an extra option",
  );
  assert.equal(select.value, "custom_svc", "the custom value stays selected");
  assert.deepEqual(
    candidates,
    ["web_app"],
    "the shared candidate list is never mutated",
  );
});

test("every row control carries a non-empty aria-label", () => {
  const preset = {
    services: ["nextcloud", "nextcloud_db"],
    persistent_paths: [
      {
        service: "nextcloud",
        container_path: "/var/www/html",
        host_subpath: "var-www-html",
      },
    ],
  };
  const { volumes } = loadVolumes({ presetName: "nextcloud", preset });
  const { wrapper } = renderEditor(volumes);
  addRow(wrapper);
  const rows = wrapper.querySelectorAll('[data-role="volume-row"]');
  assert.ok(rows.length >= 2, "preset row and one added row");
  for (const row of rows) {
    const controls = descendants(row).filter(
      (node) =>
        ["INPUT", "SELECT"].includes(node.tagName) && node.dataset.column,
    );
    assert.equal(
      controls.length,
      5,
      "service, container_path, host_subpath, uid, gid",
    );
    for (const control of controls) {
      const label = control.attributes["aria-label"];
      assert.ok(
        typeof label === "string" && label.trim().length > 0,
        control.dataset.column + " control is missing an aria-label",
      );
    }
  }
});

test("render defaults hidden name and uses fallback ownership hint", () => {
  const { volumes } = loadVolumes();
  const fields = makeElement("div");
  volumes.render(fields, { label: "Volumes", hint: "" });
  const wrapper = fields.children[0];
  const hidden = wrapper.querySelector('[data-name="volumes"]');
  assert.equal(hidden.dataset.name, "volumes");
  assert.equal(hidden.classList.contains("hidden"), true);
  const hint = descendants(wrapper).find((node) => node.className === "hint");
  assert.match(
    hint.textContent,
    /Ownership hints: 33 = www-data \(web\), 999 = mysql/,
  );

  const customFields = makeElement("div");
  volumes.render(customFields, {
    name: "mounted",
    label: "Volumes",
    hint: "Custom hint",
  });
  const customWrapper = customFields.children[0];
  const customHidden = customWrapper.querySelector('[data-name="mounted"]');
  assert.equal(customHidden.dataset.name, "mounted");
  const customHint = descendants(customWrapper).find(
    (node) => node.className === "hint",
  );
  assert.equal(customHint.textContent, "Custom hint");
});

test("row input events sync the hidden field and remove clears the mapping", () => {
  const { volumes } = loadVolumes({ selectedServices: ["web_app"] });
  const { wrapper, hidden } = renderEditor(volumes);
  const row = addRow(wrapper);
  setRow(row, {
    service: "web_app",
    container_path: "/var/www/html",
    host_subpath: "var-www-html",
  });
  const rows = descendants(wrapper).find(
    (node) => node.className === "volume-rows",
  );
  assert.ok(rows.listeners.input, "rows container wires input sync");
  rows.listeners.input();
  assert.equal(hidden.value, "web_app /var/www/html var-www-html");

  const remove = descendants(row).find(
    (node) => node.tagName === "BUTTON" && node.textContent === "Remove",
  );
  remove.listeners.click();
  assert.equal(hidden.value, "");
  assert.equal(rows.children.length, 1, "only the header row remains");
});
