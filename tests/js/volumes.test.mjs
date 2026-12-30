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

function matches(node, selector) {
  const data = /^\[data-([a-z-]+)="([^"]+)"\]$/.exec(selector);
  if (data) {
    const key = data[1].replace(/-([a-z])/g, (_, letter) => letter.toUpperCase());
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
    },
    setAttribute(name, value) {
      this.attributes[name] = String(value);
    },
    appendChild(child) {
      this.children.push(child);
      return child;
    },
    addEventListener(type, handler) {
      this.listeners[type] = handler;
    },
    querySelector(selector) {
      return descendants(this).find((child) => matches(child, selector)) || null;
    },
    querySelectorAll(selector) {
      return descendants(this).filter((child) => matches(child, selector));
    },
    remove() {},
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
  vm.runInNewContext(source, context, { filename: sourcePath });
  return { volumes: context.window.hlWizardVolumes, hl: context.window.hlCore };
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
  const wrapper = fields.children.find((child) => child.className === "field volume-editor");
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
  const options = wrapper.querySelectorAll("option").map((option) => option.value);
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
  assert.throws(() => volumes.validate(wrapper, hl), /volume row 1: host_subpath is required/);
  setRow(row, { host_subpath: "var-www-html", service: "" });
  assert.throws(() => volumes.validate(wrapper, hl), /volume row 1: service is required/);
  setRow(row, { service: "web_app", container_path: "", host_subpath: "var-www-html" });
  assert.throws(() => volumes.validate(wrapper, hl), /volume row 1: container_path is required/);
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
