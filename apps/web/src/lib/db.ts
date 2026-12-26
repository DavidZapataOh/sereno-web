import { neon } from "@neondatabase/serverless";

/** Neon SQL client. DATABASE_URL is injected by the Vercel integration. */
export function sql() {
  const url = process.env.DATABASE_URL;
  if (!url) throw new Error("DATABASE_URL is not set");
  return neon(url);
}

/** Privacy notice version a person accepts when leaving their number. Bump it when the text changes. */
export const PRIVACY_NOTICE_VERSION = "2026-12-26.1";
