/** ¿Este equipo merece la capa rica (Rive)? Sin movimiento reducido, sin ahorro de datos y con hardware suficiente. */
export function equipoCapaz({ permitirMovil = false } = {}) {
  if (typeof window === "undefined") return false;
  if (window.matchMedia("(prefers-reduced-motion: reduce)").matches)
    return false;
  if (!permitirMovil && window.matchMedia("(max-width: 900px)").matches)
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
