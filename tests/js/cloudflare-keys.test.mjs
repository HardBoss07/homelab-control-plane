// Offline unit tests for the Cloudflare credential step contract. The web
// daemon verifies only CF_API_TOKEN, CF_ACCOUNT_ID, and CF_ZONE_ID in
// verify_cloudflare() (crates/homelab-d/src/web/wizard/step.rs); CF_TUNNEL_ID
// is collected later by the separate tunnel-setup step. These tests pin the
// frontend field spec and client-side validator to that three-key contract so
// the hint text and required-key set cannot drift back to four keys (F-38).
import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import test from "node:test";
import vm from "node:vm";

const wizardDir = path.resolve(
  import.meta.dirname,
  "../../crates/hl-web/src/ui/js/wizard",
);
const dataPath = path.join(wizardDir, "data.js");
const fieldsPath = path.join(wizardDir, "data-fields.js");
const validatePath = path.join(wizardDir, "validate.js");

const dataSrc = fs.readFileSync(dataPath, "utf8");
const fieldsSrc = fs.readFileSync(fieldsPath, "utf8");
const validateSrc = fs.readFileSync(validatePath, "utf8");

const REQUIRED_KEYS = ["CF_API_TOKEN", "CF_ACCOUNT_ID", "CF_ZONE_ID"];

function loadWizard() {
  const context = {
    window: {},
    // validate.js references the shared env-key pattern as a bare global.
    ENV_KEY_PATTERN: /^[A-Za-z_][A-Za-z0-9_]*$/,
  };
  vm.runInNewContext(dataSrc, context, { filename: dataPath });
  vm.runInNewContext(fieldsSrc, context, { filename: fieldsPath });
  vm.runInNewContext(validateSrc, context, { filename: validatePath });
  return context.window;
}

function makeHl() {
  return {
    validationError(field, message) {
      const error = new Error(message);
      error.field = field;
      return error;
    },
  };
}

function secretsFor(keys) {
  const out = {};
  for (const key of keys) out[key] = "value-" + key;
  return out;
}

test("cloudflare-credentials field spec lists only the three required keys", () => {
  const win = loadWizard();
  const spec = win.hlWizardData.FIELDS["cloudflare-credentials"][0];
  assert.equal(spec.name, "secrets");
  assert.equal(spec.type, "lines");
  // Placeholder shows exactly the three keys the daemon verifies.
  for (const key of REQUIRED_KEYS) {
    assert.match(spec.placeholder, new RegExp(key + "="));
    assert.match(spec.hint, new RegExp(key));
  }
  // CF_TUNNEL_ID must not appear as a required input in the placeholder.
  assert.doesNotMatch(spec.placeholder, /CF_TUNNEL_ID/);
  // The hint may explain CF_TUNNEL_ID is supplied elsewhere, but the
  // "Keys:" list of required inputs must not include it.
  const keysList = /Keys:\s*([^.]*)\./.exec(spec.hint);
  assert.ok(keysList, "hint must enumerate the required keys");
  assert.doesNotMatch(keysList[1], /CF_TUNNEL_ID/);
});

test("cloudflare-setup label matches the same three-key contract", () => {
  const win = loadWizard();
  const spec = win.hlWizardData.FIELDS["cloudflare-setup"][0];
  assert.equal(spec.name, "secrets");
  for (const key of REQUIRED_KEYS) assert.match(spec.label, new RegExp(key));
  assert.doesNotMatch(spec.label, /CF_TUNNEL_ID/);
});

test("client validation accepts the three keys without CF_TUNNEL_ID", () => {
  const win = loadWizard();
  const hl = makeHl();
  // Three keys satisfy the gate; CF_TUNNEL_ID is not required.
  win.hlWizardValidate.validateStep(hl, "cloudflare-credentials", {
    secrets: secretsFor(REQUIRED_KEYS),
  });
  // An extra CF_TUNNEL_ID value is tolerated, not rejected.
  win.hlWizardValidate.validateStep(hl, "cloudflare-credentials", {
    secrets: { ...secretsFor(REQUIRED_KEYS), CF_TUNNEL_ID: "tunnel-abc" },
  });
});

test("client validation names the missing key and never mentions CF_TUNNEL_ID", () => {
  const win = loadWizard();
  const hl = makeHl();
  for (const missing of REQUIRED_KEYS) {
    const present = REQUIRED_KEYS.filter((key) => key !== missing);
    assert.throws(
      () =>
        win.hlWizardValidate.validateStep(hl, "cloudflare-credentials", {
          secrets: secretsFor(present),
        }),
      (error) => {
        assert.match(error.message, new RegExp("Cloudflare value " + missing));
        assert.doesNotMatch(error.message, /CF_TUNNEL_ID/);
        return true;
      },
    );
  }
});
