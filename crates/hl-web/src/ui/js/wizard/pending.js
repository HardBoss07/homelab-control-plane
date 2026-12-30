// Interrupted-session recovery: lists the journal-scan results from
// /api/wizard/pending, excludes the live session, and offers Resume or a
// confirmed Discard for every other row.

(function () {
  function pendingSummary(entry) {
    const step = String(entry.next_step ?? "start");
    return (
      "Stopped at step " +
      step +
      (entry.when ? ", started " + entry.when : "") +
      (entry.stamp ? " (" + entry.stamp + ")" : "") +
      ", session " +
      entry.id
    );
  }

  function create(hl, state, beginSession, guarded) {
    const pendingBox = document.getElementById("wizard-pending");

    async function refresh() {
      if (!hl.isAuthenticated()) return;
      const seq = hl.beginRequest("wizard-pending");
      try {
        const value = await hl.api("/api/wizard/pending");
        if (!hl.isCurrentRequest("wizard-pending", seq)) return;
        renderPending(value.pending || []);
      } catch (error) {
        if (!hl.isCurrentRequest("wizard-pending", seq)) return;
        hl.notifyError(error);
      }
    }

    function renderPending(pending) {
      pendingBox.replaceChildren();
      // The journal scan also lists the live session; showing it here
      // would invite resuming a session that is already running.
      const rows = pending.filter((entry) => entry.id !== state.sessionId);
      if (!rows.length) {
        pendingBox.appendChild(
          hl.el("p", "muted", "No interrupted wizard sessions."),
        );
        return;
      }
      for (const entry of rows) pendingBox.appendChild(row(entry));
    }

    function resumeSession(entry) {
      return hl
        .api("/api/wizard/resume", {
          method: "POST",
          body: JSON.stringify({ id: entry.id }),
        })
        .then((value) => {
          beginSession(value);
          hl.notify("Session resumed.", true);
          refresh();
        });
    }

    function discardSession(entry) {
      return hl
        .api("/api/wizard/pending/discard", {
          method: "POST",
          body: JSON.stringify({ id: entry.id }),
        })
        .then((value) => {
          hl.notify(
            "Interrupted session " + value.session_id + " discarded.",
            true,
          );
          refresh();
        });
    }

    function row(entry) {
      const rowNode = hl.el("div", "row");
      // Redacted summary: only the step counter, start time, and session id
      // are exposed by the pending endpoint.
      const summary = {
        ...entry,
        when: hl.relativeTime(entry.created_at),
        stamp: hl.formatTime(entry.created_at),
      };
      rowNode.appendChild(hl.el("span", "muted", pendingSummary(summary)));
      const resumeButton = hl.el("button", "", "Resume");
      resumeButton.type = "button";
      // Resume starts a live session, so it carries the busy guard: a
      // double click must not fire two concurrent resume requests.
      resumeButton.addEventListener("click", () => {
        guarded(resumeButton, () => resumeSession(entry));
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
          guarded(discardButton, () => discardSession(entry));
        });
      });
      rowNode.appendChild(discardButton);
      return rowNode;
    }

    return refresh;
  }

  window.hlWizardPending = { create };
})();
