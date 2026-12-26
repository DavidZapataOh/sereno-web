import { test as base } from "@playwright/test";
import { authorizeBypass } from "./bypass";

/** Playwright's test, with each browser context and API request context authorized on the target. */
export const test = base.extend({
  context: async ({ context, baseURL }, provide) => {
    if (baseURL) await authorizeBypass(context.request, baseURL);
    await provide(context);
  },
  request: async ({ request, baseURL }, provide) => {
    if (baseURL) await authorizeBypass(request, baseURL);
    await provide(request);
  },
});

export { expect } from "@playwright/test";
