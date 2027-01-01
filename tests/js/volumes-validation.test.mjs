// Offline unit tests for wizard volume editor validation edge cases.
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
    textContent: "",
    type: "",
    value: "",
    classList: { add() {} },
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
      return (
        descendants(this).find((child) => matches(child, selector)) || null
      );
    },
    querySelectorAll(selector) {
      return descendants(this).filter((child) => matches(child, selector));
    },
    remove() {},
  };
  return node;
}

function loadVolumes() {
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
      hlWizardState: {
        presetName: null,
        selectedServices: ["web_app"],
        details: {},
      },
      hlWizardSource: { presetEntry: () => null },
    },
  };
  vm.runInNewContext(source, context, { filename: sourcePath });
  return { volumes: context.window.hlWizardVolumes, hl: context.window.hlCore };
}

function renderEditor(volumes) {
  const fields = makeElement("div");
  volumes.render(fields, { name: "volumes", placeholder: "", hint: "" });
  const wrapper = fields.children.find(
    (child) => child.className === "field volume-editor",
  );
  const add = descendants(wrapper).find(
    (node) => node.tagName === "BUTTON" && node.textContent === "Add mapping",
  );
  add.listeners.click();
  const rows = wrapper.querySelectorAll('[data-role="volume-row"]');
  return { wrapper, row: rows[rows.length - 1] };
}

function setRow(row, values) {
  for (const [column, value] of Object.entries(values)) {
    row.querySelector('[data-column="' + column + '"]').value = value;
  }
}

test("whitespace paths and non-integer ownership values fail validation", () => {
  const { volumes, hl } = loadVolumes();
  const { wrapper, row } = renderEditor(volumes);
  setRow(row, {
    service: "web_app",
    container_path: "/var/www my app",
    host_subpath: "var-www-html",
  });
  assert.throws(
    () => volumes.validate(wrapper, hl),
    /volume row 1: container_path cannot contain whitespace/,
  );
  setRow(row, { container_path: "/var/www/html", uid: "abc" });
  assert.throws(
    () => volumes.validate(wrapper, hl),
    /volume row 1: uid must be a whole number/,
  );
  setRow(row, { uid: "33", gid: "-1" });
  assert.throws(
    () => volumes.validate(wrapper, hl),
    /volume row 1: gid must be a whole number/,
  );
  setRow(row, { uid: "33", gid: "4294967296" });
  assert.throws(
    () => volumes.validate(wrapper, hl),
    /volume row 1: gid must be a whole number/,
  );
});
