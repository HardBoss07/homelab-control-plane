// Apply job event stream: one native EventSource per apply job, no
// polling. The POST result carries the job id and event URL (202) or
// names the active job (409), and both paths follow the same stream.
// Transient drops are tolerated up to a bounded cap because the job
// keeps running server-side and its events stay replayable through the
// Last-Event-ID journal. The module closes the active stream on page
// unload and exposes stop() for the session sign-out and expiry paths.

(function () {
  const APPLY_PATH = "/api/apply";
  const EVENTS_PATH_PREFIX = "/api/apply/jobs/";
  const EVENTS_PATH_SUFFIX = "/events";
  const CONFLICT_CODE = "apply_in_progress";
  const MAX_TRANSIENT_DROPS = 5;
  const RECOVERY_TEXT =
    "Event stream dropped after " +
    MAX_TRANSIENT_DROPS +
    " reconnect attempts. The apply job continues on the server; " +
    "check the Event Journal for the outcome. An expired Cloudflare Access " +
    "session may require reloading the page.";

  // The one stream this module owns: { source, resolve } while open.
  let pending = null;

  // Closes the active stream and resolves its caller with null, which
  // tells the panels to skip rendering after sign out or page teardown.
  function stop() {
    if (pending === null) return;
    const entry = pending;
    pending = null;
    entry.source.close();
    entry.resolve(null);
  }

  function conflictEventsUrl(error) {
    if (!error || error.code !== CONFLICT_CODE || !error.active_job_id)
      return null;
    return (
      EVENTS_PATH_PREFIX +
      encodeURIComponent(error.active_job_id) +
      EVENTS_PATH_SUFFIX
    );
  }

  async function resolveEventsUrl(hl, body) {
    try {
      const value = await hl.api(APPLY_PATH, {
        method: "POST",
        body: JSON.stringify(body || {}),
      });
      if (
        !value ||
        typeof value.events_url !== "string" ||
        value.events_url === ""
      ) {
        throw new Error("apply response is missing events_url");
      }
      return value.events_url;
    } catch (error) {
      // A 409 carries the active job id: follow the in-flight job
      // instead of treating the conflict as a hard failure.
      const conflictUrl = conflictEventsUrl(error);
      if (conflictUrl) return conflictUrl;
      throw error;
    }
  }

  // Posts one apply request and follows the job to a terminal event.
  // onStatus(text) renders one live line per queued or running frame.
  // Resolves with the terminal outcome object, with a dropped outcome
  // when the stream gives up, or with null when stop() tore it down.
  async function run(hl, onStatus, body) {
    stop();
    const eventsUrl = await resolveEventsUrl(hl, body);
    return await follow(eventsUrl, onStatus);
  }

  function parseEvent(event) {
    try {
      return JSON.parse(event.data);
    } catch {
      return null;
    }
  }

  function terminalOutcome(event, data) {
    if (event.type === "completed")
      return { outcome: "completed", result: data.result || {} };
    if (event.type === "failed")
      return {
        outcome: "failed",
        error: data.error || data.detail || "apply job failed",
        result: data.result || null,
      };
    return null;
  }

  // Opens the EventSource and settles the promise on the first terminal
  // event, the drop cap, or an external stop().
  function follow(eventsUrl, onStatus) {
    return new Promise((resolve) => {
      const source = new EventSource(eventsUrl, { withCredentials: true });
      const entry = { source: source, resolve: resolve };
      pending = entry;
      let drops = 0;
      let finished = false;

      const finish = (outcome) => {
        if (finished) return;
        finished = true;
        pending = null;
        source.close();
        resolve(outcome);
      };

      const handle = (event) => {
        if (finished) return;
        const data = parseEvent(event);
        if (data === null) return;
        drops = 0;
        const terminal = terminalOutcome(event, data);
        if (terminal) {
          finish(terminal);
          return;
        }
        // queued and running frames carry the journal detail line.
        onStatus(data.detail || data.status);
      };

      source.addEventListener("queued", handle);
      source.addEventListener("running", handle);
      source.addEventListener("completed", handle);
      source.addEventListener("failed", handle);

      source.onerror = () => {
        if (finished) return;
        if (source.readyState === EventSource.CLOSED) {
          // The endpoint ended the stream without a terminal event
          // (job gone or session lost): close now, no retry.
          finish({ outcome: "dropped", message: RECOVERY_TEXT });
          return;
        }
        // Transient drop: the browser reconnects with Last-Event-ID
        // and the server replays the buffered journal. After the cap
        // the stream closes and the caller reports recovery.
        drops += 1;
        if (drops >= MAX_TRANSIENT_DROPS)
          finish({ outcome: "dropped", message: RECOVERY_TEXT });
      };
    });
  }

  // Page teardown: never leave an apply stream open across a reload.
  window.addEventListener("beforeunload", stop);

  window.hlApplyStream = {
    run: run,
    stop: stop,
  };
})();
