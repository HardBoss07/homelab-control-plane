// Offline checks for wizard hint copy aligned with available console actions
// and current editor behavior.
import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import test from "node:test";
import vm from "node:vm";

const uiDir = path.resolve(
  import.meta.dirname,
  "../../crates/hl-web/src/ui/js/wizard",
);
const read = (name) => fs.readFileSync(path.join(uiDir, name), "utf8");

function loadFieldSpecs() {
  const context = { window: {} };
  vm.runInNewContext(read("data.js"), context, { filename: "data.js" });
  vm.runInNewContext(read("data-fields.js"), context, {
    filename: "data-fields.js",
  });
  return context.window.hlWizardData.FIELDS;
}

test("auto_deploy hint references available console actions", () => {
  const fields = loadFieldSpecs();
  const hint = fields["deployment-options"].find(
    (spec) => spec.name === "auto_deploy",
  ).hint;
  assert.ok(
    hint.includes(
      "use Start on the stack row or run Apply from the Apply panel",
    ),
  );
  assert.equal(hint.includes("run Deploy from the Stacks panel"), false);
});

test("backup_hook hint matches automatic autofill behavior", () => {
  const fields = loadFieldSpecs();
  const hint = fields["backup-hook"].find((spec) => spec.name === "hook").hint;
  assert.ok(
    hint.includes(
      "it is filled automatically; use the button above to restore it after editing",
    ),
  );
  assert.equal(hint.includes("a button above fills this field with it"), false);
});

test("volume_mapping hint describes the row editor", () => {
  const fields = loadFieldSpecs();
  const hint = fields["volume-mapping"].find(
    (spec) => spec.name === "volumes",
  ).hint;
  assert.ok(hint.includes("Use the row editor below to add mappings"));
  assert.equal(hint.includes("One mapping per line"), false);
});
