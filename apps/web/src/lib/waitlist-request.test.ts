import { describe, expect, test } from "vitest";
import {
  parseWaitlistRequest,
  waitlistSubmittedProperties,
  type WaitlistRequest,
} from "./waitlist-request";

function ok(body: unknown): WaitlistRequest {
  const r = parseWaitlistRequest(body);
  if (!r.ok) throw new Error(`expected ok, got ${r.error}`);
  return r.value;
}

describe("parseWaitlistRequest", () => {
  test("accepts the current body", () => {
    const r = parseWaitlistRequest({
      phone: "3001234567",
      consent: true,
      firstTouch: { landing_page: "/", utm_source: "  ig " },
      anonymousId: "abc",
      remind: true,
      nitLastTwoDigits: "47",
    });
    expect(r).toEqual({
      ok: true,
      value: {
        phone: "3001234567",
        consent: true,
        anonymousId: "abc",
        remind: true,
        nitLastTwoDigits: "47",
        firstTouch: {
          utm_source: "ig",
          utm_medium: null,
          utm_campaign: null,
          referrer: null,
          landing_page: "/",
        },
      },
    });
  });

  test("accepts the legacy body", () => {
    const r = parseWaitlistRequest(
      JSON.parse(
        '{"numero":"3001234567","acepta":true,"toque":{"pagina":"/calendario-tributario-2027"},"anon":"abc","recordar":true,"nitDigitos":"47"}',
      ),
    );
    expect(r.ok && r.value).toMatchObject({
      phone: "3001234567",
      remind: true,
      nitLastTwoDigits: "47",
      firstTouch: { landing_page: "/calendario-tributario-2027" },
    });
  });

  test("rejects invalid phones and missing consent", () => {
    for (const phone of [
      "300123456",
      "2001234567",
      "30012345678",
      "300 123 4567",
    ])
      expect(parseWaitlistRequest({ phone, consent: true })).toEqual({
        ok: false,
        error: "invalid_phone",
      });
    expect(
      parseWaitlistRequest({ phone: "3001234567", consent: "yes" }),
    ).toEqual({ ok: false, error: "missing_consent" });
  });

  test("NIT digits only with a reminder and exactly two digits", () => {
    expect(
      ok({
        phone: "3001234567",
        consent: true,
        remind: false,
        nitLastTwoDigits: "47",
      }).nitLastTwoDigits,
    ).toBeNull();
    expect(
      ok({
        phone: "3001234567",
        consent: true,
        remind: true,
        nitLastTwoDigits: "4a",
      }).nitLastTwoDigits,
    ).toBeNull();
  });

  test("first-touch strings are trimmed and cut to 120 characters", () => {
    expect(
      ok({
        phone: "3001234567",
        consent: true,
        firstTouch: { referrer: "x".repeat(200) },
      }).firstTouch.referrer,
    ).toHaveLength(120);
  });
});

describe("waitlistSubmittedProperties", () => {
  test("never carries the phone", () => {
    const props = waitlistSubmittedProperties(
      "42",
      ok({
        phone: "3001234567",
        consent: true,
        remind: true,
        nitLastTwoDigits: "47",
      }),
    );
    expect(props).toMatchObject({ waitlist_id: "42", purpose: "reminder" });
    expect(JSON.stringify(props)).not.toMatch(/3001234567|47/);
  });
});
