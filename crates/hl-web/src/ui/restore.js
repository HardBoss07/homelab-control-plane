// Restore panel: stack dropdown, snapshot picker, and a TOTP-gated restore
// guarded by a confirmation dialog that shows the exact stack and snapshot
// before the request is submitted. Output is a readable summary, not raw JSON.

(function () {
  const EMPTY_TEXT = "-";

  window.hlRestore = function (hl) {
    hl = hl || window.hlCore;
    const output = document.getElementById("restore-output");
    const snapshotButton = document.getElementById("load-snapshots");
    const restoreButton = document.getElementById("do-restore");

    document
      .getElementById("load-snapshots")
      .addEventListener("click", loadSnapshots);
    document.getElementById("do-restore").addEventListener("click", doRestore);
    hl.registerRefresher("restore", () => {
      if (!hl.isAuthenticated()) return;
      const seq = hl.beginRequest("restore-stack");
      hl.stackSelect("restore-stack", false, seq).catch((error) => {
        if (hl.isCurrentRequest("restore-stack", seq)) hl.notifyError(error);
      });
    });

    function loadSnapshots() {
      hl.withBusy(snapshotButton, async () => {
        const stack = hl.requireSelectedStack(
          "restore-stack",
          "restore-stack",
          "choose a stack to restore",
        );
        const value = await hl.api(
          "/api/snapshots/" + encodeURIComponent(stack),
        );
        populateSnapshots(value.snapshots || [], hl);
        const count = (value.snapshots || []).length;
        output.textContent = count
          ? "Loaded " + count + " snapshot(s) for stack " + stack + "."
          : "No snapshots found for stack " + stack + ".";
        hl.notify("Snapshots loaded.", true);
      });
    }

    function populateSnapshots(snapshots, hl) {
      const select = document.getElementById("restore-snapshot");
      select.replaceChildren();
      const latest = document.createElement("option");
      latest.value = "";
      latest.textContent = "latest";
      select.appendChild(latest);
      for (const snap of snapshots) {
        const id = snap.id || snap.short_id || "";
        const label = snap.short_id || snap.id || EMPTY_TEXT;
        const option = document.createElement("option");
        option.textContent = snap.time ? label + " (" + snap.time + ")" : label;
        option.value = id;
        select.appendChild(option);
      }
    }

    function doRestore() {
      hl.withBusy(restoreButton, async () => {
        const stack = hl.requireSelectedStack(
          "restore-stack",
          "restore-stack",
          "choose a stack to restore",
        );
        const snapshot = document
          .getElementById("restore-snapshot")
          .value.trim();
        const actor =
          document.getElementById("restore-actor").value.trim() ||
          hl.DEFAULT_ACTOR;
        const confirmed = await hl.confirmDialog({
          title: "Restore stack " + stack,
          message:
            "This replaces the live stack state with the selected snapshot. " +
            "A safety snapshot of the current state is taken first.",
          fields: [
            {
              name: "confirm",
              label: "Type the stack name exactly",
              require: stack,
            },
          ],
        });
        if (!confirmed) {
          hl.notify("Restore cancelled.", true);
          return;
        }
        const code = hl.requireTotp(
          document.getElementById("restore-code").value,
        );
        const body = snapshot
          ? { code: code, snapshot: snapshot }
          : { code: code };
        const value = await hl.api(
          "/api/restore/" + encodeURIComponent(stack),
          {
            method: "POST",
            headers: { [hl.HEADER_ACTOR]: actor },
            body: JSON.stringify(body),
          },
        );
        output.textContent =
          "Restored stack " +
          (value.stack || stack) +
          (value.snapshot
            ? " from snapshot " + value.snapshot
            : " from the latest snapshot") +
          " by " +
          (value.actor || actor) +
          (value.image ? " at image " + value.image : "") +
          ".";
        hl.notify("Restore applied.", true);
      });
    }
  };
})();
