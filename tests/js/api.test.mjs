// Offline unit tests for the shared API client core: case-insensitive
// Content-Type handling in buildInit() and structured surfacing of
// invalid 2xx JSON bodies.
import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import test from "node:test";
import vm from "node:vm";

const sourcePath = path.resolve(
  import.meta.dirname,
  "../../crates/hl-web/src/ui/js/core/api.js",
);
const source = fs.readFileSync(sourcePath, "utf8");

function makeResponse({ status = 200, ok = true, body = "", headers = {} }) {
  return {
    type: "basic",
    status,
    ok,
    statusText: "",
    headers: {
      get(name) {
        return headers[name] || null;
      },
    },
    text: async () => body,
  };
}

function loadApi(fetchImpl) {
  const context = {
    window: {},
    document: {
      querySelectorAll() {
        return [];
      },
    },
    fetch: fetchImpl,
  };
  vm.runInNewContext(source, context, { filename: sourcePath });
  return context.window.hlCore;
}

test("buildInit keeps a caller-supplied Content-Type header regardless of case", async () => {
  for (const spelling of ["content-type", "Content-Type", "CONTENT-TYPE"]) {
    let capturedInit = null;
    const core = loadApi(async (path, init) => {
      capturedInit = init;
      return makeResponse({ body: "{}" });
    });
    await core.api("/api/test", {
      body: "{}",
      headers: { [spelling]: "application/json" },
    });
    // The caller's header survives untouched under its own spelling.
    assert.equal(capturedInit.headers[spelling], "application/json");
    // No default header was added under a different casing.
    const contentTypeKeys = Object.keys(capturedInit.headers).filter(
      (name) => name.toLowerCase() === "content-type",
    );
    assert.equal(contentTypeKeys.length, 1);
  }
});

test("buildInit adds the JSON Content-Type default when the caller supplies none", async () => {
  let capturedInit = null;
  const core = loadApi(async (path, init) => {
    capturedInit = init;
    return makeResponse({ body: "{}" });
  });
  await core.api("/api/test", { body: "{}" });
  assert.equal(capturedInit.headers["Content-Type"], "application/json");
});

test("buildInit sets the JSON Content-Type default when the caller value is empty or undefined", async () => {
  for (const headers of [
    { "content-type": "" },
    { "content-type": "   " },
    { "content-type": null },
    { "Content-Type": undefined },
  ]) {
    const snapshot = { ...headers };
    let capturedInit = null;
    const core = loadApi(async (path, init) => {
      capturedInit = init;
      return makeResponse({ body: "{}" });
    });
    await core.api("/api/test", { body: "{}", headers });
    // An empty, blank, null, or undefined value does not count as a
    // caller-supplied Content-Type, so the JSON default still lands
    // under the canonical spelling.
    assert.equal(capturedInit.headers["Content-Type"], "application/json");
    // Exactly one Content-Type key survives, no matter the caller casing.
    const contentTypeKeys = Object.keys(capturedInit.headers).filter(
      (name) => name.toLowerCase() === "content-type",
    );
    assert.equal(contentTypeKeys.length, 1);
    // The caller's headers object is not mutated.
    assert.deepEqual(headers, snapshot);
  }
});

test("invalid 2xx JSON surfaces as a structured failure instead of an empty object", async () => {
  const core = loadApi(async () => makeResponse({ body: "<html>oops" }));
  await assert.rejects(core.api("/api/test"), (error) => {
    assert.equal(error.code, "invalid_json_response");
    assert.equal(error.status, 200);
    assert.equal(error.title, "Invalid JSON response");
    assert.match(error.detail, /HTTP 200/);
    assert.ok(error.remediation);
    return true;
  });
});

test("valid 2xx JSON and empty bodies still parse as before", async () => {
  const core = loadApi(async () => makeResponse({ body: '{"ok":true}' }));
  const parsed = await core.api("/api/test");
  assert.equal(parsed.ok, true);

  const emptyCore = loadApi(async () => makeResponse({ body: "" }));
  const empty = await emptyCore.api("/api/test");
  assert.equal(Object.keys(empty).length, 0);
});

test("invalid JSON on a non-2xx response still uses the structured error mapping", async () => {
  const core = loadApi(async () =>
    makeResponse({ status: 500, ok: false, body: "boom" }),
  );
  const failure = await core.api("/api/test").then(null, (error) => error);
  assert.equal(failure.status, 500);
  assert.equal(failure.message, "boom");
});

test("passive requests send X-Homelab-Passive without leaking the option", async () => {
  let capturedInit = null;
  const core = loadApi(async (_path, init) => {
    capturedInit = init;
    return makeResponse({ body: "{}" });
  });
  await core.api("/api/logs", { passive: true });
  assert.equal(capturedInit.headers["X-Homelab-Passive"], "1");
  assert.equal("passive" in capturedInit, false);

  await core.api("/api/logs", { passive: false });
  assert.equal("X-Homelab-Passive" in capturedInit.headers, false);
});

test("slid session expiry header updates the session expiry hook", async () => {
  const seen = [];
  const core = loadApi(async () =>
    makeResponse({
      body: "{}",
      headers: { "x-homelab-session-expires": "1893456000" },
    }),
  );
  core.updateSessionExpiry = (value) => seen.push(value);
  await core.api("/api/status");
  assert.deepEqual(seen, [1893456000]);
});
