// Interrupted-session recovery: lists the journal-scan results from
// /api/wizard/pending, excludes the live session, and offers Resume or a
// confirmed Discard for every other row.

(function () {
  function create(hl, state, beginSession, guarded) {
    const pendingBox = document.getElementById("wizard-pending");

    async function refresh() {
      if (!hl.isAuthenticated()) return;
      const seq = hl.beginRequest("wizard-pending");
      try {
        const value = await hl.api("/api/wizard/pending");
        if (!hl.isCurrentRequest("wizard-pending", seq)) return;
        pendingBox.replaceChildren();
        // The journal scan also lists the live session; showing it here
        // would invite resuming a session that is already running.
        const rows = (value.pending || []).filter(
          (entry) => entry.id !== state.sessionId,
        );
        if (!rows.length) {
          pendingBox.appendChild(
            hl.el("p", "muted", "No interrupted wizard sessions."),
          );
          return;
        }
        for (const entry of rows) pendingBox.appendChild(row(entry));
      } catch (error) {
        if (!hl.isCurrentRequest("wizard-pending", seq)) return;
        hl.notifyError(error);
      }
    }

    function row(entry) {
      const rowNode = hl.el("div", "row");
      // Human-readable summary: flow, the step it stopped at, and when it
      // started, with the raw session id kept for support lookups.
      const step = entry.label || entry.next_step || "start";
      const when = hl.relativeTime(entry.created_at);
      const stamp = hl.formatTime(entry.created_at);
      rowNode.appendChild(
        hl.el(
          "span",
          "muted",
          entry.flow.replace(/-/g, " ") +
            " flow, stopped at " +
            step +
            (when ? ", started " + when : "") +
            (stamp ? " (" + stamp + ")" : "") +
            ", session " +
            entry.id,
        ),
      );
      const resumeButton = hl.el("button", "", "Resume");
      resumeButton.type = "button";
      // Resume starts a live session, so it carries the busy guard: a
      // double click must not fire two concurrent resume requests.
      resumeButton.addEventListener("click", () => {
        guarded(resumeButton, async () => {
          const value = await hl.api("/api/wizard/resume", {
            method: "POST",
            body: JSON.stringify({ id: entry.id }),
          });
          beginSession(value);
          hl.notify("Session resumed.", true);
          refresh();
        });
      });
      rowNode.appendChild(resumeButton);
      const discardButton = hl.el("button", "danger", "Discard");
      discardButton.type = "button";
      // Discard deletes the saved journal, so confirm first; the shared
      // busy guard then covers the POST like every other wizard action.
      discardButton.addEventListener("click", () => {
        hl.confirmDialog({
          title: "Discard interrupted session",
          message:
            "This permanently deletes the journal for session " +
            entry.id +
            ". The setup cannot be resumed afterwards.",
          confirmLabel: "Discard",
        }).then((values) => {
          if (!values) return;
          guarded(discardButton, async () => {
            const value = await hl.api("/api/wizard/pending/discard", {
              method: "POST",
              body: JSON.stringify({ id: entry.id }),
            });
            hl.notify(
              "Interrupted session " + value.session_id + " discarded.",
              true,
            );
            refresh();
          });
        });
      });
      rowNode.appendChild(discardButton);
      return rowNode;
    }

    return refresh;
  }

  window.hlWizardPending = { create };
})();
