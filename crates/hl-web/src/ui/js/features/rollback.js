// Rollback panel: stack dropdown and a TOTP-gated rollback guarded by a
// confirmation dialog that shows the exact stack before the request is
// submitted. Output is a readable summary, not raw JSON.

(function () {
  function rollbackConfirmation(stack, noStart) {
    return {
      title: "Roll back stack " + stack,
      message: noStart
        ? "This re-renders the stack Compose file for the last known good digest and pins it without starting containers."
        : "This redeploys the last known good image for the stack. Containers are restarted.",
      fields: [
        {
          name: "confirm",
          label: "Type the stack name exactly",
          require: stack,
        },
      ],
    };
  }

  function rollbackSummary(value, stack, actor, pinned) {
    return (
      (pinned ? "Pinned stack " : "Rolled back stack ") +
      (value.stack || stack) +
      (value.image ? " to image " + value.image : "") +
      (value.digest ? " (digest " + value.digest + ")" : "") +
      " by " +
      (value.actor || actor) +
      (pinned ? " without starting containers." : ".")
    );
  }

  window.hlRollback = function (hl) {
    hl = hl || window.hlCore;
    const output = document.getElementById("rollback-output");
    const button = document.getElementById("do-rollback");

    button.addEventListener("click", doRollback);
    hl.registerRefresher("rollback", () => {
      if (!hl.isAuthenticated()) return;
      const seq = hl.beginRequest("rollback-stack");
      hl.stackSelect("rollback-stack", false, seq).catch((error) => {
        if (hl.isCurrentRequest("rollback-stack", seq)) hl.notifyError(error);
      });
    });

    function doRollback() {
      hl.withBusy(button, async () => {
        const stack = hl.requireSelectedStack(
          "rollback-stack",
          "rollback-stack",
          "choose a stack to roll back",
        );
        const actor =
          document.getElementById("rollback-actor").value.trim() ||
          hl.DEFAULT_ACTOR;
        const noStart = document.getElementById("rollback-no-start").checked;
        const confirmed = await hl.confirmDialog(
          rollbackConfirmation(stack, noStart),
        );
        if (!confirmed) {
          hl.notify("Rollback cancelled.", true);
          return;
        }
        const code = hl.requireTotp(
          document.getElementById("rollback-code").value,
        );
        const value = await hl.api(
          "/api/rollback/" + encodeURIComponent(stack),
          {
            method: "POST",
            headers: { [hl.HEADER_ACTOR]: actor },
            body: JSON.stringify({ code, no_start: noStart }),
          },
        );
        const pinned = value.no_start || noStart;
        output.textContent = rollbackSummary(value, stack, actor, pinned);
        hl.notify(pinned ? "Rollback pinned." : "Rollback applied.", true);
      });
    }
  };
})();
