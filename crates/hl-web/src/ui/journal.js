// Journal panel: audit event query with severity level filtering, regex and
// substring search, datetime-local time windows, quick range buttons, a stack
// dropdown, and readable local timestamps instead of raw Unix epoch numbers.
// Query values convert to the backend's u64 form.

(function () {
  const JOURNAL_EMPTY_TEXT = "No matching journal events.";
  const EMPTY_CELL = "-";

  window.hlJournal = function (hl) {
    hl = hl || window.hlCore;
    const output = document.getElementById("journal-output");
    const button = document.getElementById("load-journal");

    document
      .getElementById("load-journal")
      .addEventListener("click", loadJournal);
    hl.wireQuickRanges("journal-quick", "journal-since", "journal-until");
    hl.registerRefresher("journal", refreshStackDropdown);

    function refreshStackDropdown() {
      if (!hl.isAuthenticated()) return;
      const seq = hl.beginRequest("journal-stack");
      hl.stackSelect("journal-stack", true, seq).catch((error) => {
        if (hl.isCurrentRequest("journal-stack", seq)) hl.notifyError(error);
      });
    }

    function journalQuery() {
      const params = new URLSearchParams();
      const stack = document.getElementById("journal-stack").value.trim();
      if (stack) params.set("stack", stack);
      const kind = document.getElementById("journal-kind").value.trim();
      if (kind) params.set("kind", kind);
      const level = document.getElementById("journal-level").value.trim();
      if (level && level !== "all") params.set("level", level);
      const pattern = document.getElementById("journal-pattern").value.trim();
      if (pattern) {
        params.set("pattern", pattern);
        params.set("mode", document.getElementById("journal-mode").value);
      }
      const since = hl.datetimeLocalToUnix(
        document.getElementById("journal-since").value,
      );
      if (since !== null) params.set("since", String(since));
      const until = hl.datetimeLocalToUnix(
        document.getElementById("journal-until").value,
      );
      if (until !== null) params.set("until", String(until));
      return params;
    }

    function formatEvent(event, hl) {
      return [
        hl.formatTime(event.timestamp) || EMPTY_CELL,
        event.kind,
        event.stack || EMPTY_CELL,
        event.actor || EMPTY_CELL,
        event.detail,
      ].join(" ");
    }

    function loadJournal() {
      hl.withBusy(button, async () => {
        const value = await hl.api("/api/journal?" + journalQuery().toString());
        const events = value.events || [];
        output.textContent =
          events.map((event) => formatEvent(event, hl)).join("\n") ||
          JOURNAL_EMPTY_TEXT;
        hl.notify("Journal loaded.", true);
      });
    }
  };
})();
