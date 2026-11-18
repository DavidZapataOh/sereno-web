import type { Event } from "@sentry/nextjs";

/*
 * The same contract as the Rust services' scrubber (crates/telemetry/src/sentry.rs),
 * checked against crates/telemetry/tests/fixtures/pii-canaries.json: its rules
 * describe the algorithm, its cases are the behaviour, and the tests compare the
 * constants below with the fixture's.
 */

const FORBIDDEN_WORDS = [
  "phone",
  "email",
  "document_number",
  "amount",
  "message_text",
  "account_number",
  "e_mail",
  "account_no",
  "ip_address",
  "celular",
  "telefono",
  "correo",
  "cedula",
  "documento",
  "nit",
  "saldo",
  "monto",
  "msisdn",
  "mobile",
  "iban",
  "card_number",
  "wa_id",
];

/** Matched on the [normalized](normalized) key, at any depth. */
export const FORBIDDEN_KEY_PATTERNS = [
  `(^|[._])(${FORBIDDEN_WORDS.join("|")})(e?s)?(_?[0-9]+)?(_number|_address|_addr|_cop|_ciudadania)?$`,
  String.raw`^(user\.(email|full_name|name)|enduser\.id|client\.address|url\.query|url\.full|http\.request\.header\..*|db\.query\.parameter\..*)$`,
];
const FORBIDDEN_KEYS = FORBIDDEN_KEY_PATTERNS.map((p) => new RegExp(p));

export const PLACEHOLDERS = {
  email: "<email>",
  wamid: "<wamid>",
  ip: "<ip>",
  amount: "<amount>",
  number: "<number>",
};
const MASKS = Object.values(PLACEHOLDERS);

/** A number with this many digits is personal data. */
export const MIN_DIGITS = 6;
/** A hex token with this many digits in a row reads as an account number. */
export const ACCOUNT_DIGITS = 13;
const TRACE_IDS = ["trace_id", "span_id", "parent_span_id"];
/** Values under these keys are hashes and ids by design. */
const KEPT_VALUES_PREFIX = "sereno.";

/** Between the digit groups of a digit run, the apostrophes of `1'250.000` included. */
export const SEPARATORS = " \t .,/_+'´’()-";
const GROUP = String.raw`(?:[0-9]|\([0-9]+\))`;

/** Without lookaround, so Rust, RE2 and JavaScript read them the same way. */
export const PATTERNS = {
  email: String.raw`[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,}`,
  wamid: String.raw`wamid\.[A-Za-z0-9+/=_-]+`,
  ipv6:
    String.raw`(?:(?:[0-9A-Fa-f]{1,4}:){7}[0-9A-Fa-f]{1,4}` +
    String.raw`|(?:[0-9A-Fa-f]{1,4}:){1,6}(?::[0-9A-Fa-f]{1,4}){1,6}` +
    String.raw`|::(?:[0-9A-Fa-f]{1,4}:){0,5}[0-9A-Fa-f]{1,4})` +
    String.raw`(?:(?:\.[0-9]{1,3}){3})?` +
    String.raw`|(?:[0-9A-Fa-f]{1,4}:){1,7}:`,
  ipv4:
    String.raw`[0-9]{1,3}\.(?:[0-9]{1,2}\.[0-9]{1,3}\.[0-9]{1,3}` +
    String.raw`|[0-9]{3}\.[0-9]{1,2}\.[0-9]{1,3}` +
    String.raw`|[0-9]{3}\.[0-9]{3}\.[0-9]{1,2})`,
  safe:
    String.raw`[0-9]{4}-(?:0[1-9]|1[0-2])-(?:0[1-9]|[12][0-9]|3[01])` +
    String.raw`(?:[Tt ][0-9]{2}:[0-9]{2}:[0-9]{2}(?:\.[0-9]{1,9})?` +
    String.raw`(?:[Zz]|[+-][0-9]{2}:[0-9]{2})?)?` +
    String.raw`|[0-9a-f]{2}-[0-9a-f]{32}-[0-9a-f]{16}-[0-9a-f]{2}` +
    String.raw`|[0-9A-Fa-f]{8}-[0-9A-Fa-f]{4}-[0-9A-Fa-f]{4}-[0-9A-Fa-f]{4}-[0-9A-Fa-f]{12}`,
  hex: "[0-9A-Fa-f]{16,}",
  digit_run: `(?:(?:\\$|COP) ?)?[+-]?${GROUP}(?:[${SEPARATORS}]{0,3}${GROUP})*(?: ?COP)?`,
  thousands: "(?:^|[^0-9.,])[0-9]{1,3}(?:[.,][0-9]{3})+(?:$|[^0-9])",
};

