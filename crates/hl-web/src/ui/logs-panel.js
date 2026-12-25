// Log explorer controls: snapshot fetch, presets, auto refresh, and copy.

(function () {
  const LOGS_INITIAL_TEXT = "No log lines loaded.";
  const LOGS_EMPTY_TEXT = "No matching log lines.";
  const ALL_SERVICES_LABEL = "All services";
  const SERVICE_REFRESH_QUERY = "/api/logs?lines=0";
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
      let autoTimer = null;
      let snapshotSeq = 0;

      snapshotButton.addEventListener("click", () => loadSnapshot(false));
      copyButton.addEventListener("click", () => copyOutput(output));
      hl.wireQuickRanges("log-quick", "log-since", "log-until");
      patternInput.addEventListener("input", clearPatternError);
      hl.registerRefresher("logs", () => {
        if (autoCheckbox.checked && window.hlCore.isAuthenticated() && !isStreaming())
          startAutoRefresh();
        return refreshServices();
      });
      wirePresetChips();
      wireAutoRefresh();

      // Repopulates the service dropdown from snapshot runtime names.
      async function refreshServices() {
        if (!window.hlCore.isAuthenticated()) return;
        const seq = snapshotSeq, keep = serviceSelect.value;
        try {
          const value = await hl.api(SERVICE_REFRESH_QUERY);
          if (seq === snapshotSeq && window.hlCore.isAuthenticated()) fillServices(value.stacks || [], keep);
        } catch (error) {
          if (seq === snapshotSeq && window.hlCore.isAuthenticated()) hl.notifyError(error);
        }
      }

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
            value = await hl.api("/api/logs?" + logQuery());
          } catch (error) {
            if (seq !== snapshotSeq || !window.hlCore.isAuthenticated()) return;
            // The daemon reports bad patterns with the invalid_regex code
            // and the pattern field, so the hint mirrors the banner inline.
            if (error.code === "invalid_regex")
              showPatternError(
                error.detail || error.title || "Invalid pattern.",
              );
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

      // Auto refresh re-runs the quiet snapshot poll while idle.
      function wireAutoRefresh() {
        autoCheckbox.addEventListener("change", () => {
          if (autoCheckbox.checked) startAutoRefresh();
          else stopAutoRefresh();
        });
        intervalSelect.addEventListener("change", () => {
          if (autoCheckbox.checked) startAutoRefresh();
        });
      }

      function startAutoRefresh() {
        stopAutoRefresh();
        const seconds = Number(intervalSelect.value) || 15;
        autoTimer = window.setInterval(() => {
          if (isStreaming()) return;
          if (!window.hlCore.isAuthenticated()) {
            stopAuto();
            return;
          }
          const view = document.getElementById("view-logs");
          if (!view || view.classList.contains("hidden"))
            return stopAutoRefresh();
          loadSnapshot(true);
        }, seconds * 1000);
      }

      function stopAutoRefresh() {
        snapshotSeq++;
        if (autoTimer === null) return;
        window.clearInterval(autoTimer);
        autoTimer = null;
      }

      function stopAuto() {
        stopAutoRefresh();
        autoCheckbox.checked = false;
      }

      window.hlLogsPanel.stopAuto = stopAuto;

      // Copies rendered output, with a legacy textarea fallback for HTTP.
      function copyOutput(target) {
        const text = target.textContent;
        if (!text || text === LOGS_INITIAL_TEXT || text === LOGS_EMPTY_TEXT) {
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
        pauseAuto: stopAutoRefresh,
        resumeAuto: () => {
          const view = document.getElementById("view-logs");
          if (autoCheckbox.checked && !isStreaming() && window.hlCore.isAuthenticated() && view && !view.classList.contains("hidden"))
            startAutoRefresh();
        },
      };
    },
  };
})();
