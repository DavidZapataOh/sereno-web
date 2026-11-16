import type { FirstTouch } from "./analytics";

export type WaitlistRequest = {
  phone: string;
  consent: true;
  firstTouch: Required<Record<keyof FirstTouch, string | null>>;
  anonymousId: string | null;
  remind: boolean;
  nitLastTwoDigits: string | null;
};

type ParseResult =
  | { ok: true; value: WaitlistRequest }
  | { ok: false; error: "invalid_phone" | "missing_consent" };

/** Short text or null: browser input is trimmed and capped before it is stored. */
const short = (v: unknown) =>
  typeof v === "string" && v.trim() ? v.trim().slice(0, 120) : null;

const record = (v: unknown): Record<string, unknown> =>
  v && typeof v === "object" ? (v as Record<string, unknown>) : {};

/** Legacy keys keep tabs loaded before the endpoint rename working. */
export function parseWaitlistRequest(body: unknown): ParseResult {
  const b = record(body);
  const phone = String(b.phone ?? b["numero"] ?? "");
  if (!/^3\d{9}$/.test(phone)) return { ok: false, error: "invalid_phone" };
  if ((b.consent ?? b["acepta"]) !== true)
    return { ok: false, error: "missing_consent" };

  const remind = (b.remind ?? b["recordar"]) === true;
  const nit = b.nitLastTwoDigits ?? b["nitDigitos"];
  const nitLastTwoDigits =
    remind && typeof nit === "string" && /^\d{2}$/.test(nit) ? nit : null;

  const t = record(b.firstTouch ?? b["toque"]);
  const anonymousId = b.anonymousId ?? b.anon;
  return {
    ok: true,
    value: {
      phone,
      consent: true,
      firstTouch: {
        utm_source: short(t.utm_source),
        utm_medium: short(t.utm_medium),
        utm_campaign: short(t.utm_campaign),
        referrer: short(t.referrer),
        landing_page: short(t.landing_page ?? t["pagina"]),
      },
      anonymousId: typeof anonymousId === "string" ? anonymousId : null,
      remind,
      nitLastTwoDigits,
    },
  };
}

/** Event properties for a stored entry. The phone is never included. */
export function waitlistSubmittedProperties(
  waitlistId: string,
  req: WaitlistRequest,
): Record<string, unknown> {
  return {
    waitlist_id: waitlistId,
    purpose: req.remind ? "reminder" : "launch",
    ...req.firstTouch,
  };
}
