import { expect, it } from "vitest";
import { sentryOptions } from "./sentry-options";
import { scrubEvent } from "./sentry-scrub";

const DSN = "https://0123456789abcdef0123456789abcdef@o1.ingest.us.sentry.io/3";

it("leaves Sentry off without a DSN", () => {
  expect(sentryOptions(undefined, "production")).toBeNull();
  expect(sentryOptions("", "production")).toBeNull();
});

it("names the environments as the services do", () => {
  expect(sentryOptions(DSN, "production")?.environment).toBe("prod");
  expect(sentryOptions(DSN, "preview")?.environment).toBe("staging");
  expect(sentryOptions(DSN, "development")?.environment).toBe("local");
  expect(sentryOptions(DSN, undefined)?.environment).toBe("local");
});

it("reports scrubbed errors only, without collected personal data", () => {
  const options = sentryOptions(DSN, "production")!;
  expect(options.beforeSend).toBe(scrubEvent);
  expect(options).not.toHaveProperty("tracesSampleRate");
  expect(options).not.toHaveProperty("tracesSampler");
  expect(options.dataCollection).toMatchObject({
    userInfo: false,
    cookies: false,
    httpHeaders: false,
    httpBodies: [],
    urlQueryParams: false,
    stackFrameVariables: false,
  });
});
