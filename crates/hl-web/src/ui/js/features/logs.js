// Logs panel entry: wires the stream and stop buttons around the SSE reader
// and hands snapshot rendering, the service dropdown, preset chips, auto
// refresh, and clipboard copy to features/logs-panel.js. The stream cleanup
// guard keeps an earlier stream from clobbering a newer one's state.

(function () {
  const LOGS_INITIAL_TEXT = "No log lines loaded.";
  const LOGS_EMPTY_TEXT = "No matching log lines.";
  const SERVICE_UNAVAILABLE_TEXT = "Service list unavailable.";
  const SSE_DATA_PREFIX = "data:";
  const SSE_EVENT_SEPARATOR = "\n\n";

  function sseEventData(part) {
    return part
      .split("\n")
      .filter((line) => line.startsWith(SSE_DATA_PREFIX))
      .map((line) => line.slice(SSE_DATA_PREFIX.length).replace(/^ /, ""))
      .join("\n");
  }

  function appendOutput(output, text) {
    if (
      output.textContent === LOGS_INITIAL_TEXT ||
      output.textContent === LOGS_EMPTY_TEXT ||
      output.textContent === SERVICE_UNAVAILABLE_TEXT
    ) {
      output.textContent = text;
    } else {
      output.textContent += "\n" + text;
    }
    output.scrollTop = output.scrollHeight;
  }

  function streamFailure() {
    const failure = new Error("Cloudflare Access session expired.");
    failure.code = "cloudflare_access_required";
    failure.title = "Cloudflare Access session expired";
    failure.remediation =
      "Reload the page to re-authenticate through Cloudflare Access.";
    return failure;
  }

  async function streamResponseFailure(hl, response) {
    const text = await response.text();
    let data = {};
    try {
      data = text ? JSON.parse(text) : {};
    } catch {
      data = {};
    }
    const message =
      data.error ||
      hl.parseErrorBody(response, text, response.status) ||
      response.status + " " + response.statusText;
    const failure = new Error(message);
    failure.code = data.code || null;
    failure.field = data.field || null;
    failure.title = data.title || null;
    failure.detail = data.detail || null;
    failure.remediation = data.remediation || null;
    failure.status = response.status;
    return failure;
  }

  async function consumeStream(response, output, controller) {
    const reader = response.body.getReader();
    const decoder = new TextDecoder();
    const cancelReader = () => {
      reader.cancel().catch(() => {});
    };
    controller.signal.addEventListener("abort", cancelReader, { once: true });
    let buffer = "";
    try {
      while (true) {
        const chunk = await reader.read();
        if (chunk.done) break;
        buffer += decoder.decode(chunk.value, { stream: true });
        const events = buffer.split(SSE_EVENT_SEPARATOR);
        buffer = events.pop() || "";
        for (const part of events) {
          const data = sseEventData(part);
          if (data) appendOutput(output, data);
        }
      }
    } finally {
      controller.signal.removeEventListener("abort", cancelReader);
    }
    return controller;
  }

  function setStreamState(stateLine, hl, state, text) {
    stateLine.replaceChildren(
      hl.statusDot(state),
      document.createTextNode(text),
    );
    stateLine.className = state === "warn" ? "warn" : "muted";
  }

  window.hlLogs = function (hl) {
    hl = hl || window.hlCore;
    let streamController = null;

    const panel = window.hlLogsPanel.init(hl, () => streamController !== null);
    const output = panel.output;
    const serviceSelect = panel.serviceSelect;
    serviceSelect.addEventListener("change", () => {
      if (serviceSelect.value.trim())
        serviceSelect.classList.remove("field-error");
    });
    const streamButton = document.getElementById("stream-logs");
    const stopButton = document.getElementById("stop-logs");
    const stateLine = document.getElementById("stream-state");

    stopButton.disabled = true;
    streamButton.addEventListener("click", streamLogs);
    stopButton.addEventListener("click", stopStream);
    // Sign-out aborts the live stream and detaches it first so the unwind
    // cannot write stale lines into the cleared console.
    window.hlLogsPanel.stopStream = function () {
      const active = streamController;
      streamController = null;
      if (!active) return;
      active.abort();
      hl.setBusy(streamButton, false);
      stopButton.disabled = true;
    };

    // Streams appended lines over SSE. Streaming requires one service, so
    // the guard mirrors the daemon stack requirement before the request.
    async function streamLogs() {
      if (!serviceSelect.value.trim()) {
        hl.notify(
          "Streaming requires a service. Pick one in the dropdown.",
          false,
        );
        serviceSelect.classList.add("field-error");
        return;
      }
      if (streamController) streamController.abort();
      let controller = new AbortController();
      streamController = controller;
      panel.pauseAuto();
      hl.setBusy(streamButton, true);
      stopButton.disabled = false;
      setStreamState(stateLine, hl, "warn", "Streaming from the daemon...");
      try {
        const response = await fetch("/api/logs/stream?" + panel.query(), {
          // The hardened session cookie authenticates the stream, so the
          // raw API token never appears in a request header here.
          credentials: "same-origin",
          redirect: "manual",
          signal: controller.signal,
        });
        if (response.type === "opaqueredirect") throw streamFailure();
        if (!response.ok) throw await streamResponseFailure(hl, response);
        const activeController = await consumeStream(
          response,
          output,
          controller,
        );
        if (streamController === controller) {
          controller = activeController;
          streamController = activeController;
        }
        hl.notify("Log stream ended.", true);
      } catch (error) {
        if (error.name !== "AbortError") hl.notifyError(error);
      } finally {
        // An earlier stream can unwind after a newer one starts, so every
        // cleanup step checks that this controller is still the current one.
        if (streamController === controller) {
          hl.setBusy(streamButton, false);
          stopButton.disabled = true;
          setStreamState(stateLine, hl, "idle", "Stream idle.");
        }
        if (streamController === controller) streamController = null;
        // Auto refresh resumes only when no newer stream holds the slot.
        panel.resumeAuto();
      }
    }

    function stopStream() {
      if (streamController) streamController.abort();
      hl.notify("Log stream stopped.", true);
    }
  };
})();
