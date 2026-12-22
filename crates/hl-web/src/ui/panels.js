// Operational panels: doctor, plan and apply, and backup. Status, routes,
// logs, journal, restore, and rollback live in their own modules. Every
// loader reports structured failures through the shared toast system and
// apply/backup render readable summaries instead of raw JSON walls.

(function () {
  window.hlPanels = function (hl) {
    hl = hl || window.hlCore;

    wire("load-doctor", loadDoctor);
    wire("load-plan", loadPlan);
    wire("apply-plan", applyPlan);
    wire("run-backup", runBackup);
    hl.registerRefresher("doctor", loadDoctor);
    hl.registerRefresher("plan", loadPlan);

    function wire(id, fn) {
      document.getElementById(id).addEventListener("click", async () => {
        try {
          await fn();
        } catch (error) {
          hl.notifyError(error);
        }
      });
    }

    async function loadDoctor() {
      const button = document.getElementById("load-doctor");
      hl.setBusy(button, true);
      try {
        const value = await hl.api("/api/doctor");
        const checks = (value.checks || []).map((check) => [
          check.name,
          check.status,
          check.detail,
        ]);
        document
          .getElementById("doctor-table")
          .replaceChildren(hl.table(["check", "status", "detail"], checks));
        const health = document.getElementById("doctor-health");
        health.textContent = value.healthy ? "healthy" : "not healthy";
        health.className = value.healthy ? "ok" : "error";
        hl.notify(
          value.healthy
            ? "Doctor: healthy."
            : "Doctor: not healthy. See the check table.",
          Boolean(value.healthy),
        );
      } finally {
        hl.setBusy(button, false);
      }
    }

    async function loadPlan() {
      const button = document.getElementById("load-plan");
      hl.setBusy(button, true);
      try {
        const value = await hl.api("/api/plan");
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
        summary.textContent = value.changed
          ? "Planned changes are listed above."
          : "Everything is up to date.";
        summary.className = value.changed ? "warn" : "ok";
        hl.notify(
          value.changed
            ? "Plan built: changes pending."
            : "Plan built: everything is up to date.",
          true,
        );
      } finally {
        hl.setBusy(button, false);
      }
    }

    async function applyPlan() {
      const button = document.getElementById("apply-plan");
      hl.setBusy(button, true);
      try {
        const stack = document.getElementById("apply-stack").value.trim();
        const body = stack ? { stack: stack } : {};
        const value = await hl.api("/api/apply", {
          method: "POST",
          body: JSON.stringify(body),
        });
        document.getElementById("apply-output").textContent =
          formatApply(value);
        const failed = (value.failed || []).length;
        hl.notify(
          failed
            ? failed + " stack(s) failed; see the report."
            : "Apply complete.",
          !failed,
        );
      } finally {
        hl.setBusy(button, false);
      }
    }

    function formatApply(value) {
      const lines = [];
      for (const entry of value.applied || [])
        lines.push(
          entry.stack + " -> " + entry.image + " (" + entry.digest + ")",
        );
      for (const entry of value.failed || [])
        lines.push(entry.stack + " FAILED: " + entry.error);
      const header = value.complete
        ? "All stacks applied."
        : (value.failed || []).length + " stack(s) failed.";
      return header + (lines.length ? "\n" + lines.join("\n") : "");
    }

    async function runBackup() {
      const button = document.getElementById("run-backup");
      hl.setBusy(button, true);
      try {
        const value = await hl.api("/api/backup", { method: "POST" });
        document.getElementById("backup-output").textContent =
          formatBackup(value);
        hl.notify("Backup finished.", true);
      } finally {
        hl.setBusy(button, false);
      }
    }

    function formatBackup(value) {
      return (
        "Backup complete: " +
        displayOr(value.stacks_hooked, 0) +
        " stack(s) hooked, " +
        displayOr(value.pruned, 0) +
        " pruned by " +
        displayOr(value.actor, "web") +
        "."
      );
    }

    function displayOr(value, fallback) {
      return value == null ? fallback : String(value);
    }
  };
})();
