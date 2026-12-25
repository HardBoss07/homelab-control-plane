// Status card rendering: maintenance, runtime, and host OS update cards with
// severity badges and readable timestamps. Loaded before status.js, whose
// module calls render() with the two API payloads.

(function () {
  const CARD_CLASSES = ["status-card"];
  const NEVER_TEXT = "never";

  window.hlStatusCards = function () {
    function renderCards(box, maintenance, osUpdates, hl) {
      box.replaceChildren();
      box.appendChild(maintenanceCard(maintenance, hl));
      box.appendChild(runtimeCard(maintenance, hl));
      box.appendChild(osUpdatesCard(osUpdates, hl));
      // The status endpoint reports degraded host lookups, such as a missing
      // service account, through a warnings array. Render them as a visible
      // card instead of dropping them inside the payload.
      const warnings = maintenance.warnings || [];
      if (warnings.length) {
        box.appendChild(warningsCard(warnings, hl));
      }
    }

    function maintenanceCard(maintenance, hl) {
      const card = createCard(hl, "Maintenance");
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

    function runtimeCard(status, hl) {
      const card = createCard(hl, "Runtime");
      const drift = status.drift;
      row(
        hl,
        card,
        "Traefik dynamic.yml",
        hl.driftLabel(drift),
        hl.driftState(drift),
      );
      const rollback = status.rollback || {};
      const stacks = Object.keys(rollback);
      if (!stacks.length) {
        row(hl, card, "Rollback snapshots", "no stacks configured", "none");
      }
      for (const stack of stacks) {
        const available = hl.rollbackAvailable(rollback[stack]);
        row(
          hl,
          card,
          stack + " rollback snapshot",
          available ? "available" : "none",
          available ? "ok" : "none",
        );
      }
      const health = status.health;
      if (!health) {
        row(hl, card, "Docker health", "unavailable", "warn");
      } else if (health.skipped) {
        row(hl, card, "Docker health", "skipped", "none");
      } else if (!health.available) {
        row(hl, card, "Docker health", health.error || "unavailable", "warn");
      } else {
        const healthStacks = health.stacks || [];
        if (!healthStacks.length) {
          row(hl, card, "Docker health", "no stacks reported", "none");
        }
        for (const stack of healthStacks) {
          row(
            hl,
            card,
            stack.stack,
            hl.healthStackText(stack),
            hl.healthStackState(stack),
          );
        }
      }
      return card;
    }

    function warningsCard(warnings, hl) {
      const card = createCard(hl, "Warnings");
      for (const warning of warnings) {
        row(hl, card, "Warning", warning, "warn");
      }
      return card;
    }

    function osUpdatesCard(osUpdates, hl) {
      const card = createCard(hl, "Host OS updates");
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

    function createCard(hl, title) {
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
      const node = hl.el("span", "badge " + (classes[state] || "badge-ok"));
      node.appendChild(hl.statusDot(state));
      node.appendChild(document.createTextNode(labels[state] || "ok"));
      return node;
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

    return { render: renderCards };
  };
})();
