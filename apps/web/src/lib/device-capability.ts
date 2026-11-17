/**
 * How long the above-the-fold Rive scenes (hero and logo) wait for the page to load before they
 * start loading anyway: the same bound the hero had before loading was deferred, so a slow page
 * never keeps them blank longer than it did then.
 */
export const RIVE_MAX_WAIT = 600;

/** Whether this device gets the rich Rive layer: no reduced motion, no data saver and enough hardware. */
export function isCapableDevice({ allowMobile = false } = {}): boolean {
  if (typeof window === "undefined") return false;
  if (window.matchMedia("(prefers-reduced-motion: reduce)").matches)
    return false;
  if (!allowMobile && window.matchMedia("(max-width: 900px)").matches)
    return false;
  const nav = navigator as Navigator & {
    connection?: { saveData?: boolean };
    deviceMemory?: number;
  };
  if (nav.connection?.saveData) return false;
  if ((nav.hardwareConcurrency ?? 4) < 4) return false;
  if ((nav.deviceMemory ?? 4) < 4) return false;
  return true;
}
