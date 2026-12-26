import { readFileSync } from "node:fs";
import type { Event } from "@sentry/nextjs";
import { describe, expect, it } from "vitest";
import {
  ACCOUNT_DIGITS,
  FORBIDDEN_KEY_PATTERNS,
  MIN_DIGITS,
  PATTERNS,
  PLACEHOLDERS,
  SEPARATORS,
  mask,
  normalized,
  scrubEvent,
} from "./sentry-scrub";

type Fixture = {
  forbidden_key_patterns: string[];
  min_digits: number;
  account_digits: number;
  placeholders: Record<string, string>;
  separators: string;
  patterns: Record<string, string>;
  keys: { forbidden: string[]; allowed: string[] };
  canaries: string[];
  key_only_canaries: string[];
  numeric: { key: string; value: number; masked: number | string }[];
  free_text: { input: string; masked: string }[];
  unchanged: string[];
};

const fixture: Fixture = JSON.parse(
  readFileSync(
    new URL(
      "../../../../crates/telemetry/tests/fixtures/pii-canaries.json",
      import.meta.url,
    ),
    "utf8",
  ),
);

it("removes personal data from events", () => {
  const out = JSON.stringify(
    scrubEvent({
      message: "falló para 3001234567",
      user: { ip_address: "203.0.113.7", email: "ana.canary@example.com" },
      request: {
        url: "https://sereno.finance/api/waitlist?celular=3001234567",
        data: { phone: "3001234567" },
        cookies: { a: "b" },
      },
      extra: { amount: "1250000" },
      breadcrumbs: [{ message: "monto $1.250.000" }],
    }),
  );
  for (const c of [
    "3001234567",
    "ana.canary@example.com",
    "203.0.113.7",
    "1250000",
    "1.250.000",
  ])
    expect(out).not.toContain(c);
});

describe("the shared fixture", () => {
  it("holds the same constants", () => {
    expect(FORBIDDEN_KEY_PATTERNS).toEqual(fixture.forbidden_key_patterns);
    expect(MIN_DIGITS).toBe(fixture.min_digits);
    expect(ACCOUNT_DIGITS).toBe(fixture.account_digits);
    expect(SEPARATORS).toBe(fixture.separators);
    expect(PATTERNS).toEqual(fixture.patterns);
    expect(PLACEHOLDERS).toEqual(fixture.placeholders);
  });

  it("decides which keys are forbidden", () => {
    const drops = (key: string) =>
      !(key in scrubEvent({ extra: { [key]: "x" } }).extra!);
    for (const key of fixture.keys.forbidden) {
      expect(drops(key), `kept ${key} (${normalized(key)})`).toBe(true);
    }
    for (const key of fixture.keys.allowed) {
      expect(drops(key), `dropped ${key}`).toBe(false);
    }
  });

  it("leaves ids and timestamps intact", () => {
    for (const text of fixture.unchanged) expect(mask(text)).toBe(text);
  });

  it("masks free text as its cases say, and a second run changes nothing", () => {
    for (const { input, masked } of fixture.free_text) {
      expect(mask(input), input).toBe(masked);
      expect(mask(masked), `second run over ${input}`).toBe(masked);
    }
  });

  it("masks every canary in free text", () => {
    for (const canary of fixture.canaries) {
      const text = mask(`dato ${canary} fin`);
      expect(text, `leaked ${canary}`).not.toContain(canary);
    }
  });

  it("drops every canary under a forbidden key, in every part of the event", () => {
    const canaries = [...fixture.canaries, ...fixture.key_only_canaries];
    // Every key holds a value and every canary sits under some key.
    const keys = fixture.keys.forbidden;
    const values: Record<string, string[]> = {};
    for (let j = 0; j < Math.max(keys.length, canaries.length); j++) {
      (values[keys[j % keys.length]] ??= []).push(
        canaries[j % canaries.length],
      );
    }
    const nested = { nested: [{ ...values }], ...values };
    const json = JSON.stringify(
      scrubEvent({
        tags: Object.fromEntries(
          Object.entries(values).map(([key, value]) => [key, value.join(" ")]),
        ),
        extra: structuredClone(nested),
        contexts: {
          form: structuredClone(nested),
          ...Object.fromEntries(
            Object.entries(values).map(([key, value]) => [key, { value }]),
          ),
        },
        breadcrumbs: [{ data: structuredClone(nested) }],
        logentry: { message: "x", params: [structuredClone(nested)] },
      }),
    );
    for (const canary of canaries) expect(json).not.toContain(canary);
  });

  it("masks long numbers outside sereno. keys", () => {
    for (const { key, value, masked } of fixture.numeric) {
      expect(scrubEvent({ extra: { [key]: value } }).extra![key], key).toBe(
        masked,
      );
    }
  });
});

