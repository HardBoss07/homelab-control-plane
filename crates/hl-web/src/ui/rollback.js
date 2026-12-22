// Rollback panel: stack dropdown and a TOTP-gated rollback guarded by a
// confirmation dialog that shows the exact stack before the request is
// submitted. Output is a readable summary, not raw JSON.

(function () {
  window.hlRollback = function (hl) {
    hl = hl || window.hlCore;
    const output = document.getElementById("rollback-output");
    const button = document.getElementById("do-rollback");

    document
      .getElementById("do-rollback")
      .addEventListener("click", doRollback);
    hl.registerRefresher("rollback", () =>
      hl
        .stackSelect("rollback-stack", false)
        .catch((error) => hl.notifyError(error)),
    );

    function selectedStack() {
      const stack = document.getElementById("rollback-stack").value.trim();
      if (!stack)
        throw hl.validationError(
          "rollback-stack",
          "choose a stack to roll back",
        );
      return stack;
    }

    async function doRollback() {
      hl.setBusy(button, true);
      try {
        const stack = selectedStack();
        const actor =
          document.getElementById("rollback-actor").value.trim() ||
          hl.DEFAULT_ACTOR;
        const confirmed = await hl.confirmDialog({
          title: "Roll back stack " + stack,
          message:
            "This redeploys the last known good image for the stack. Containers are restarted.",
          fields: [
            {
              name: "confirm",
              label: "Type the stack name exactly",
              require: stack,
            },
          ],
        });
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
            body: JSON.stringify({ code }),
          },
        );
        output.textContent =
          "Rolled back stack " +
          (value.stack || stack) +
          (value.image ? " to image " + value.image : "") +
          (value.digest ? " (digest " + value.digest + ")" : "") +
          " by " +
          (value.actor || actor) +
          ".";
        hl.notify("Rollback applied.", true);
      } catch (error) {
        hl.notifyError(error);
      } finally {
        hl.setBusy(button, false);
      }
    }
  };
})();
