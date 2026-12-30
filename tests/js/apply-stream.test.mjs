// Offline unit tests for the web apply event-stream client.
import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import test from "node:test";
import vm from "node:vm";

const sourcePath = path.resolve(
  import.meta.dirname,
  "../../crates/hl-web/src/ui/js/features/apply-stream.js",
);
const source = fs.readFileSync(sourcePath, "utf8");

class MockEventSource {
  static CLOSED = 2;
  static instances = [];

  constructor(url) {
    this.url = url;
    this.readyState = 1;
    this.listeners = new Map();
    this.closed = false;
    MockEventSource.instances.push(this);
  }

  addEventListener(type, handler) {
    this.listeners.set(type, handler);
  }

  emit(type, data) {
    const handler = this.listeners.get(type);
    if (handler) handler({ type, data: JSON.stringify(data) });
  }

  close() {
    this.closed = true;
    this.readyState = MockEventSource.CLOSED;
  }
}

function loadClient() {
  MockEventSource.instances = [];
  const window = {
    addEventListener() {},
  };
  const context = {
    window,
    EventSource: MockEventSource,
    encodeURIComponent,
    JSON,
    Promise,
    Error,
  };
  vm.runInNewContext(source, context, { filename: sourcePath });
  return window.hlApplyStream;
}

test("rejects a response missing events_url", async () => {
  const client = loadClient();
  await assert.rejects(
    client.run(
      { api: async () => ({ job_id: "apply-1" }) },
      () => {},
      {},
    ),
    /missing events_url/,
  );
});

test("handles completed and failed terminal event types", async () => {
  for (const kind of ["completed", "failed"]) {
    const client = loadClient();
    const pending = client.run(
      { api: async () => ({ events_url: "/api/apply/jobs/job-1/events" }) },
      () => {},
      {},
    );
    await new Promise((resolve) => setTimeout(resolve, 0));
    const stream = MockEventSource.instances.at(-1);
    stream.emit(kind, kind === "completed"
      ? { result: { ok: true } }
      : { error: "boom" });
    const outcome = await pending;
    assert.equal(outcome.outcome, kind);
    if (kind === "completed") {
      assert.deepEqual(outcome.result, { ok: true });
    } else {
      assert.equal(outcome.error, "boom");
    }
    assert.equal(stream.closed, true);
  }
});

test("resets drop count after a valid message", async () => {
  const client = loadClient();
  const pending = client.run(
    { api: async () => ({ events_url: "/api/apply/jobs/job-2/events" }) },
    () => {},
    {},
  );
  await new Promise((resolve) => setTimeout(resolve, 0));
  const stream = MockEventSource.instances.at(-1);
  stream.readyState = 1;
  for (let index = 0; index < 4; index += 1) {
    stream.onerror();
  }
  stream.emit("running", { status: "running", detail: "mid" });
  for (let index = 0; index < 4; index += 1) {
    stream.onerror();
  }
  assert.equal(stream.closed, false, "drop counter must reset after a valid frame");
  stream.emit("completed", { result: {} });
  const outcome = await pending;
  assert.equal(outcome.outcome, "completed");
});