describe("scrubEvent", () => {
  it("keeps the request method and the URL without query, fragment or credentials", () => {
    const event = scrubEvent({
      request: {
        method: "POST",
        url: "https://ana:secreto@sereno.finance/usuarios/3001234567/x?celular=3001234567#ana",
        headers: { "User-Agent": "x", Referer: "https://sereno.finance/?a=1" },
        query_string: "celular=3001234567",
        env: { REMOTE_ADDR: "203.0.113.7" },
      },
    });
    expect(event.request).toEqual({
      method: "POST",
      url: "https://sereno.finance/usuarios/%3Cnumber%3E/x",
    });
  });

  it("strips queries from breadcrumb URLs", () => {
    const [fetch, navigation] = scrubEvent({
      breadcrumbs: [
        {
          category: "fetch",
          data: {
            url: "/api/waitlist?nombre=Ana",
            "url.query": "nombre=Ana",
            status_code: 500,
          },
        },
        {
          category: "navigation",
          data: { from: "/?utm_source=x&nombre=Ana", to: "/medidor#Ana" },
        },
      ],
    }).breadcrumbs!;
    expect(fetch.data).toEqual({ url: "/api/waitlist", status_code: 500 });
    expect(navigation.data).toEqual({ from: "/", to: "/medidor" });
  });

  it("keeps the trace context, sereno. values and what is not personal data", () => {
    const trace = {
      trace_id: "4bf92f3577b34da6a3ce929d1234567a",
      span_id: "00f067aa0ba902b7",
    };
    const event = scrubEvent({
      contexts: { trace: { ...trace } },
      tags: { "sereno.user_hash": "1234567890123456", route: "/api/waitlist" },
      extra: { "sereno.document_id": 9876543210, attempts: 3 },
      exception: { values: [{ type: "TypeError", value: "fetch failed" }] },
    });
    expect(event.contexts!.trace).toEqual(trace);
    expect(event.tags).toEqual({
      "sereno.user_hash": "1234567890123456",
      route: "/api/waitlist",
    });
    expect(event.extra).toEqual({
      "sereno.document_id": 9876543210,
      attempts: 3,
    });
    expect(event.exception!.values![0].value).toBe("fetch failed");
  });

  it("masks the message, logentry, transaction and exception values", () => {
    const event = scrubEvent({
      message: "correo ana.canary@example.com",
      logentry: { message: "tel %s", params: ["3001234567", 125000000] },
      transaction: "GET /v1/users/3001234567",
      exception: { values: [{ value: "IP 203.0.113.7 rechazada" }] },
    });
    expect(event.message).toBe("correo <email>");
    expect(event.logentry).toEqual({
      message: "tel %s",
      params: ["<number>", "<number>"],
    });
    expect(event.transaction).toBe("GET /v1/users/<number>");
    expect(event.exception!.values![0].value).toBe("IP <ip> rechazada");
  });

  it("keeps only the ids of the trace context", () => {
    const ids = {
      trace_id: "4bf92f3577b34da6a3ce929d1234567a",
      span_id: "00f067aa0ba902b7",
      parent_span_id: "b7ad6b7169203331",
    };
    const event = scrubEvent({
      contexts: {
        trace: {
          ...ids,
          op: "http.server",
          data: { "url.full": "https://sereno.finance/?celular=3001234567" },
          origin: "auto",
        },
      },
    });
    expect(event.contexts!.trace).toEqual(ids);
  });

  it("drops the user", () => {
    const event: Event = { user: { id: "1", ip_address: "{{auto}}" } };
    expect(scrubEvent(event)).not.toHaveProperty("user");
  });
});

/** xorshift32: deterministic values without a random-number dependency. */
class Random {
  constructor(private state: number) {}

  below(n: number): number {
    this.state ^= this.state << 13;
    this.state ^= this.state >>> 17;
    this.state ^= this.state << 5;
    return (this.state >>> 0) % n;
  }

