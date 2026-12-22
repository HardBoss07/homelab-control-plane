// Logs panel: redacted log snapshots and SSE streaming with datetime-local
// time windows, quick-range buttons, a stack dropdown, and a Stop button that
// stays disabled until a stream is actually running. Connection state is
// announced through toasts and the Stop button lifecycle.

(function () {
  const LOGS_INITIAL_TEXT = "No log lines loaded.";
  const LOGS_EMPTY_TEXT = "No matching log lines.";
  const SSE_DATA_PREFIX = "data:";
  const SSE_EVENT_SEPARATOR = "\n\n";
  const EMPTY_CELL = "-";

  window.hlLogs = function (hl) {
    hl = hl || window.hlCore;
    let streamController = null;
    const output = document.getElementById("logs-output");
    const snapshotButton = document.getElementById("load-logs");
    const streamButton = document.getElementById("stream-logs");
    const stopButton = document.getElementById("stop-logs");
    const stateLine = document.getElementById("stream-state");

    stopButton.disabled = true;
    document.getElementById("load-logs").addEventListener("click", loadLogs);
    document
      .getElementById("stream-logs")
      .addEventListener("click", streamLogs);
    document.getElementById("stop-logs").addEventListener("click", stopStream);
    hl.wireQuickRanges("log-quick", "log-since", "log-until");
    hl.registerRefresher("logs", refreshStackDropdown);

    function refreshStackDropdown() {
      hl.stackSelect("log-stack", true).catch((error) => hl.notifyError(error));
    }

    function logQuery() {
      const params = new URLSearchParams();
      const stack = document.getElementById("log-stack").value.trim();
      if (stack) params.set("stack", stack);
      const container = document.getElementById("log-container").value.trim();
      if (container) params.set("container", container);
      params.set("level", document.getElementById("log-level").value);
      const pattern = document.getElementById("log-pattern").value.trim();
      if (pattern) {
        params.set("pattern", pattern);
        params.set("mode", document.getElementById("log-mode").value);
      }
      const since = hl.datetimeLocalToIso(
        document.getElementById("log-since").value,
      );
      if (since) params.set("since", since);
      const until = hl.datetimeLocalToIso(
        document.getElementById("log-until").value,
      );
      if (until) params.set("until", until);
      return params;
    }

    function formatLine(line) {
      return [
        line.timestamp || EMPTY_CELL,
        line.stack,
        line.severity,
        line.message,
      ].join(" ");
    }

    async function loadLogs() {
      hl.setBusy(snapshotButton, true);
      try {
        const value = await hl.api("/api/logs?" + logQuery().toString());
        const lines = (value.lines || []).map(formatLine);
        output.textContent = lines.join("\n") || LOGS_EMPTY_TEXT;
        hl.notify("Log snapshot loaded.", true);
      } catch (error) {
        hl.notifyError(error);
      } finally {
        hl.setBusy(snapshotButton, false);
      }
    }

    async function streamLogs() {
      if (streamController) streamController.abort();
      const controller = new AbortController();
      streamController = controller;
      hl.setBusy(streamButton, true);
      stopButton.disabled = false;
      stateLine.textContent = "Streaming from the daemon...";
      stateLine.className = "warn";
      try {
        const response = await fetch(
          "/api/logs/stream?" + logQuery().toString(),
          {
            headers: { Authorization: "Bearer " + hl.token() },
            signal: controller.signal,
          },
        );
        if (!response.ok)
          throw new Error(response.status + " " + response.statusText);
        const reader = response.body.getReader();
        const decoder = new TextDecoder();
        let buffer = "";
        while (true) {
          const chunk = await reader.read();
          if (chunk.done) break;
          buffer += decoder.decode(chunk.value, { stream: true });
          const events = buffer.split(SSE_EVENT_SEPARATOR);
          buffer = events.pop() || "";
          for (const part of events) {
            const data = part
              .split("\n")
              .filter((line) => line.startsWith(SSE_DATA_PREFIX))
              .map((line) =>
                line.slice(SSE_DATA_PREFIX.length).replace(/^ /, ""),
              )
              .join("\n");
            if (!data) continue;
            if (
              output.textContent === LOGS_INITIAL_TEXT ||
              output.textContent === LOGS_EMPTY_TEXT
            )
              output.textContent = data;
            else output.textContent += "\n" + data;
            output.scrollTop = output.scrollHeight;
          }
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
          stateLine.textContent = "Stream idle.";
          stateLine.className = "muted";
        }
        if (streamController === controller) streamController = null;
      }
    }

    function stopStream() {
      if (streamController) streamController.abort();
      hl.notify("Log stream stopped.", true);
    }
  };
})();
