// Offline unit tests for guided wizard form field helpers and visibility.
import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import test from "node:test";
import vm from "node:vm";

const formPath = path.resolve(
  import.meta.dirname,
  "../../crates/hl-web/src/ui/js/wizard/form.js",
);
const source = fs.readFileSync(formPath, "utf8");
const fieldsPath = path.resolve(
  import.meta.dirname,
  "../../crates/hl-web/src/ui/js/wizard/form-fields.js",
);
const fieldsSource = fs.readFileSync(fieldsPath, "utf8");

function makeNode(tag = "div") {
  return {
    tagName: tag.toUpperCase(),
    children: [],
    dataset: {},
    appendChild(child) {
      this.children.push(child);
      return child;
    },
  };
}

function loadFields(presetServices) {
  const context = {
    window: {
      hlWizardData: { TEXTAREA_ROWS: 4, MAX_LINES: 10, MAX_LINE_LENGTH: 100 },
      hlWizardSource: {
        presetEntry: () => ({ services: presetServices }),
      },
    },
    document: { createTextNode: (text) => ({ text }) },
  };
  vm.runInNewContext(fieldsSource, context, { filename: fieldsPath });
  const hl = { el: (tag, _cls, text) => Object.assign(makeNode(tag), { text }) };
  return { fields: context.window.hlWizardFormFields, hl };
}

test("form visibility toggles on currentStep presence only", () => {
  assert.match(
    source,
    /form\.classList\.toggle\("hidden", !state\.currentStep\)/,
  );
  assert.doesNotMatch(source, /specs\.length > 0/);
});

test("service checkboxes restore selectedServices before preset defaults", () => {
  const { fields, hl } = loadFields(["preset_only"]);
  const state = {
    presetName: "demo",
    selectedServices: ["manual_only"],
    details: {
      discovered: {
        services: [{ name: "preset_only" }, { name: "manual_only" }],
      },
    },
  };
  const group = fields.checksField({ name: "services" }, state, hl);
  const boxes = group.children.map((row) => row.children[0]);
  assert.equal(boxes[0].checked, undefined);
  assert.equal(boxes[1].checked, true);

  state.selectedServices = [];
  const presetGroup = fields.checksField({ name: "services" }, state, hl);
  const presetBoxes = presetGroup.children.map((row) => row.children[0]);
  assert.equal(presetBoxes[0].checked, true);
  assert.equal(presetBoxes[1].checked, undefined);
});

test("password inputs set autocomplete new-password", () => {
  assert.match(
    source,
    /if \(input\.type === "password"\) input\.autocomplete = "new-password";/,
  );
});