  hex(length: number): string {
    return Array.from({ length }, () => this.below(16).toString(16)).join("");
  }

  digits(length: number): string {
    return Array.from({ length }, () => this.below(10)).join("");
  }

  pick<T>(options: readonly T[]): T {
    return options[this.below(options.length)];
  }
}

describe("mask", () => {
  it("finds an address after an @ that starts none", () => {
    expect(mask("de @ y @@ a ana.canary@example.com o b@c")).toBe(
      "de @ y @@ a <email> o b@c",
    );
  });

  // The one documented exception: a hex id with 13 or more digits in a row is
  // masked like the account number it could be.
  it("never masks random ids and timestamps", () => {
    const readsAsAccount = (id: string) => /[0-9]{13}/.test(id);
    const random = new Random(0x5eed5e7e);
    let maskedIds = 0;
    // One assertion for all: an expect() per text takes seconds.
    const wrong: string[] = [];
    for (let i = 0; i < 2_000; i++) {
      const uuid = `${random.hex(8)}-${random.hex(4)}-${random.hex(4)}-${random.hex(4)}-${random.hex(12)}`;
      const fraction = random.below(10);
      const pad = (n: number) => String(n).padStart(2, "0");
      const timestamp =
        `2026-${pad(1 + random.below(12))}-${pad(1 + random.below(28))}` +
        `${random.pick(["T", "t", " "])}${pad(random.below(24))}:${pad(random.below(60))}:${pad(random.below(60))}` +
        `${fraction ? "." : ""}${random.digits(fraction)}` +
        random.pick(["Z", "z", "-05:00", "+00:00", "+05:30", ""]);
      const ids: [boolean, string][] = [
        ...[
          random.hex(32),
          random.hex(64),
          random.hex(16),
          random.hex(16).toUpperCase(),
          random.hex(64).toUpperCase(),
        ].map((id): [boolean, string] => [readsAsAccount(id), id]),
        ...[
          uuid.toUpperCase(),
          uuid,
          `00-${random.hex(32)}-${random.hex(16)}-01`,
          timestamp,
        ].map((id): [boolean, string] => [false, id]),
      ];
      for (const [isMasked, id] of ids) {
        if (isMasked) maskedIds++;
        for (const text of [
          id,
          `documento ${id} no encontrado`,
          `/v1/${id}/x`,
          `x_${id}`,
          `tp:${id}`,
          `user-${id}`,
          `id=${id},`,
          `(${id}).`,
        ]) {
          if ((mask(text) !== text) !== isMasked) wrong.push(text);
        }
      }
    }
    expect(wrong).toEqual([]);
    expect(maskedIds).toBeLessThan(500);
  });

  // Colombian numbers in every written shape, glued to labels, separators and
  // punctuation: no digit may survive.
  it("never lets a generated personal number through", () => {
    const grouped = (digits: string) => {
      const head = digits.length % 3;
      const groups = [digits.slice(0, head)].filter(Boolean);
      for (let i = head; i < digits.length; i += 3) {
        groups.push(digits.slice(i, i + 3));
      }
      return groups.join(".");
    };
    const random = new Random(0x0c010b1a);
    for (let i = 0; i < 10_000; i++) {
      const mobile = `3${random.digits(9)}`;
      const [a, b, c] = [
        mobile.slice(0, 3),
        mobile.slice(3, 6),
        mobile.slice(6),
      ];
      const id = `${1 + random.below(9)}${random.digits(5 + random.below(5))}`;
      const group = grouped(id);
      const check = random.below(10);
      const card = random.digits(16);
      const shape = random.pick([
        mobile,
        `${a} ${b} ${c}`,
        `${a}-${b}-${c}`,
        `(${a}) ${b}-${c}`,
        `+57 (${a}) ${b}-${c}`,
        `+57-${a}-${b}-${c}`,
        `+57 ${mobile}`,
        `${a} ${b}-${c}`,
        `${a}-${b}${c}`,
        `${mobile}-${mobile}`,
        `${mobile}ext`,
        id,
        `-${id}`,
        `${id}-${check}`,
        group,
        `${group}-${check}`,
        `$${group}`,
        `$-${group}`,
        `COP ${group.replaceAll(".", ",")}`,
        `${card.slice(0, 4)}-${card.slice(4, 8)}-${card.slice(8, 12)}-${card.slice(12)}`,
        card,
        `${card.slice(0, 3)}-${card.slice(3, 9)}-${card.slice(9, 11)}`,
        `CC${id}`,
        `cc.${id}`,
        `NIT${id}`,
        `ref-${id}`,
        `CEL${mobile}`,
        `tel${mobile}`,
        `Cuenta${id}`,
        `Cédula${id}`,
        `${a}-${b}-${c.slice(0, 2)}-${c.slice(2)}`,
        `${a}_${b}_${c}`,
        `${a}.${b}.${c}`,
        `${a}/${b}/${c}`,
        `${a} - ${b} - ${c}`,
        `+57(${a})${b}${c}`,
        `(${a})${b}${c}`,
        `${card.slice(0, 4)}-${card.slice(4, 10)}-${card.slice(10, 15)}`,
        `${id}abc`,
        `${id}A`,
        `${id}COP`,
        `c.c.${id}`,
      ]);
      const before = random.pick([
        "llamar al ",
        "cédula: ",
        "cuenta=",
        "(",
        "monto/",
        "x\n",
        "",
        "tel:",
        "x:",
        "x.",
        "x_",
        "x-",
        "user_",
        "doc:",
        "x--",
        "x_-",
        "x.-",
        "ñ",
      ]);
      const after = random.pick([
        "",
        " gracias",
        ".",
        ",",
        ";",
        ")",
        ":",
        "/x",
        "_x",
        "-x",
      ]);
      const text = `${before}${shape}${after}`;
      expect(mask(text), text).not.toMatch(/[0-9]/);
    }
  });

  // A second run over punctuation and digit soup, with tokens, currencies and
  // placeholders thrown in, changes nothing.
  it("is idempotent on pathological text", () => {
    const alphabet =
      "01234567890123456789012345678901234567890123456789-.:;, ()+abcdefABCDEF$@#/=_'\tZg";
    const pieces = [
      "COP",
      "10.0.0.1",
      "::",
      "2001:db8::7",
      "0123456789abcdef0",
      "12345678901234567",
      "123e4567-e89b-12d3-a456-426614174000",
      "2026-11-18",
      "T15:04:05",
      "a@b.co",
      "wamid.",
      "1.250.000",
      "3001234567",
      "<number>",
      "<ip>",
      " ",
    ];
    const random = new Random(0x9a7b01c0);
    // One assertion for all: an expect() per text takes seconds.
    const changed: string[] = [];
    for (let i = 0; i < 50_000; i++) {
      let text = "";
      const rate = 2 + random.below(9);
      for (let j = 0, n = random.below(41); j <= n; j++) {
        text +=
          random.below(rate) === 0
            ? random.pick(pieces)
            : alphabet[random.below(alphabet.length)];
      }
      const once = mask(text);
      if (mask(once) !== once) changed.push(text);
    }
    expect(changed).toEqual([]);
  });

  // Candidates packed into long runs, one long rejected hex token and long
  // runs of address characters: eight times the text must not take anywhere
  // near 64 times as long.
  // CI builds the site beside the tests, which can slow one measurement down;
  // text masked in quadratic time takes 64 times as long in every attempt.
  it(
    "takes time linear in the text length",
    { retry: 3, timeout: 30_000 },
    () => {
      const fastest = (text: string) => {
        let best = Infinity;
        for (let run = 0; run < 3; run++) {
          const started = performance.now();
          mask(text);
          best = Math.min(best, performance.now() - started);
        }
        return best;
      };
      const growsWithLength = (
        name: string,
        text: (length: number) => string,
      ) => {
        const short = fastest(text(40_000));
        const long = fastest(text(320_000));
        expect(long, `${name}: ${short} ms -> ${long} ms`).toBeLessThan(
          short * 24,
        );
      };
      for (const unit of [
        "1.2.3.4-",
        "wamid.",
        "a@b-",
        "a::1b ",
        "1:",
        "0123456789abcdefg ",
        "2026-11-18x",
        "1-",
        "::b1.0.0.1::a",
        "5COPCOP",
        "a.b_c",
        "(1(",
      ]) {
        growsWithLength(unit, (length) =>
          unit.repeat(Math.floor(length / unit.length)),
        );
      }
      growsWithLength(
        "rejected hex token",
        (length) => `${"0123456789abcdef".repeat(length / 16)}g`,
      );
    },
  );
});
