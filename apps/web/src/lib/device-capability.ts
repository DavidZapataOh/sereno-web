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
