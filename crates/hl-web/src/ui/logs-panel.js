// Log explorer controls: snapshot fetch, presets, copy, and auto refresh.

(function () {
  const LOGS_INITIAL_TEXT = "No log lines loaded.";
  const LOGS_EMPTY_TEXT = "No matching log lines.";
  const ALL_SERVICES_LABEL = "All services";
  const SERVICE_UNAVAILABLE_TEXT = "Service list unavailable.";
  const EMPTY_CELL = "-";

  window.hlLogsPanel = {
    // Init replaces both hooks with live handlers; auth.js calls them on sign-out.
    stopAuto: function () {},
    stopStream: function () {},
    // Wires every non-stream control and returns handles logs.js needs.
    init: function (hl, isStreaming) {
      hl = hl || window.hlCore;
      const output = document.getElementById("logs-output");
      const snapshotButton = document.getElementById("load-logs");
      const copyButton = document.getElementById("log-copy");
      const resultLine = document.getElementById("log-result");
      const serviceSelect = document.getElementById("log-stack");
      const containerInput = document.getElementById("log-container");
      const levelSelect = document.getElementById("log-level");
      const linesSelect = document.getElementById("log-lines");
      const patternInput = document.getElementById("log-pattern");
      const patternHint = document.getElementById("log-pattern-hint");
      const modeSelect = document.getElementById("log-mode");
      const presetBox = document.getElementById("log-presets");
      const autoCheckbox = document.getElementById("log-auto");
      const intervalSelect = document.getElementById("log-interval");
      let snapshotSeq = 0;
      let retryButton = null;

      // The controller owns the poll timer and invalidates stale snapshots.
      const auto = window.hlLogsPanelAuto(
        isStreaming,
        autoCheckbox,
        intervalSelect,
        () => loadSnapshot(true),
        () => snapshotSeq++,
      );
      window.hlLogsPanel.stopAuto = auto.stop;

      snapshotButton.addEventListener("click", () => loadSnapshot(false));
      copyButton.addEventListener("click", () => copyOutput(output));
      hl.wireQuickRanges("log-quick", "log-since", "log-until");
      patternInput.addEventListener("input", clearPatternError);
      hl.registerRefresher("logs", () => {
        if (
          autoCheckbox.checked &&
          window.hlCore.isAuthenticated() &&
          !isStreaming()
        )
          auto.start();
        // Opening the tab loads one bounded snapshot (the line limit select
        // defaults to the daemon default of 200 lines). The same response
        // fills the service dropdown, so no separate lines=0 probe runs.
        return loadSnapshot(true);
      });
      wirePresetChips();
      wireRetryButton();

      function fillServices(names, keep) {
        serviceSelect.replaceChildren();
        const all = document.createElement("option");
        all.value = "";
        all.textContent = ALL_SERVICES_LABEL;
        serviceSelect.appendChild(all);
        for (const name of names) {
          const option = document.createElement("option");
          option.value = name;
          option.textContent = name;
          serviceSelect.appendChild(option);
        }
        if (keep && names.includes(keep)) serviceSelect.value = keep;
      }

      // Distinct failure state: the snapshot response also fills the service
      // dropdown, so any API failure replaces the placeholder text with an
      // unavailable notice, a one-line error summary from the parsed failure,
      // and a retry button. Hidden by default, shown only on failure.
      function wireRetryButton() {
        retryButton = document.createElement("button");
        retryButton.type = "button";
        retryButton.className = "secondary hidden";
        retryButton.textContent = "Retry";
        retryButton.setAttribute("aria-label", "Retry log snapshot");
        resultLine.insertAdjacentElement("afterend", retryButton);
        retryButton.addEventListener("click", () => {
          retryButton.classList.add("hidden");
          loadSnapshot(false);
        });
      }
      function showServiceUnavailable(error) {
        const summary = error.title || error.message || "Request failed.";
        output.textContent = SERVICE_UNAVAILABLE_TEXT;
        resultLine.textContent = SERVICE_UNAVAILABLE_TEXT + " " + summary;
        retryButton.classList.remove("hidden");
      }

      function logQuery() {
        const params = new URLSearchParams();
        const stack = serviceSelect.value.trim();
        if (stack) params.set("stack", stack);
        const container = containerInput.value.trim();
        if (container) params.set("container", container);
        params.set("level", levelSelect.value);
        const pattern = patternInput.value.trim();
        if (pattern) {
          params.set("pattern", pattern);
          // The daemon defaults to regex mode, so plain-text search sends
          // its mode explicitly.
          params.set("mode", modeSelect.value);
        }
        params.set("lines", linesSelect.value);
        const since = hl.datetimeLocalToIso(
          document.getElementById("log-since").value,
        );
        if (since) params.set("since", since);
        const until = hl.datetimeLocalToIso(
          document.getElementById("log-until").value,
        );
        if (until) params.set("until", until);
        return params.toString();
      }
      function formatLine(line) {
        return [
          line.timestamp || EMPTY_CELL,
          line.stack,
          line.severity,
          line.message,
        ].join(" ");
      }
      function showPatternError(message) {
        patternHint.textContent = message;
        patternHint.classList.remove("hidden");
        patternInput.classList.add("field-error");
      }
      function clearPatternError() {
        patternHint.classList.add("hidden");
        patternInput.classList.remove("field-error");
      }

      // Fetches one snapshot, renders it, and refreshes the service dropdown.
      function loadSnapshot(quiet) {
        if (!window.hlCore.isAuthenticated()) return;
        const seq = ++snapshotSeq;
        const pattern = patternInput.value.trim();
        if (pattern && modeSelect.value === "regex") {
          try {
            new RegExp(pattern);
          } catch {
            showPatternError(
              "This regular expression does not compile. Fix it or switch to substring mode.",
            );
            return;
          }
        }
        hl.withBusy(snapshotButton, async () => {
          let value;
          try {
            value = await hl.api("/api/logs?" + logQuery(), {
              passive: quiet,
            });
          } catch (error) {
            if (seq !== snapshotSeq || !window.hlCore.isAuthenticated()) return;
            // The daemon reports bad patterns with the invalid_regex code
            // and the pattern field, so the hint mirrors the banner inline.
            if (error.code === "invalid_regex") {
              showPatternError(
                error.detail || error.title || "Invalid pattern.",
              );
              return;
            }
            // hl.api already routed the response body through the shared
            // parseErrorBody parser, so the failure carries the safe title
            // and summary here instead of raw HTML or proxy output.
            showServiceUnavailable(error);
            throw error;
          }
          if (seq !== snapshotSeq || !window.hlCore.isAuthenticated()) return;
          const lines = (value.lines || []).map(formatLine);
          output.textContent = lines.join("\n") || LOGS_EMPTY_TEXT;
          resultLine.textContent = lines.length
            ? lines.length +
              " line(s) loaded." +
              (value.truncated ? " Result truncated at the line limit." : "")
            : LOGS_EMPTY_TEXT;
          retryButton.classList.add("hidden");
          fillServices(value.stacks || [], serviceSelect.value);
          if (!quiet) hl.notify("Log snapshot loaded.", true);
        });
      }

      // Preset chips fill the pattern field and snapshot when idle.
      function wirePresetChips() {
        for (const button of presetBox.querySelectorAll("[data-pattern]")) {
          button.addEventListener("click", () => {
            patternInput.value = button.dataset.pattern;
            clearPatternError();
            if (!isStreaming()) loadSnapshot(false);
          });
        }
      }

      // Copies rendered output, with a legacy textarea fallback for HTTP.
      function copyOutput(target) {
        const text = target.textContent;
        if (
          !text ||
          text === LOGS_INITIAL_TEXT ||
          text === LOGS_EMPTY_TEXT ||
          text === SERVICE_UNAVAILABLE_TEXT
        ) {
          hl.notify("Nothing to copy yet.", false);
          return;
        }
        if (navigator.clipboard && navigator.clipboard.writeText) {
          navigator.clipboard
            .writeText(text)
            .then(() => hl.notify("Output copied.", true))
            .catch(() => legacyCopy(text));
          return;
        }
        legacyCopy(text);
      }

      function legacyCopy(text) {
        const scratch = document.createElement("textarea");
        scratch.value = text;
        document.body.appendChild(scratch);
        scratch.select();
        const ok = document.execCommand("copy");
        scratch.remove();
        hl.notify(ok ? "Output copied." : "Copy failed.", ok);
      }

      return {
        output: output,
        serviceSelect: serviceSelect,
        query: logQuery,
        pauseAuto: auto.pause,
        resumeAuto: auto.resume,
      };
    },
  };
})();
