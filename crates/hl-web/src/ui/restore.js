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
    hl.registerRefresher("restore", () =>
      hl
        .stackSelect("restore-stack", false)
        .catch((error) => hl.notifyError(error)),
    );

    function selectedStack() {
      const stack = document.getElementById("restore-stack").value.trim();
      if (!stack)
        throw hl.validationError("restore-stack", "choose a stack to restore");
      return stack;
    }

    async function loadSnapshots() {
      hl.setBusy(snapshotButton, true);
      try {
        const stack = selectedStack();
        const value = await hl.api(
          "/api/snapshots/" + encodeURIComponent(stack),
        );
        populateSnapshots(value.snapshots || [], hl);
        const count = (value.snapshots || []).length;
        output.textContent = count
          ? "Loaded " + count + " snapshot(s) for stack " + stack + "."
          : "No snapshots found for stack " + stack + ".";
        hl.notify("Snapshots loaded.", true);
      } catch (error) {
        hl.notifyError(error);
      } finally {
        hl.setBusy(snapshotButton, false);
      }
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

    async function doRestore() {
      hl.setBusy(restoreButton, true);
      try {
        const stack = selectedStack();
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
      } catch (error) {
        hl.notifyError(error);
      } finally {
        hl.setBusy(restoreButton, false);
      }
    }
  };
})();
