// Offline unit tests for wizard special step renderers.
import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import test from "node:test";
import vm from "node:vm";

const specialPath = path.resolve(
  import.meta.dirname,
  "../../crates/hl-web/src/ui/js/wizard/special.js",
);
const source = fs.readFileSync(specialPath, "utf8");

function makeNode(tag, className = "", text = "") {
  return {
    tagName: tag.toUpperCase(),
    className,
    textContent: text,
    children: [],
    dataset: {},
    type: "",
    value: "",
    attributes: {},
    setAttribute(name, value) {
      this.attributes[name] = String(value);
    },
    appendChild(child) {
      this.children.push(child);
      return child;
    },
    addEventListener() {},
  };
}

function loadSpecial(secretSpecs, presetOverrides = {}, controlsHook = null) {
  const context = {
    window: {
      hlCore: {
        el(tag, className, text) {
          return makeNode(tag, className, text);
        },
      },
      hlWizardData: { FIELDS: {} },
      hlWizardState: { presetName: "demo" },
      hlWizardSource: {
        presetEntry: () => ({
          name: "demo",
          secrets: secretSpecs,
          ...presetOverrides,
        }),
      },
      hlWizardFieldControls: {
        attachPasswordControls:
          controlsHook || (() => makeNode("div", "password-controls")),
      },
      hlWizardPassword: { generate: () => "generated" },
      hlWizardApi: { clearStepErrors() {} },
    },
    document: { createTextNode: (text) => ({ text }) },
  };
  vm.runInNewContext(source, context, { filename: specialPath });
  return context.window.hlWizardSpecial;
}

test("secret field renders hint after password input row", () => {
  const special = loadSpecial([
    {
      env_key: "SECRET_KEY",
      label: "Secret",
      description: "Secret hint",
      required: true,
    },
  ]);
  const fields = makeNode("div");
  special.renderers["scoped-secrets"](fields);
  const wrapper = fields.children[0];
  const tags = wrapper.children.map((child) => child.className);
  const rowIndex = tags.indexOf("password-input-row");
  const hintIndex = tags.indexOf("hint");
  assert.ok(rowIndex >= 0, "password input row missing");
  assert.ok(hintIndex > rowIndex, "hint must render after password row");
  assert.equal(wrapper.children[hintIndex].textContent, "Secret hint");
});

test("non-password generatable field places Generate beside input above hint", () => {
  const special = loadSpecial([
    {
      env_key: "WEBHOOK_SECRET",
      label: "Webhook secret",
      description: "Shown once",
      masked: false,
      generatable: true,
    },
  ]);
  const fields = makeNode("div");
  special.renderers["scoped-secrets"](fields);
  const wrapper = fields.children[0];
  const rowIndex = wrapper.children.findIndex(
    (child) => child.className === "password-input-row",
  );
  assert.ok(rowIndex >= 0, "generatable input row missing");
  const row = wrapper.children[rowIndex];
  assert.equal(row.children.length, 2);
  assert.equal(row.children[0].tagName, "INPUT");
  assert.equal(row.children[1].textContent, "Generate");
  const hintIndex = wrapper.children.findIndex(
    (child) => child.className === "hint",
  );
  assert.ok(hintIndex > rowIndex, "hint must render after generate row");
});

test("required secret asterisk is aria-hidden decoration", () => {
  const special = loadSpecial([
    { env_key: "REQ_KEY", label: "Required", required: true },
  ]);
  const fields = makeNode("div");
  special.renderers["scoped-secrets"](fields);
  const label = fields.children[0].children[0];
  const marker = label.children[0];
  assert.equal(marker.className, "req");
  assert.equal(marker.attributes["aria-hidden"], "true");
});

test("required preset secret inputs set required and aria-required, optional ones do not", () => {
  const special = loadSpecial([
    { env_key: "REQ_KEY", label: "Required", required: true },
    { env_key: "OPT_KEY", label: "Optional" },
  ]);
  const fields = makeNode("div");
  special.renderers["scoped-secrets"](fields);
  const requiredInput = fields.children[0].children[1].children[0];
  const optionalInput = fields.children[1].children[1].children[0];
  assert.equal(requiredInput.tagName, "INPUT");
  assert.equal(requiredInput.required, true);
  assert.equal(requiredInput.attributes["aria-required"], "true");
  assert.ok(!optionalInput.required);
  assert.equal(optionalInput.attributes["aria-required"], undefined);
});

test("prefillBackupHook fills a blank hook and preserves a custom command", () => {
  const special = loadSpecial([], { backup_hook: "pg_dump -U app app" });
  const blankInput = { value: "" };
  special.prefillBackupHook({ querySelector: () => blankInput });
  assert.equal(blankInput.value, "pg_dump -U app app");

  const customInput = { value: "custom dump --all" };
  special.prefillBackupHook({ querySelector: () => customInput });
  assert.equal(customInput.value, "custom dump --all");
});

test("scoped password fields attach show/hide and copy controls", () => {
  const calls = [];
  const special = loadSpecial(
    [
      { env_key: "MASKED", label: "Masked secret" },
      { env_key: "VISIBLE", label: "Visible setting", masked: false },
    ],
    {},
    (input) => {
      calls.push(input);
      const controls = makeNode("div", "password-controls");
      const toggle = makeNode("button", "secondary", "Show");
      toggle.dataset.role = "password-toggle";
      controls.appendChild(toggle);
      const copy = makeNode("button", "secondary", "Copy");
      copy.dataset.role = "password-copy";
      controls.appendChild(copy);
      return controls;
    },
  );
  const fields = makeNode("div");
  special.renderers["scoped-secrets"](fields);
  assert.equal(calls.length, 1, "only masked fields attach password controls");
  assert.equal(calls[0].type, "password");
  const controls = fields.children[0].children[1].children[1];
  assert.equal(controls.className, "password-controls");
  assert.equal(controls.children[0].dataset.role, "password-toggle");
  assert.equal(controls.children[1].dataset.role, "password-copy");
});

test("volume-mapping renderer delegates to the structured volume editor", () => {
  const spec = { name: "volumes", label: "Volume mappings", hint: "hint" };
  let rendered = null;
  const context = {
    window: {
      hlCore: { el: (tag, className, text) => makeNode(tag, className, text) },
      hlWizardData: { FIELDS: { "volume-mapping": [spec] } },
      hlWizardState: {},
      hlWizardVolumes: {
        render(fields, fieldSpec) {
          rendered = { fields, fieldSpec };
        },
      },
      hlWizardSource: {},
      hlWizardFieldControls: {},
      hlWizardApi: {},
    },
    document: { createTextNode: (text) => ({ text }) },
  };
  vm.runInNewContext(source, context, { filename: specialPath });
  const fields = makeNode("div");
  context.window.hlWizardSpecial.renderers["volume-mapping"](fields);
  assert.ok(rendered, "volume editor render must be called");
  assert.equal(rendered.fields, fields);
  assert.equal(rendered.fieldSpec, spec);
});
