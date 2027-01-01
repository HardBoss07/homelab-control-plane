// Offline unit tests for the wizard source-selection special case.
import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import test from "node:test";
import vm from "node:vm";

const sourcePath = path.resolve(
  import.meta.dirname,
  "../../crates/hl-web/src/ui/js/wizard/source.js",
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
  if (selector.startsWith("."))
    return node.className.split(" ").includes(selector.slice(1));
  return node.tagName.toLowerCase() === selector.toLowerCase();
}

function descendants(node, found = []) {
  for (const child of node.children) {
    found.push(child);
    descendants(child, found);
  }
  return found;
}

function makeNode(tag, className = "") {
  const node = {
    tagName: tag.toUpperCase(),
    className,
    children: [],
    dataset: {},
    attributes: {},
    id: "",
    type: "",
    value: "",
    disabled: false,
    selected: false,
    textContent: "",
    parent: null,
    listeners: {},
    setAttribute(name, value) {
      this.attributes[name] = String(value);
    },
    appendChild(child) {
      child.parent = this;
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
    closest(selector) {
      let current = this;
      while (current) {
        if (matches(current, selector)) return current;
        current = current.parent;
      }
      return null;
    },
    contains(node) {
      return this === node || descendants(this).includes(node);
    },
    replaceWith(next) {
      const parent = this.parent;
      if (!parent) return;
      const index = parent.children.indexOf(this);
      parent.children[index] = next;
      next.parent = parent;
    },
  };
  return node;
}

function loadSource(presets) {
  const state = { presetName: null, selectedServices: [], details: {} };
  const context = {
    window: {
      hlWizardState: state,
      hlWizardFormFields: {
        fieldId: (name) => "wizard-field-" + name,
      },
    },
  };
  const errors = [];
  const hl = {
    el(tag, className = "", text = "") {
      const node = makeNode(tag, className);
      if (text !== "") node.textContent = text;
      return node;
    },
    api: async () => ({ presets }),
    notifyError(error) {
      errors.push(error);
    },
  };
  vm.runInNewContext(source, context, { filename: sourcePath });
  return { sourceModule: context.window.hlWizardSource, hl, state, errors };
}

function buildFields(sourceType) {
  const fields = makeNode("div");
  const sourceSelect = makeNode("select");
  sourceSelect.dataset.name = "source_type";
  sourceSelect.value = sourceType;
  fields.appendChild(sourceSelect);
  const buildMode = makeNode("input");
  buildMode.dataset.name = "build_mode";
  fields.appendChild(buildMode);
  const field = makeNode("div", "field");
  const label = makeNode("label");
  const marker = makeNode("span", "req");
  label.appendChild(marker);
  const location = makeNode("input");
  location.dataset.name = "location";
  location.id = "wizard-field-location";
  field.appendChild(label);
  field.appendChild(location);
  fields.appendChild(field);
  return { fields, sourceSelect, buildMode, label, location, field };
}

test("git source swaps location to a text input that keeps the field id", () => {
  const { sourceModule, hl, state } = loadSource([]);
  const built = buildFields("git");
  sourceModule.attach(hl, built.fields);
  const location = built.fields.querySelector('[data-name="location"]');
  assert.equal(location.tagName, "INPUT");
  assert.equal(
    location.id,
    "wizard-field-location",
    "label htmlFor target must survive the swap",
  );
  assert.equal(location.dataset.name, "location");
  assert.equal(location.placeholder, "https://github.com/owner/repo.git");
  assert.equal(built.label.textContent, "Git repository URL");
  assert.equal(built.buildMode.value, "ghcr");
  assert.equal(built.buildMode.disabled, false);
  assert.equal(state.presetName, null);
});

test("preset source swaps location to a select that keeps the field id", async () => {
  const presets = [
    {
      name: "nextcloud",
      description: "Nextcloud suite",
      services: ["nextcloud", "nextcloud_db"],
      default_port: 8080,
      secrets: [{ env_key: "NEXTCLOUD_ADMIN_PASSWORD", required: true }],
      recommended_exposure: "zero-trust",
    },
  ];
  const { sourceModule, hl, state, errors } = loadSource(presets);
  const built = buildFields("preset");
  sourceModule.attach(hl, built.fields);
  // The catalog fetch is async, so let the replacement settle before asserting.
  await new Promise((resolve) => setTimeout(resolve, 0));
  assert.deepEqual(errors, []);
  const location = built.fields.querySelector('[data-name="location"]');
  assert.equal(location.tagName, "SELECT");
  assert.equal(
    location.id,
    "wizard-field-location",
    "label htmlFor target must survive the swap",
  );
  assert.equal(location.dataset.name, "location");
  const options = location.children.map((option) => option.value);
  assert.deepEqual(options, ["", "nextcloud"]);
  assert.equal(location.children[0].disabled, true);
  assert.equal(location.children[0].selected, true);
  assert.equal(built.label.textContent, "Preset name");
  assert.equal(built.buildMode.value, "image");
  assert.equal(built.buildMode.disabled, true);
  // The select tracks the chosen preset for the backup-hook step.
  location.value = "nextcloud";
  location.listeners.change();
  assert.equal(state.presetName, "nextcloud");
});
