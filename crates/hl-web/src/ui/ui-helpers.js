// Shared action helpers attached to hlCore after helpers.js and before the
// panel modules run: busy-guarded action execution, busy-guarded button
// wiring, required stack selection, and the backup summary formatter shared
// by the panels and status quick actions. Panels build the DOM with
// textContent only.

(function () {
  const BACKUP_DEFAULT_ACTOR = "web";

  function displayOr(value, fallback) {
    return value === null || value === undefined ? fallback : String(value);
  }

  // Runs an action with its button marked busy, reports failures through the
  // shared toast system, and always clears the busy state.
  async function withBusy(hl, button, action) {
    hl.setBusy(button, true);
    try {
      await action();
    } catch (error) {
      hl.notifyError(error);
    } finally {
      hl.setBusy(button, false);
    }
  }

  // Wires a button id to its handler through the busy guard, so the button
  // stays disabled and aria-busy while its request is in flight.
  function wireButton(hl, id, fn) {
    const button = document.getElementById(id);
    button.addEventListener("click", () => withBusy(hl, button, fn));
  }

  // Reads a required stack select, throwing the same validation error shape
  // the server sends back so notifyError highlights the offending field.
  function requireSelectedStack(hl, selectId, field, message) {
    const stack = document.getElementById(selectId).value.trim();
    if (!stack) throw hl.validationError(field, message);
    return stack;
  }

  // One backup summary sentence for every surface that shows a backup result.
  function formatBackupSummary(value) {
    return (
      "Backup complete: " +
      displayOr(value.stacks_hooked, 0) +
      " stack(s) hooked, retention " +
      (value.pruned ? "pruned" : "not pruned") +
      ", staging " +
      (value.staging_purged ? "purged" : "kept") +
      " by " +
      displayOr(value.actor, BACKUP_DEFAULT_ACTOR) +
      "."
    );
  }

  window.hlUiHelpers = function (hl) {
    hl.withBusy = function (button, action) {
      return withBusy(hl, button, action);
    };
    hl.wire = function (id, fn) {
      wireButton(hl, id, fn);
    };
    hl.requireSelectedStack = function (selectId, field, message) {
      return requireSelectedStack(hl, selectId, field, message);
    };
    hl.formatBackupSummary = formatBackupSummary;
  };
})();
