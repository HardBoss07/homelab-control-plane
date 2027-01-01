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

function loadSpecial(secretSpecs) {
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
        presetEntry: () => ({ name: "demo", secrets: secretSpecs }),
      },
      hlWizardFieldControls: {
        attachPasswordControls: () => makeNode("div", "password-controls"),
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
  assert.equal(source.includes("wrapper.appendChild(row);"), true);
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
