// Remaining console panels: doctor, plan and apply, backup, routes, logs,
// rollback, restore, journal, and status. Every loader reports structured
// failures through the shared toast and status line.

(function () {
  const LOGS_INITIAL_TEXT = "No log lines loaded.";
  const LOGS_EMPTY_TEXT = "No matching log lines.";
  const JOURNAL_EMPTY_TEXT = "No matching journal events.";
  const SSE_DATA_PREFIX = "data:";
  const SSE_EVENT_SEPARATOR = "\n\n";
  const EMPTY_CELL = "-";

  window.hlPanels = function (hl) {
    hl = hl || window.hlCore;
    let streamController = null;

    wire("load-doctor", loadDoctor);
    wire("load-plan", loadPlan);
    wire("apply-plan", applyPlan);
    wire("run-backup", runBackup);
    wire("load-routes", loadRoutes);
    wire("load-logs", loadLogs);
    wire("stream-logs", streamLogs);
    wire("do-rollback", doRollback);
    wire("load-snapshots", loadSnapshots);
    wire("do-restore", doRestore);
    wire("load-journal", loadJournal);
    wire("load-status", refreshStatus);
    document.getElementById("stop-logs").addEventListener("click", () => {
      if (streamController) streamController.abort();
      streamController = null;
      hl.notify("Log stream stopped.", true);
    });
    hl.registerRefresher("doctor", loadDoctor);
    hl.registerRefresher("plan", loadPlan);
    hl.registerRefresher("routes", loadRoutes);
    hl.registerRefresher("status", refreshStatus);

    function wire(id, fn) {
      document.getElementById(id).addEventListener("click", async () => {
        try { await fn(); } catch (error) { if (error.name !== "AbortError") hl.notifyError(error); }
      });
    }

    async function loadDoctor() {
      const value = await hl.api("/api/doctor");
      const checks = (value.checks || []).map((check) => [check.name, check.status, check.detail]);
      document.getElementById("doctor-table").replaceChildren(hl.table(["check", "status", "detail"], checks));
      const health = document.getElementById("doctor-health");
      health.textContent = value.healthy ? "healthy" : "not healthy";
      health.className = value.healthy ? "ok" : "error";
    }

    async function loadPlan() {
      const value = await hl.api("/api/plan");
      const rows = (value.stacks || []).map((entry) => [entry.stack, entry.compose_changed, entry.env_changed,
        entry.recreate, (entry.missing_bind_dirs || []).join(", ")]);
      document.getElementById("plan-table").replaceChildren(hl.table(["stack", "compose", "env", "recreate", "missing dirs"], rows));
      const summary = document.getElementById("plan-summary");
      summary.textContent = value.changed ? "Planned changes are listed above." : "Everything is up to date.";
      summary.className = value.changed ? "warn" : "ok";
    }

    async function applyPlan() {
      const stack = document.getElementById("apply-stack").value.trim();
      const body = stack ? { stack: stack } : {};
      const value = await hl.api("/api/apply", { method: "POST", body: JSON.stringify(body) });
      hl.print("apply-output", value);
      const failed = (value.failed || []).length;
      hl.notify(failed ? failed + " stack(s) failed; see the report." : "Apply complete.", !failed);
    }

    async function runBackup() {
      const value = await hl.api("/api/backup", { method: "POST" });
      hl.print("backup-output", value);
      hl.notify("Backup finished.", true);
    }

    async function loadRoutes() {
      const value = await hl.api("/api/routes");
      hl.print("routes-output", value);
      hl.notify("Routes loaded.", true);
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
      for (const name of ["since", "until"]) {
        const value = document.getElementById("log-" + name).value.trim();
        if (value) params.set(name, value);
      }
      return params;
    }

    function formatLine(line) {
      return [line.timestamp || EMPTY_CELL, line.stack, line.severity, line.message].join(" ");
    }

    async function loadLogs() {
      const value = await hl.api("/api/logs?" + logQuery().toString());
      const lines = (value.lines || []).map(formatLine);
      document.getElementById("logs-output").textContent = lines.join("\n") || LOGS_EMPTY_TEXT;
      hl.notify("Log snapshot loaded.", true);
    }

    async function streamLogs() {
      if (streamController) streamController.abort();
      const controller = new AbortController();
      streamController = controller;
      try {
        const response = await fetch("/api/logs/stream?" + logQuery().toString(), {
          headers: { Authorization: "Bearer " + hl.token() },
          signal: controller.signal
        });
        if (!response.ok) throw new Error(response.status + " " + response.statusText);
        const output = document.getElementById("logs-output");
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
            const data = part.split("\n")
              .filter((line) => line.startsWith(SSE_DATA_PREFIX))
              .map((line) => line.slice(SSE_DATA_PREFIX.length).replace(/^ /, ""))
              .join("\n");
            if (!data) continue;
            if (output.textContent === LOGS_INITIAL_TEXT || output.textContent === LOGS_EMPTY_TEXT) output.textContent = data;
            else output.textContent += "\n" + data;
            output.scrollTop = output.scrollHeight;
          }
        }
        hl.notify("Log stream ended.", true);
      } finally {
        if (streamController === controller) streamController = null;
      }
    }

    async function doRollback() {
      const stack = document.getElementById("rollback-stack").value.trim();
      if (!stack) throw hl.validationError("stack", "stack is required");
      const actor = document.getElementById("rollback-actor").value.trim() || hl.DEFAULT_ACTOR;
      const code = hl.requireTotp(document.getElementById("rollback-code").value);
      const value = await hl.api("/api/rollback/" + encodeURIComponent(stack), {
        method: "POST", headers: { [hl.HEADER_ACTOR]: actor }, body: JSON.stringify({ code })
      });
      hl.print("rollback-output", value);
      hl.notify("Rollback applied.", true);
    }

    function populateSnapshots(snapshots) {
      const select = document.getElementById("restore-snapshot");
      select.replaceChildren();
      const latest = hl.el("option", "", "latest");
      latest.value = "";
      select.appendChild(latest);
      for (const snap of snapshots) {
        const id = snap.id || snap.short_id || "";
        const label = snap.short_id || snap.id || EMPTY_CELL;
        const option = hl.el("option", "", snap.time ? label + " (" + snap.time + ")" : label);
        option.value = id;
        select.appendChild(option);
      }
    }

    async function loadSnapshots() {
      const stack = document.getElementById("restore-stack").value.trim();
      if (!stack) throw hl.validationError("stack", "stack is required");
      const value = await hl.api("/api/snapshots/" + encodeURIComponent(stack));
      populateSnapshots(value.snapshots || []);
      hl.print("restore-output", value);
      hl.notify("Snapshots loaded.", true);
    }

    async function doRestore() {
      const stack = document.getElementById("restore-stack").value.trim();
      if (!stack) throw hl.validationError("stack", "stack is required");
      const actor = document.getElementById("restore-actor").value.trim() || hl.DEFAULT_ACTOR;
      const code = hl.requireTotp(document.getElementById("restore-code").value);
      const snapshot = document.getElementById("restore-snapshot").value.trim();
      const body = snapshot ? { code: code, snapshot: snapshot } : { code: code };
      const value = await hl.api("/api/restore/" + encodeURIComponent(stack), {
        method: "POST", headers: { [hl.HEADER_ACTOR]: actor }, body: JSON.stringify(body)
      });
      hl.print("restore-output", value);
      hl.notify("Restore applied.", true);
    }

    function journalQuery() {
      const params = new URLSearchParams();
      const stack = document.getElementById("journal-stack").value.trim();
      if (stack) params.set("stack", stack);
      const kind = document.getElementById("journal-kind").value.trim();
      if (kind) params.set("kind", kind);
      const pattern = document.getElementById("journal-pattern").value.trim();
      if (pattern) {
        params.set("pattern", pattern);
        params.set("mode", document.getElementById("journal-mode").value);
      }
      for (const name of ["since", "until"]) {
        const value = document.getElementById("journal-" + name).value.trim();
        if (value) params.set(name, value);
      }
      return params;
    }

    function formatEvent(event) {
      return [event.timestamp, event.kind, event.stack || EMPTY_CELL, event.actor || EMPTY_CELL, event.detail].join(" ");
    }

    async function loadJournal() {
      const value = await hl.api("/api/journal?" + journalQuery().toString());
      const events = value.events || [];
      document.getElementById("journal-output").textContent = events.map(formatEvent).join("\n") || JOURNAL_EMPTY_TEXT;
      hl.notify("Journal loaded.", true);
    }

    function formatStatus(maintenance, osUpdates) {
      return [
        "Maintenance",
        "  last_reconcile: " + displayOr(maintenance.last_reconcile, "never"),
        "  last_backup: " + displayOr(maintenance.last_backup, "never"),
        "  last_verify: " + displayOr(maintenance.last_verify, "never"),
        "  verified_snapshots: " + displayOr(maintenance.verified_snapshots, "0"),
        "",
        "Host OS updates",
        "  reboot_required: " + displayOr(osUpdates.reboot_required, "false"),
        "  pending_updates: " + displayOr(osUpdates.pending_updates, "unknown"),
        "  security_updates: " + displayOr(osUpdates.security_updates, "unknown")
      ].join("\n");
    }

    function displayOr(value, fallback) { return value == null ? fallback : String(value); }

    async function refreshStatus() {
      const [maintenance, osUpdates] = await Promise.all([hl.api("/api/status"), hl.api("/api/os-updates")]);
      document.getElementById("status-output").textContent = formatStatus(maintenance, osUpdates);
      hl.notify("Status loaded.", true);
    }
  };
})();