/** In order of precedence: each kind is looked for in the text the ones before it left. */
const KINDS = ["email", "wamid", "ipv6", "ipv4", "safe", "hex"] as const;
type Kind = (typeof KINDS)[number];

const TOKENS = KINDS.map((kind) => new RegExp(PATTERNS[kind], "g"));
const EMAIL_AT = new RegExp(PATTERNS.email, "y");
const IPV6_AT = new RegExp(PATTERNS.ipv6, "y");
const DIGIT_RUN = new RegExp(PATTERNS.digit_run, "g");
const THOUSANDS = new RegExp(PATTERNS.thousands);
const ACCOUNT_RUN = new RegExp(`[0-9]{${ACCOUNT_DIGITS}}`);

const isDigit = (code: number) => code >= 48 && code <= 57;
const isUpper = (code: number) => code >= 65 && code <= 90;
const isLower = (code: number) => code >= 97 && code <= 122;
const isAlnum = (code: number) =>
  isDigit(code) || isUpper(code) || isLower(code);
const isEmailLocal = (code: number) =>
  isAlnum(code) || "._%+-".includes(String.fromCharCode(code));

/**
 * Removes personal data from a Sentry event; used as `beforeSend`.
 *
 * Drops `user` and everything in `request` except the method and the URL
 * without its query, fragment and credentials; deletes the forbidden keys from
 * tags, extra, contexts and breadcrumb data at any depth; and masks the
 * message, transaction, URL paths, exception values, breadcrumb messages and
 * every remaining value, except those under `sereno.` keys and the ids of the trace
 * context: strings through {@link mask}, numbers of six or more integer digits
 * as `<number>`.
 */
export function scrubEvent<T extends Event>(event: T): T {
  delete event.user;
  if (event.request) {
    const { method, url } = event.request;
    event.request = {
      ...(method && { method }),
      ...(url && { url: scrubUrl(url) }),
    };
  }
  if (event.message) event.message = mask(event.message);
  if (event.transaction) event.transaction = mask(event.transaction);
  if (event.logentry) {
    if (event.logentry.message) {
      event.logentry.message = mask(event.logentry.message);
    }
    if (event.logentry.params) {
      event.logentry.params = event.logentry.params.map(scrubValue);
    }
  }
  for (const exception of event.exception?.values ?? []) {
    if (exception.value) exception.value = mask(exception.value);
  }
  for (const breadcrumb of event.breadcrumbs ?? []) {
    if (breadcrumb.message) breadcrumb.message = mask(breadcrumb.message);
    if (breadcrumb.data) {
      // Fetch, XHR and navigation breadcrumbs carry the URLs they visited.
      for (const key of ["url", "from", "to"]) {
        const value = breadcrumb.data[key];
        if (typeof value === "string") breadcrumb.data[key] = scrubUrl(value);
      }
      scrubMap(breadcrumb.data);
    }
  }
  if (event.tags) scrubMap(event.tags);
  if (event.extra) scrubMap(event.extra);
  if (event.contexts) {
    for (const key of Object.keys(event.contexts)) {
      const context = event.contexts[key];
      if (isForbidden(key)) delete event.contexts[key];
      else if (key !== "trace" && context) scrubMap(context);
    }
    // Only the ids that join the event to its trace; span data may hold URLs.
    const trace = event.contexts.trace;
    for (const key of Object.keys(trace ?? {})) {
      if (!TRACE_IDS.includes(key)) delete trace![key];
    }
  }
  return event;
}

