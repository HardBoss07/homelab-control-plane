// Shared console helpers attached to hlCore before the panel modules run:
// readable timestamps, stack dropdown population, datetime-local conversion
// to the backend wire formats, quick-range wiring, and button busy states.
// Panels build the DOM with textContent only and never inject raw HTML.
(function () {
  const STACKS_PATH = "/api/stacks";
  const ALL_STACKS_LABEL = "All stacks";
  const PLACEHOLDER_LABEL = "choose a stack";
  const QUICK_RANGE_MS = {
    "15m": 15 * 60 * 1000,
    "1h": 60 * 60 * 1000,
    "24h": 24 * 60 * 60 * 1000,
    "7d": 7 * 24 * 60 * 60 * 1000,
  };

  function pad(value) {
    return String(value).padStart(2, "0");
  }

  function parseLocalDate(value) {
    const trimmed = String(value).trim();
    if (!trimmed) return null;
    const parsed = new Date(trimmed);
    return isNaN(parsed.getTime()) ? null : parsed;
  }

  // Formats Unix seconds as a local "YYYY-MM-DD HH:MM:SS" string.
  function formatTime(unixSeconds) {
    if (unixSeconds === null || unixSeconds === undefined) return null;
    const date = new Date(unixSeconds * 1000);
    if (isNaN(date.getTime())) return null;
    return (
      date.getFullYear() +
      "-" +
      pad(date.getMonth() + 1) +
      "-" +
      pad(date.getDate()) +
      " " +
      pad(date.getHours()) +
      ":" +
      pad(date.getMinutes()) +
      ":" +
      pad(date.getSeconds())
    );
  }

  // Renders a compact relative age such as "5m ago" for Unix seconds.
  function relativeTime(unixSeconds) {
    if (unixSeconds === null || unixSeconds === undefined) return null;
    const seconds = Math.floor(Date.now() / 1000) - unixSeconds;
    if (seconds < 0) return "just now";
    if (seconds < 60) return seconds + "s ago";
    const minutes = Math.floor(seconds / 60);
    if (minutes < 60) return minutes + "m ago";
    const hours = Math.floor(minutes / 60);
    if (hours < 24) return hours + "h ago";
    return Math.floor(hours / 24) + "d ago";
  }

  // Converts a datetime-local value (local time) to the ISO 8601 UTC form the
  // log window endpoint expects, e.g. "2026-12-12T06:30:00Z".
  function datetimeLocalToIso(value) {
    const parsed = parseLocalDate(value);
    if (!parsed) return null;
    return parsed.toISOString().replace(/\.\d{3}Z$/, "Z");
  }

  // Converts a datetime-local value (local time) to Unix seconds for the
  // journal query endpoint.
  function datetimeLocalToUnix(value) {
    const parsed = parseLocalDate(value);
    if (!parsed) return null;
    return Math.floor(parsed.getTime() / 1000);
  }

  // Formats a Date as the "YYYY-MM-DDTHH:MM" string a datetime-local input
  // expects, in the browser's local time zone.
  function toDatetimeLocal(date) {
    return (
      date.getFullYear() +
      "-" +
      pad(date.getMonth() + 1) +
      "-" +
      pad(date.getDate()) +
      "T" +
      pad(date.getHours()) +
      ":" +
      pad(date.getMinutes())
    );
  }

  function countChanges(ingress, suffix) {
    return ["routers", "services", "middlewares"].reduce(
      (total, kind) => total + (ingress[kind + "_" + suffix] || []).length,
      0,
    );
  }

  function ingressSummary(ingress) {
    if (!ingress) return "Traefik ingress: unavailable.";
    const text =
      "Traefik ingress: " +
      countChanges(ingress, "added") +
      " added, " +
      countChanges(ingress, "changed") +
      " changed, " +
      countChanges(ingress, "removed") +
      " removed.";
    if (!ingress.current_present)
      return text + " dynamic.yml does not exist yet.";
    return text;
  }

  function dnsSummary(dns) {
    if (!dns) return "Cloudflare DNS: unavailable.";
    if (dns.skipped) {
      return "Cloudflare DNS: skipped (" + (dns.reason || "unavailable") + ").";
    }
    return "Cloudflare DNS: " + (dns.changes || []).length + " change(s).";
  }

  // Mirrors hl-cli format_metric: exited containers report their exit code
  // and an OK or FAILED verdict so the console and CLI read the same.
  function containerStatusText(container) {
    if (container.status !== "exited") return container.status;
    const hasCode =
      container.exit_code !== null && container.exit_code !== undefined;
    const code = hasCode ? String(container.exit_code) : "unknown";
    const verdict = container.exit_code === 0 ? "OK" : "FAILED";
    return "exited (" + code + ") " + verdict;
  }

  function containerText(container) {
    return (
      container.name +
      ": " +
      containerStatusText(container) +
      " health=" +
      (container.health || "none") +
      " cpu=" +
      Number(container.cpu_percent || 0).toFixed(1) +
      "% mem=" +
      (container.memory_mib || 0) +
      " MiB"
    );
  }

  function healthStackText(stack) {
    if (stack.error) return stack.stack + ": " + stack.error;
    const containers = stack.containers || [];
    if (!containers.length) return stack.stack + ": no containers reported";
    return containers.map(containerText).join("; ");
  }

  function containerIsHealthy(container) {
    return (
      (container.status === "running" &&
        (!container.health || container.health === "healthy")) ||
      (container.status === "exited" && container.exit_code === 0)
    );
  }

  function healthStackState(stack) {
    if (stack.error) return "warn";
    const containers = stack.containers || [];
    if (!containers.length) return "warn";
    return containers.every(containerIsHealthy) ? "ok" : "warn";
  }

  function healthLines(health) {
    if (!health) return ["Health: unavailable."];
    if (health.skipped) return ["Health: skipped (no start)."];
    if (!health.available) {
      const detail = health.error ? ": " + health.error : "";
      return ["Docker health unavailable" + detail + "."];
    }
    const stacks = health.stacks || [];
    if (!stacks.length) return ["Health summary: no stacks."];
    return ["Health summary:"].concat(stacks.map(healthStackText));
  }

  function driftLabel(drift) {
    if (!drift) return "unavailable";
    if (drift.status === "in_sync") return "in sync";
    if (drift.status === "missing") return "missing";
    if (drift.status === "drifted") return "drifted";
    return drift.error ? "unavailable (" + drift.error + ")" : "unavailable";
  }

  function driftState(drift) {
    return drift && drift.status === "in_sync" ? "ok" : "warn";
  }

  function rollbackAvailable(entry) {
    if (typeof entry === "boolean") return entry;
    return Boolean(entry && entry.available);
  }

  // Populates a <select> with deployed stack names. Optional selects get an
  // empty "All stacks" entry so blank means "no filter"; required selects
  // get a disabled placeholder so nothing is preselected. The caller-owned
  // seq token drops the write when a newer refresh or sign-out
  // supersedes the in-flight request.
  async function populateStackSelect(hl, selectId, optional, seq) {
    const value = await hl.api(STACKS_PATH);
    if (!hl.isCurrentRequest(selectId, seq)) return;
    const select = document.getElementById(selectId);
    if (!select) return;
    select.replaceChildren();
    const first = document.createElement("option");
    first.value = "";
    first.textContent = optional ? ALL_STACKS_LABEL : PLACEHOLDER_LABEL;
    if (!optional) {
      first.disabled = true;
      first.selected = true;
    }
    select.appendChild(first);
    for (const stack of value.stacks || []) {
      const option = document.createElement("option");
      option.value = stack.name;
      option.textContent = stack.name;
      select.appendChild(option);
    }
  }

  // Wires the 15m/1h/24h/7d quick-range buttons inside a container. Each
  // button sets the "since" datetime-local field to now minus the range and
  // clears "until" so the window runs up to the present.
  function wireQuickRanges(containerId, sinceId, untilId) {
    const container = document.getElementById(containerId);
    const sinceInput = document.getElementById(sinceId);
    const untilInput = document.getElementById(untilId);
    if (!container || !sinceInput) return;
    for (const button of container.querySelectorAll("[data-range]")) {
      const millis = QUICK_RANGE_MS[button.dataset.range];
      if (!millis) continue;
      button.addEventListener("click", () => {
        sinceInput.value = toDatetimeLocal(new Date(Date.now() - millis));
        if (untilInput) untilInput.value = "";
      });
    }
  }

  // Marks a button as in-flight: disabled, visually busy, and aria-busy so
  // assistive tech announces the pending action.
  function setBusy(button, busy) {
    button.disabled = busy;
    button.classList.toggle("busy", busy);
    button.setAttribute("aria-busy", busy ? "true" : "false");
  }

  window.hlHelpers = function (hl) {
    hl.formatTime = formatTime;
    hl.relativeTime = relativeTime;
    hl.datetimeLocalToIso = datetimeLocalToIso;
    hl.datetimeLocalToUnix = datetimeLocalToUnix;
    hl.toDatetimeLocal = toDatetimeLocal;
    hl.ingressSummary = ingressSummary;
    hl.dnsSummary = dnsSummary;
    hl.healthLines = healthLines;
    hl.healthStackText = healthStackText;
    hl.healthStackState = healthStackState;
    hl.driftLabel = driftLabel;
    hl.driftState = driftState;
    hl.rollbackAvailable = rollbackAvailable;
    hl.stackSelect = async function (selectId, optional, seq) {
      return populateStackSelect(hl, selectId, optional, seq);
    };
    hl.wireQuickRanges = wireQuickRanges;
    hl.setBusy = setBusy;
  };
})();
