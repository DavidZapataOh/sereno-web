import type { BrowserContextOptions } from "@playwright/test";

export type ProfileName = "mobile" | "tablet" | "desktop";

export type Profile = {
  viewport: { width: number; height: number };
  deviceScaleFactor: number;
  cpuSlowdown: number;
  network: {
    latencyMs: number;
    downloadKbps: number;
    uploadKbps: number;
  } | null;
};

const LOW_END_NETWORK = {
  latencyMs: 150,
  downloadKbps: 1638.4,
  uploadKbps: 750,
};

export const PROFILES: Record<ProfileName, Profile> = {
  mobile: {
    viewport: { width: 390, height: 844 },
    deviceScaleFactor: 3,
    cpuSlowdown: 4,
    network: LOW_END_NETWORK,
  },
  tablet: {
    viewport: { width: 768, height: 1024 },
    deviceScaleFactor: 2,
    cpuSlowdown: 4,
    network: LOW_END_NETWORK,
  },
  desktop: {
    viewport: { width: 1440, height: 900 },
    deviceScaleFactor: 1,
    cpuSlowdown: 1,
    network: null,
  },
};

export function contextOptions(profile: ProfileName): BrowserContextOptions {
  const { viewport, deviceScaleFactor } = PROFILES[profile];
  const touch = profile !== "desktop";
  return {
    viewport,
    deviceScaleFactor,
    isMobile: touch,
    hasTouch: touch,
    locale: "es-CO",
    timezoneId: "America/Bogota",
  };
}
