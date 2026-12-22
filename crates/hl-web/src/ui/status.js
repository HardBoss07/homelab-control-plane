// Status dashboard: maintenance and host OS summary cards with severity
// badges and readable timestamps, plus quick action buttons that run plan,
// apply, backup, and doctor and show human-readable summaries instead of
// raw JSON walls. Every string reaches the DOM through textContent.

(function () {
  const CARD_CLASSES = ["card", "status-card"];
  const NEVER_TEXT = "never";

  window.hlStatus = function (hl) {
    hl = hl || window.hlCore;
    const cardsBox = document.getElementById("status-cards");
    const output = document.getElementById("status-output");

    document
      .getElementById("load-status")
      .addEventListener("click", refreshStatus);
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
      try {
        const [maintenance, osUpdates] = await Promise.all([
          hl.api("/api/status"),
          hl.api("/api/os-updates"),
        ]);
        renderCards(cardsBox, maintenance, osUpdates, hl);
        hl.notify("Status refreshed.", true);
      } catch (error) {
        hl.notifyError(error);
      }
    }

    function renderCards(box, maintenance, osUpdates, hl) {
      box.replaceChildren();
      box.appendChild(maintenanceCard(maintenance, hl));
      box.appendChild(osUpdatesCard(osUpdates, hl));
    }

    function maintenanceCard(maintenance, hl) {
      const card = card(hl, "Maintenance");
      row(
        hl,
        card,
        "Last reconcile",
        timeText(hl, maintenance.last_reconcile),
        stateFor(maintenance.last_reconcile),
      );
      row(
        hl,
        card,
        "Last backup",
        timeText(hl, maintenance.last_backup),
        stateFor(maintenance.last_backup),
      );
      row(
        hl,
        card,
        "Last verify",
        timeText(hl, maintenance.last_verify),
        stateFor(maintenance.last_verify),
      );
      row(
        hl,
        card,
        "Verified snapshots",
        displayOr(maintenance.verified_snapshots, 0),
        "none",
      );
      row(
        hl,
        card,
        "Backup interval",
        intervalText(maintenance.backup_interval_secs),
        "none",
      );
      return card;
    }

    function osUpdatesCard(osUpdates, hl) {
      const card = card(hl, "Host OS updates");
      const reboot = osUpdates.reboot_required;
      row(
        hl,
        card,
        "Reboot required",
        reboot ? "yes" : "no",
        reboot ? "warn" : "ok",
      );
      row(
        hl,
        card,
        "Pending updates",
        displayOr(osUpdates.pending_updates, "unknown"),
        "none",
      );
      const security = osUpdates.security_updates;
      const hasSecurity = typeof security === "number" && security > 0;
      row(
        hl,
        card,
        "Security updates",
        displayOr(security, "unknown"),
        hasSecurity ? "warn" : "ok",
      );
      return card;
    }

    function card(hl, title) {
      const node = hl.el("div", CARD_CLASSES.join(" "));
      node.appendChild(hl.el("h4", "", title));
      return node;
    }

    function row(hl, card, label, value, state) {
      const line = hl.el("div", "card-row");
      line.appendChild(hl.el("span", "card-label", label));
      line.appendChild(hl.el("span", "card-value", String(value)));
      if (state !== "none") line.appendChild(badge(hl, state));
      card.appendChild(line);
    }

    function badge(hl, state) {
      const classes = {
        ok: "badge-ok",
        warn: "badge-warn",
        error: "badge-error",
      };
      const labels = { ok: "ok", warn: "attention", error: "problem" };
      return hl.el(
        "span",
        "badge " + (classes[state] || "badge-ok"),
        labels[state] || "ok",
      );
    }

    function timeText(hl, unix) {
      if (unix === null || unix === undefined) return NEVER_TEXT;
      const local = hl.formatTime(unix);
      const relative = hl.relativeTime(unix);
      return local + " (" + relative + ")";
    }

    function intervalText(secs) {
      if (typeof secs !== "number" || secs <= 0) return NEVER_TEXT;
      if (secs < 60) return secs + "s";
      const minutes = Math.round(secs / 60);
      if (minutes < 60) return minutes + "m";
      const hours = Math.round(minutes / 60);
      if (hours < 24) return hours + "h";
      return Math.round(hours / 24) + "d";
    }

    function stateFor(unix) {
      return unix === null || unix === undefined ? "warn" : "ok";
    }

    function displayOr(value, fallback) {
      return value === null || value === undefined ? fallback : String(value);
    }

    async function runQuick(buttonId, summaryFn) {
      const button = document.getElementById(buttonId);
      hl.setBusy(button, true);
      try {
        const summary = await summaryFn(hl);
        output.textContent = summary;
        hl.notify("Quick action finished. See the summary below.", true);
      } catch (error) {
        hl.notifyError(error);
      } finally {
        hl.setBusy(button, false);
      }
    }

    async function planSummary(hl) {
      const value = await hl.api("/api/plan");
      // The plan endpoint lists every stack, so keep only the ones with an
      // actual change before counting and naming them.
      const pending = (value.stacks || []).filter(
        (entry) =>
          entry.compose_changed ||
          entry.env_changed ||
          entry.recreate ||
          (entry.missing_bind_dirs || []).length > 0,
      );
      if (!value.changed) return "Plan: everything is up to date.";
      const names = pending.map((entry) => entry.stack);
      return (
        "Plan: " +
        names.length +
        " change(s) queued: " +
        names.join(", ") +
        "."
      );
    }

    async function applySummary(hl) {
      const value = await hl.api("/api/apply", {
        method: "POST",
        body: JSON.stringify({}),
      });
      const applied = (value.applied || []).length;
      const failed = value.failed || [];
      const base = "Apply: " + applied + " stack(s) applied.";
      if (!failed.length) return base + " No failures.";
      return (
        base + " Failed: " + failed.map((entry) => entry.stack).join(", ") + "."
      );
    }

    async function backupSummary(hl) {
      const value = await hl.api("/api/backup", { method: "POST" });
      return (
        "Backup: " +
        displayOr(value.stacks_hooked, 0) +
        " stack(s) hooked, " +
        displayOr(value.pruned, 0) +
        " pruned by " +
        displayOr(value.actor, "web") +
        "."
      );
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
