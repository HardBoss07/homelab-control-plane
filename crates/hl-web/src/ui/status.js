// Status dashboard: maintenance and host OS summary cards with severity
// badges and readable timestamps, plus quick action buttons that run plan,
// apply, backup, and doctor and show human-readable summaries instead of
// raw JSON walls. Card rendering lives in status-cards.js. Every string
// reaches the DOM through textContent.

(function () {
  window.hlStatus = function (hl) {
    hl = hl || window.hlCore;
    const cardsBox = document.getElementById("status-cards");
    const output = document.getElementById("status-output");
    const cards = window.hlStatusCards();

    hl.wire("load-status", refreshStatus);
    document
      .getElementById("status-plan")
      .addEventListener("click", () => runQuick("status-plan", planSummary));
    document
      .getElementById("status-apply")
      .addEventListener("click", () => runQuick("status-apply", applySummary));
    document
      .getElementById("status-backup")
      .addEventListener("click", () =>
        runQuick("status-backup", backupSummary),
      );
    document
      .getElementById("status-doctor")
      .addEventListener("click", () =>
        runQuick("status-doctor", doctorSummary),
      );
    hl.registerRefresher("status", refreshStatus);

    async function refreshStatus() {
      if (!hl.isAuthenticated()) return;
      const seq = hl.beginRequest("status");
      try {
        const [maintenance, osUpdates] = await Promise.all([
          hl.api("/api/status"),
          hl.api("/api/os-updates"),
        ]);
        if (!hl.isCurrentRequest("status", seq)) return;
        cards.render(cardsBox, maintenance, osUpdates, hl);
        // Warnings render as cards; repeat the count in the toast so the
        // degraded state is noticed even before the cards are read.
        const warnings = maintenance.warnings || [];
        if (warnings.length) {
          hl.notify(
            "Status refreshed with " + warnings.length + " warning(s).",
            true,
          );
        } else {
          hl.notify("Status refreshed.", true);
        }
      } catch (error) {
        if (!hl.isCurrentRequest("status", seq)) return;
        hl.notifyError(error);
      }
    }

    function runQuick(buttonId, summaryFn) {
      const button = document.getElementById(buttonId);
      hl.withBusy(button, async () => {
        const summary = await summaryFn(hl);
        // A null summary means the apply stream was torn down by sign
        // out or page teardown, so nothing renders and no toast fires.
        if (summary === null) return;
        output.textContent = summary;
        hl.notify("Quick action finished. See the summary below.", true);
      });
    }

    async function planSummary(hl) {
      const value = await hl.api("/api/plan");
      // The changed verdict covers compose, env, ingress, and DNS drift only.
      // Missing bind source dirs never flip it because apply creates them, so
      // they are reported as a separate informational line, matching the
      // hl-cli plan output instead of hiding them behind the changed flag.
      const stacks = value.stacks || [];
      const pending = stacks.filter(
        (entry) => entry.compose_changed || entry.env_changed || entry.recreate,
      );
      const withDirs = stacks.filter(
        (entry) => (entry.missing_bind_dirs || []).length > 0,
      );
      const parts = [];
      if (!value.changed) {
        parts.push("Plan: no changes.");
      } else if (pending.length) {
        const names = pending.map((entry) => entry.stack);
        parts.push(
          "Plan: " +
            names.length +
            " change(s) queued: " +
            names.join(", ") +
            ".",
        );
      } else {
        parts.push("Plan: ingress or DNS changes pending.");
      }
      if (withDirs.length) {
        const names = withDirs.map((entry) => entry.stack);
        parts.push(
          "Missing bind source dirs on " +
            withDirs.length +
            " stack(s): " +
            names.join(", ") +
            ". Apply will create them.",
        );
      }
      parts.push(hl.ingressSummary(value.ingress));
      parts.push(hl.dnsSummary(value.dns));
      return parts.join(" ");
    }

    async function applySummary(hl) {
      // The apply runs as an async job: live status lines render into
      // the shared output while the EventSource follows the job, and
      // the returned summary lands once the job is terminal.
      const outcome = await window.hlApplyStream.run(
        hl,
        (text) => {
          output.textContent = text;
        },
        {},
      );
      if (outcome === null) return null;
      if (outcome.outcome === "dropped") return outcome.message;
      if (outcome.outcome === "failed") {
        const failed = (outcome.result && outcome.result.failed) || [];
        const parts = ["Apply failed: " + outcome.error + "."];
        if (failed.length)
          parts.push(
            "Failed: " + failed.map((entry) => entry.stack).join(", ") + ".",
          );
        return parts.join(" ");
      }
      const value = outcome.result;
      const applied = (value.applied || []).length;
      const failed = value.failed || [];
      const parts = ["Apply: " + applied + " stack(s) applied."];
      if (!failed.length) {
        parts.push("No failures.");
      } else {
        parts.push(
          "Failed: " + failed.map((entry) => entry.stack).join(", ") + ".",
        );
      }
      for (const warning of value.warnings || []) {
        parts.push("Warning: " + warning + ".");
      }
      parts.push(...hl.healthLines(value.health));
      return parts.join(" ");
    }

    async function backupSummary(hl) {
      // The backup endpoint is TOTP-gated like the hl-mcp trigger_backup
      // tool, so the quick action reads the code from its own input.
      const code = hl.requireTotp(document.getElementById("status-totp").value);
      const value = await hl.api("/api/backup", {
        method: "POST",
        body: JSON.stringify({ totp: code }),
      });
      document.getElementById("status-totp").value = "";
      return hl.formatBackupSummary(value);
    }

    async function doctorSummary(hl) {
      const value = await hl.api("/api/doctor");
      const checks = value.checks || [];
      const failed = checks
        .filter((check) => check.status !== "pass" && check.status !== "ok")
        .map((check) => check.name);
      const base = value.healthy ? "Doctor: healthy." : "Doctor: not healthy.";
      if (!failed.length) return base;
      return base + " Problem checks: " + failed.join(", ") + ".";
    }
  };
})();
