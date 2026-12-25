// Status dot builder: one functional dot per health or status indicator.
// The state rides in data-state so styles-states.css colors the dot with
// the matching severity token; unknown or absent states fall back to the
// neutral gray. Loaded right after core-dom.js, which creates window.hlCore,
// and before every panel module that renders indicators.

(function () {
  const STATES = ["ok", "warn", "error"];

  window.hlCore.statusDot = function (state) {
    const dot = document.createElement("span");
    dot.className = "status-dot";
    dot.setAttribute("data-state", STATES.includes(state) ? state : "idle");
    // The adjacent text label carries the accessible meaning, so the dot
    // stays hidden from assistive technology.
    dot.setAttribute("aria-hidden", "true");
    return dot;
  };
})();
