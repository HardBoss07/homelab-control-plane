// Stack lifecycle action buttons: start, stop, restart, the TOTP-confirmed
// image update, and the TOTP-confirmed removal. Built by the stacks panel
// factory, which supplies the shared hl surface and the post-removal
// refresh callback. Every button stays busy-guarded through hl.withBusy.

window.hlStacksActions = function (hl, refreshStacks) {
  function actionButton(stack, action) {
    const button = hl.el("button", action === "stop" ? "danger" : "", action);
    button.type = "button";
    button.addEventListener("click", () =>
      hl.withBusy(button, async () => {
        const value = await hl.api(
          "/api/stacks/" + encodeURIComponent(stack) + "/" + action,
          { method: "POST" },
        );
        hl.notify("Stack " + value.stack + " " + value.action + ".", true);
      }),
    );
    return button;
  }

  function updateButton(stack) {
    const button = hl.el("button", "", "update image");
    button.type = "button";
    button.addEventListener("click", () =>
      hl.withBusy(button, async () => {
        const values = await hl.confirmDialog({
          title: "Update image for " + stack,
          message:
            "This redeploys the stack at its pinned digest and runs the pre-update backup when configured. A current 6-digit TOTP code is required.",
          fields: [{ name: "code", label: "TOTP code", totp: true }],
        });
        if (!values) return;
        const value = await hl.api("/api/update/" + encodeURIComponent(stack), {
          method: "POST",
          body: JSON.stringify({ code: values.code }),
        });
        const label = value.changed
          ? "updated to " + value.digest
          : "already current";
        hl.notify("Stack " + value.stack + " " + label + ".", true);
      }),
    );
    return button;
  }

  function removeButton(stack) {
    const button = hl.el("button", "danger", "remove");
    button.type = "button";
    button.addEventListener("click", () =>
      hl.withBusy(button, async () => {
        const values = await hl.confirmDialog({
          title: "Remove stack " + stack,
          message:
            "This stops every container of the stack, deletes it from the manifest, and removes its scoped .env file.",
          fields: [
            {
              name: "confirm",
              label: "Type the stack name exactly",
              require: stack,
            },
            { name: "code", label: "TOTP code", totp: true },
          ],
        });
        if (!values) return;
        const value = await hl.api(
          "/api/stacks/" + encodeURIComponent(stack) + "/remove",
          {
            method: "POST",
            body: JSON.stringify({
              code: values.code,
              confirm: values.confirm,
            }),
          },
        );
        hl.notify("Stack " + value.stack + " removed.", true);
        refreshStacks();
      }),
    );
    return button;
  }

  return {
    actionButton: actionButton,
    updateButton: updateButton,
    removeButton: removeButton,
  };
};
