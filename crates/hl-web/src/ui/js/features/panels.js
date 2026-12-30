// Operational panels: doctor, plan and apply, and backup. Status, routes,
// logs, journal, restore, and rollback live in their own modules. Every
// loader reports structured failures through the shared toast system and
// apply/backup render readable summaries instead of raw JSON walls.

(function () {
  function applyLines(value) {
    const lines = [];
    for (const name of value.rendered || [])
      lines.push(name + " rendered (not started)");
    for (const entry of value.applied || [])
      lines.push(
        entry.stack + " -> " + entry.image + " (" + entry.digest + ")",
      );
    for (const entry of value.failed || [])
      lines.push(entry.stack + " FAILED: " + entry.error);
    for (const warning of value.warnings || [])
      lines.push("WARNING: " + warning);
    return lines;
  }

  function formatApply(hl, value) {
    const lines = applyLines(value);
    lines.push(...hl.healthLines(value.health));
    const header = value.no_start
      ? "Render complete; containers were not started."
      : value.complete
        ? "All stacks applied."
        : (value.failed || []).length + " stack(s) failed.";
    return header + (lines.length ? "\n" + lines.join("\n") : "");
  }

  function formatPlanSummary(hl, value) {
    const header = value.changed
      ? "Planned changes are pending."
      : "Everything is up to date.";
    return (
      header +
      " " +
      hl.ingressSummary(value.ingress) +
      " " +
      hl.dnsSummary(value.dns)
    );
  }

  window.hlPanels = function (hl) {
    hl = hl || window.hlCore;

    hl.wire("load-doctor", loadDoctor);
    hl.wire("load-plan", loadPlan);
    hl.wire("apply-plan", applyPlan);
    hl.wire("run-backup", runBackup);
    hl.registerRefresher("doctor", loadDoctor);
    hl.registerRefresher("plan", loadPlan);

    function renderDoctor(value) {
      const checks = (value.checks || []).map((check) => [
        check.name,
        check.status,
        check.detail,
      ]);
      document
        .getElementById("doctor-table")
        .replaceChildren(hl.table(["check", "status", "detail"], checks));
      const health = document.getElementById("doctor-health");
      health.replaceChildren(
        hl.statusDot(value.healthy ? "ok" : "error"),
        document.createTextNode(value.healthy ? "healthy" : "not healthy"),
      );
      health.className = value.healthy ? "ok" : "error";
    }

    async function loadDoctor() {
      if (!hl.isAuthenticated()) return;
      const seq = hl.beginRequest("doctor");
      try {
        const value = await hl.api("/api/doctor");
        if (!hl.isCurrentRequest("doctor", seq)) return;
        renderDoctor(value);
        hl.notify(
          value.healthy
            ? "Doctor: healthy."
            : "Doctor: not healthy. See the check table.",
          Boolean(value.healthy),
        );
      } catch (error) {
        if (!hl.isCurrentRequest("doctor", seq)) return;
        hl.notifyError(error);
      }
    }

    function renderPlan(value) {
      const rows = (value.stacks || []).map((entry) => [
        entry.stack,
        entry.compose_changed,
        entry.env_changed,
        entry.recreate,
        (entry.missing_bind_dirs || []).join(", "),
      ]);
      document
        .getElementById("plan-table")
        .replaceChildren(
          hl.table(
            ["stack", "compose", "env", "recreate", "missing dirs"],
            rows,
          ),
        );
      const summary = document.getElementById("plan-summary");
      summary.textContent = formatPlanSummary(hl, value);
      summary.className = value.changed ? "warn" : "ok";
    }

    async function loadPlan() {
      if (!hl.isAuthenticated()) return;
      const seq = hl.beginRequest("plan");
      try {
        await refreshStackDropdown();
        if (!hl.isCurrentRequest("plan", seq)) return;
        const value = await hl.api("/api/plan");
        if (!hl.isCurrentRequest("plan", seq)) return;
        renderPlan(value);
        hl.notify(
          value.changed
            ? "Plan built: changes pending."
            : "Plan built: everything is up to date.",
          true,
        );
      } catch (error) {
        if (!hl.isCurrentRequest("plan", seq)) return;
        hl.notifyError(error);
      }
    }

    // The apply form picks a stack from a dropdown, so the plan view
    // repopulates it from /api/stacks each time the view refreshes. The
    // dropdown carries its own token so a superseded plan refresh drops
    // both the select write and its error banner.
    function refreshStackDropdown() {
      const seq = hl.beginRequest("apply-stack");
      return hl.stackSelect("apply-stack", true, seq).catch((error) => {
        if (hl.isCurrentRequest("apply-stack", seq)) hl.notifyError(error);
      });
    }

    function renderApplyOutcome(outcome, output) {
      if (outcome === null) return;
      if (outcome.outcome === "failed") {
        const value = outcome.result;
        const report = value ? formatApply(hl, value) : null;
        output.textContent = report
          ? report + "\nError: " + outcome.error
          : "Apply failed: " + outcome.error;
        hl.notify("Apply failed: " + outcome.error + ".", false);
        return;
      }
      if (outcome.outcome === "dropped") {
        output.textContent = outcome.message;
        hl.notify(outcome.message, false);
        return;
      }
      const value = outcome.result;
      output.textContent = formatApply(hl, value);
      const failed = (value.failed || []).length;
      hl.notify(
        failed
          ? failed + " stack(s) failed; see the report."
          : value.no_start
            ? "Render complete; containers were not started."
            : "Apply complete.",
        !failed,
      );
    }

    async function applyPlan() {
      const stack = document.getElementById("apply-stack").value.trim();
      const body = stack ? { stack: stack } : {};
      const noStart = document.getElementById("apply-no-start");
      if (noStart && noStart.checked) body.no_start = true;
      const output = document.getElementById("apply-output");
      // The apply runs as an async job: live queued and running lines
      // render while the EventSource follows the job, and the summary
      // lands once the job reaches a terminal event. A null outcome
      // means sign out or page teardown tore the stream down.
      const outcome = await window.hlApplyStream.run(
        hl,
        (text) => {
          output.textContent = text;
        },
        body,
      );
      renderApplyOutcome(outcome, output);
    }

    async function runBackup() {
      // The server gate matches hl-mcp trigger_backup: a current 6-digit
      // TOTP code is required, so read it before the request goes out.
      const code = hl.requireTotp(document.getElementById("backup-totp").value);
      const value = await hl.api("/api/backup", {
        method: "POST",
        body: JSON.stringify({ totp: code }),
      });
      document.getElementById("backup-output").textContent =
        hl.formatBackupSummary(value);
      document.getElementById("backup-totp").value = "";
      hl.notify("Backup finished.", true);
    }
  };
})();
