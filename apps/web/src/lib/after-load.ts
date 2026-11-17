type IdleWindow = Window & {
  requestIdleCallback?: (cb: () => void, o?: { timeout: number }) => number;
  cancelIdleCallback?: (id: number) => void;
};

/** Runs `callback` when the main thread is idle, or after `timeout` ms at the latest. Returns a cancel function. */
export function onIdle(callback: () => void, timeout: number) {
  const w = window as IdleWindow;
  if (w.requestIdleCallback) {
    const id = w.requestIdleCallback(callback, { timeout });
    return () => w.cancelIdleCallback?.(id);
  }
  // Fallback where requestIdleCallback is unavailable: idle callbacks usually fire well before
  // their timeout, so halfway through it.
  const id = window.setTimeout(callback, timeout / 2);
  return () => clearTimeout(id);
}

/**
 * Runs `callback` once, when the page has finished loading and the main thread is idle, so
 * deferred work never competes with first paint. With `maxWait`, it runs that many ms after the
 * call at the latest, even if the page is still loading. Returns a cancel function.
 */
export function afterLoadIdle(
  callback: () => void,
  { timeout = 2000, maxWait }: { timeout?: number; maxWait?: number } = {},
) {
  let done = false;
  let cancelIdle = () => {};
  const run = () => {
    if (done) return;
    done = true;
    cancel();
    callback();
  };
  const schedule = () => (cancelIdle = onIdle(run, timeout));
  const cap = maxWait === undefined ? 0 : window.setTimeout(run, maxWait);
  if (document.readyState === "complete") schedule();
  else window.addEventListener("load", schedule, { once: true });
  function cancel() {
    done = true;
    window.removeEventListener("load", schedule);
    cancelIdle();
    clearTimeout(cap);
  }
  return cancel;
}
