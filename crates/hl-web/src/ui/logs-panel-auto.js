// Log explorer auto refresh: the checkbox and interval wiring, the quiet
// snapshot poll timer, and the sign-out stop hook. The panel init owns
// the stale-snapshot sequence counter and the quiet snapshot loader and
// hands them in as callbacks, so a late response never renders after a
// pause, stop, or sign-out.

window.hlLogsPanelAuto = function (
  isStreaming,
  autoCheckbox,
  intervalSelect,
  loadQuietly,
  invalidateSnapshot,
) {
  let autoTimer = null;

  function start() {
    stop();
    const seconds = Number(intervalSelect.value) || 15;
    autoTimer = window.setInterval(() => {
      if (isStreaming()) return;
      if (!window.hlCore.isAuthenticated()) {
        stopAll();
        return;
      }
      const view = document.getElementById("view-logs");
      if (!view || view.classList.contains("hidden")) return stop();
      loadQuietly();
    }, seconds * 1000);
  }

  function stop() {
    invalidateSnapshot();
    if (autoTimer === null) return;
    window.clearInterval(autoTimer);
    autoTimer = null;
  }

  function stopAll() {
    stop();
    autoCheckbox.checked = false;
  }

  function resume() {
    const view = document.getElementById("view-logs");
    if (
      autoCheckbox.checked &&
      !isStreaming() &&
      window.hlCore.isAuthenticated() &&
      view &&
      !view.classList.contains("hidden")
    )
      start();
  }

  autoCheckbox.addEventListener("change", () => {
    if (autoCheckbox.checked) start();
    else stop();
  });
  intervalSelect.addEventListener("change", () => {
    if (autoCheckbox.checked) start();
  });

  return {
    start: start,
    pause: stop,
    resume: resume,
    stop: stopAll,
  };
};
