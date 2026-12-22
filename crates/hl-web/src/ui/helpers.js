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
    const trimmed = String(value).trim();
    if (!trimmed) return null;
    const parsed = new Date(trimmed);
    if (isNaN(parsed.getTime())) return null;
    return parsed.toISOString().replace(/\.\d{3}Z$/, "Z");
  }

  // Converts a datetime-local value (local time) to Unix seconds for the
  // journal query endpoint.
  function datetimeLocalToUnix(value) {
    const trimmed = String(value).trim();
    if (!trimmed) return null;
    const parsed = new Date(trimmed);
    if (isNaN(parsed.getTime())) return null;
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

  window.hlHelpers = function (hl) {
    hl.formatTime = formatTime;
    hl.relativeTime = relativeTime;
    hl.datetimeLocalToIso = datetimeLocalToIso;
    hl.datetimeLocalToUnix = datetimeLocalToUnix;
    hl.toDatetimeLocal = toDatetimeLocal;

    // Populates a <select> with deployed stack names. Optional selects get an
    // empty "All stacks" entry so blank means "no filter"; required selects
    // get a disabled placeholder so nothing is preselected.
    hl.stackSelect = async function (selectId, optional) {
      const value = await hl.api(STACKS_PATH);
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
    };

    // Wires the 15m/1h/24h/7d quick-range buttons inside a container. Each
    // button sets the "since" datetime-local field to now minus the range and
    // clears "until" so the window runs up to the present.
    hl.wireQuickRanges = function (containerId, sinceId, untilId) {
      const container = document.getElementById(containerId);
      const sinceInput = document.getElementById(sinceId);
      const untilInput = document.getElementById(untilId);
      if (!container || !sinceInput) return;
      for (const button of container.querySelectorAll("[data-range]")) {
        const range = button.dataset.range;
        const millis = QUICK_RANGE_MS[range];
        if (!millis) continue;
        button.addEventListener("click", () => {
          sinceInput.value = toDatetimeLocal(new Date(Date.now() - millis));
          if (untilInput) untilInput.value = "";
        });
      }
    };

    // Marks a button as in-flight: disabled, visually busy, and aria-busy so
    // assistive tech announces the pending action.
    hl.setBusy = function (button, busy) {
      button.disabled = busy;
      button.classList.toggle("busy", busy);
      button.setAttribute("aria-busy", busy ? "true" : "false");
    };
  };
})();
