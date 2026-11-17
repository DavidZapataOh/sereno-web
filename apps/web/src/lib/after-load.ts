/**
 * Runs `callback` once the page has finished loading and the main thread is idle, so
 * deferred work never competes with first paint. Returns a function that cancels it.
 */
export function afterLoadIdle(callback: () => void, timeout = 2000) {
  // Safari has no requestIdleCallback.
  const w = window as Window & {
    requestIdleCallback?: (cb: () => void, o?: { timeout: number }) => number;
    cancelIdleCallback?: (id: number) => void;
  };
  let idle = 0;
  let timer = 0;
  const schedule = () => {
    if (w.requestIdleCallback)
      idle = w.requestIdleCallback(callback, { timeout });
    else timer = window.setTimeout(callback, 200);
  };
  if (document.readyState === "complete") schedule();
  else window.addEventListener("load", schedule, { once: true });
  return () => {
    window.removeEventListener("load", schedule);
    if (idle) w.cancelIdleCallback?.(idle);
    clearTimeout(timer);
  };
}