function scrubUrl(value: string): string {
  try {
    const url = new URL(value);
    url.username = "";
    url.password = "";
    url.search = "";
    url.hash = "";
    url.pathname = mask(url.pathname);
    return url.href;
  } catch {
    // A path without an origin, as in navigation breadcrumbs.
    return mask(value.replace(/[?#][\s\S]*$/, ""));
  }
}

function isForbidden(key: string): boolean {
  const normal = normalized(key);
  return FORBIDDEN_KEYS.some((pattern) => pattern.test(normal));
}

/**
 * `phoneNumber` → `phone_number`, `IPAddress` → `ip_address`,
 * `X-Forwarded-For` → `x_forwarded_for`: `_` before an uppercase letter that
 * follows a lowercase letter or digit, or that ends a run of uppercase letters
 * and starts a word, then ASCII lowercase, with `-` as `_`.
 */
export function normalized(key: string): string {
  let out = "";
  for (let i = 0; i < key.length; i++) {
    const code = key.charCodeAt(i);
    const previous = key.charCodeAt(i - 1);
    if (
      isUpper(code) &&
      (isLower(previous) ||
        isDigit(previous) ||
        (isUpper(previous) && isLower(key.charCodeAt(i + 1))))
    ) {
      out += "_";
    }
    out +=
      code === 45
        ? "_"
        : isUpper(code)
          ? String.fromCharCode(code + 32)
          : key[i];
  }
  return out;
}

function scrubMap(map: Record<string, unknown>) {
  for (const key of Object.keys(map)) {
    if (isForbidden(key)) delete map[key];
    else if (!key.startsWith(KEPT_VALUES_PREFIX))
      map[key] = scrubValue(map[key]);
  }
}

function scrubValue(value: unknown): unknown {
  if (typeof value === "string") return mask(value);
  if (typeof value === "number") {
    return Math.abs(value) >= 10 ** (MIN_DIGITS - 1)
      ? PLACEHOLDERS.number
      : value;
  }
  if (Array.isArray(value)) return value.map(scrubValue);
  if (value !== null && typeof value === "object") {
    scrubMap(value as Record<string, unknown>);
  }
  return value;
}

/**
 * Masks personal data in free text, in time linear in its length and so that
 * masking the result again changes nothing: each kind of token in turn,
 * personal ones as placeholders and safe ones as they are, then the digit runs
 * in the text between them.
 */
export function mask(text: string): string {
  const out: string[] = [];
  maskTokens(out, text, 0, text.length, 0);
  return out.join("");
}

/**
 * Appends `source[start, end)` to `out` with the tokens of `KINDS[kind]`
 * masked, and the text between them left to the later kinds and, after the
 * last, to {@link maskDigitRuns}.
 */
function maskTokens(
  out: string[],
  source: string,
  start: number,
  end: number,
  kind: number,
) {
  if (kind === KINDS.length) return maskDigitRuns(out, source, start, end);
  const text = source.slice(start, end);
  let written = start;
  let from = start;
  for (;;) {
    const found = find(kind, text, from - start);
    if (!found) break;
    const tokenStart = start + found.index;
    let tokenEnd = tokenStart + found.length;
    let replacement = replacementFor(KINDS[kind], source, tokenStart, tokenEnd);
    // An IPv6 candidate that cannot end where it does may still be an address
    // in a shorter form (`::b10` in `::b10.0.0.1::a`).
    while (replacement === null && KINDS[kind] === "ipv6") {
      IPV6_AT.lastIndex = 0;
      const shorter = IPV6_AT.exec(source.slice(tokenStart, tokenEnd - 1));
      if (!shorter) break;
      tokenEnd = tokenStart + shorter[0].length;
      replacement = replacementFor("ipv6", source, tokenStart, tokenEnd);
    }
    if (replacement === null) {
      from = tokenStart + wordLength(text, found.index, found.length);
      continue;
    }
    maskTokens(out, source, written, tokenStart, kind + 1);
    out.push(replacement);
    written = from = tokenEnd;
  }
  maskTokens(out, source, written, end, kind + 1);
}

/**
 * The next candidate of `KINDS[kind]` in `text` at or after `from`. Emails are
 * found from their `@`, so a long run of address characters without one is
 * read once instead of once per position.
 */
function find(
  kind: number,
  text: string,
  from: number,
): { index: number; length: number } | null {
  if (KINDS[kind] === "email") {
    for (
      let at = text.indexOf("@", from);
      at !== -1;
      at = text.indexOf("@", at + 1)
    ) {
      let local = at;
      while (local > from && isEmailLocal(text.charCodeAt(local - 1))) local--;
      if (local === at) continue;
      EMAIL_AT.lastIndex = local;
      const match = EMAIL_AT.exec(text);
      if (match) return { index: local, length: match[0].length };
    }
    return null;
  }
  const pattern = TOKENS[kind];
  pattern.lastIndex = from;
  const match = pattern.exec(text);
  return match && { index: match.index, length: match[0].length };
}

/**
 * What to write for the token at `source[start, end)`: a placeholder for
 * personal data, the token itself when it is safe, and `null` when it is not a
 * token there, so its digits get masked.
 */
function replacementFor(
  kind: Kind,
  source: string,
  start: number,
  end: number,
): string | null {
  const previous = source.charCodeAt(start - 1);
  const next = source.charCodeAt(end);
  const standsAlone = !isAlnum(previous) && !isAlnum(next);
  const token = source.slice(start, end);
  switch (kind) {
    case "email":
      return PLACEHOLDERS.email;
    case "wamid":
      return PLACEHOLDERS.wamid;
    case "safe":
      return standsAlone ? token : null;
    case "hex":
      return standsAlone && !ACCOUNT_RUN.test(token) ? token : null;
    case "ipv6": {
      const isAddress = token.split(":").length > 3 || /[0-9]/.test(token);
      const goesOn =
        source.startsWith("::", end) && joinsWordAfter(source, end + 2);
      return isAddress && !goesOn && !joinsWord(source, start, end)
        ? PLACEHOLDERS.ip
        : null;
    }
    case "ipv4":
      return !isDigit(previous) && !isDigit(next) ? PLACEHOLDERS.ip : null;
  }
}

/**
 * Whether `source[start, end)` is glued to a word: an ASCII letter or digit,
 * or a placeholder, which stands for the letters and digits it replaced.
 */
function joinsWord(source: string, start: number, end: number): boolean {
  return joinsWordBefore(source, start) || joinsWordAfter(source, end);
}

function joinsWordBefore(source: string, start: number): boolean {
  return (
    isAlnum(source.charCodeAt(start - 1)) ||
    MASKS.some((placeholder) => source.endsWith(placeholder, start))
  );
}

function joinsWordAfter(source: string, end: number): boolean {
  return (
    isAlnum(source.charCodeAt(end)) ||
    MASKS.some((placeholder) => source.startsWith(placeholder, end))
  );
}

/**
 * The letters and digits a rejected candidate starts with, and at least one
 * character: where the search goes on. No token of the same kind starts inside
 * that word, and what follows it may be one (`abcde:2001:db8::7`).
 */
function wordLength(text: string, index: number, candidate: number): number {
  let length = 0;
  while (length < candidate && isAlnum(text.charCodeAt(index + length))) {
    length++;
  }
  return Math.max(length, 1);
}

/**
 * Appends `source[start, end)` to `out` with its digit runs masked: with a
 * currency as `<amount>`; with {@link MIN_DIGITS} digits or a thousands group
 * as `<number>`, sign included unless it follows a letter or digit; shorter
 * runs stay. `COP` is a currency only as a whole word.
 */
function maskDigitRuns(
  out: string[],
  source: string,
  start: number,
  end: number,
) {
  const text = source.slice(start, end);
  let written = start;
  let from = start;
  for (;;) {
    DIGIT_RUN.lastIndex = from - start;
    const found = DIGIT_RUN.exec(text);
    if (!found) break;
    const match = found[0];
    let runStart = start + found.index;
    let runEnd = runStart + match.length;
    let hasCurrency = match.startsWith("$");
    if (match.startsWith("COP")) {
      if (joinsWordBefore(source, runStart)) {
        runStart += match[3] === " " ? 4 : 3;
      } else {
        hasCurrency = true;
      }
    }
    if (match.endsWith("COP")) {
      if (joinsWordAfter(source, runEnd)) {
        runEnd -= source[runEnd - 4] === " " ? 4 : 3;
      } else {
        hasCurrency = true;
      }
    }
    // A dropped `COP` may be the currency of the next run (`5 COP8`).
    from = runEnd;
    const run = source.slice(runStart, runEnd);
    let replacement: string;
    if (hasCurrency) {
      replacement = PLACEHOLDERS.amount;
    } else if (
      run.replace(/[^0-9]/g, "").length >= MIN_DIGITS ||
      THOUSANDS.test(run)
    ) {
      if (
        (run[0] === "+" || run[0] === "-") &&
        isAlnum(source.charCodeAt(runStart - 1))
      ) {
        runStart += 1;
      }
      replacement = PLACEHOLDERS.number;
    } else {
      continue;
    }
    out.push(source.slice(written, runStart), replacement);
    written = runEnd;
  }
  out.push(source.slice(written, end));
}
