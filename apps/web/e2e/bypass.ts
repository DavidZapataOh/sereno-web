import type { APIRequestContext } from "@playwright/test";

/**
 * Protection Bypass for Automation, sent only to the deployment under test. The secret goes once, in a
 * request of the test's own context, with `x-vercel-set-bypass-cookie`, so Vercel answers with a cookie
 * for that host alone; pages then load as a visitor's would, and no other origin ever sees the secret.
 * https://vercel.com/docs/deployment-protection/methods-to-bypass-deployment-protection/protection-bypass-automation
 */
export const bypassSecret = process.env.VERCEL_AUTOMATION_BYPASS_SECRET;
export const targetURL = process.env.BASE_URL ?? "http://localhost:3000";

/** The bypass header for a request to `url`: present only for the target's origin. */
export function bypassHeadersFor(
  url: string | URL,
  secret = bypassSecret,
  target = targetURL,
): Record<string, string> {
  return secret && new URL(url).origin === new URL(target).origin
    ? { "x-vercel-protection-bypass": secret }
    : {};
}

/**
 * Sets the bypass cookie in `request`'s cookie jar (a browser context's `request` shares the context's
 * cookies) when `url` is on the target's origin; elsewhere it does nothing.
 */
export async function authorizeBypass(
  request: APIRequestContext,
  url: string | URL,
  secret = bypassSecret,
  target = targetURL,
): Promise<void> {
  const headers = bypassHeadersFor(url, secret, target);
  if (!headers["x-vercel-protection-bypass"]) return;
  const origin = new URL(url).origin;
  const response = await request.get(`${origin}/`, {
    headers: { ...headers, "x-vercel-set-bypass-cookie": "true" },
    // Vercel answers with a redirect that sets the cookie; following it would resend the secret.
    maxRedirects: 0,
  });
  if (response.status() >= 400)
    throw new Error(
      `the deployment at ${origin} refused the bypass: HTTP ${response.status()}`,
    );
}

/**
 * `fetch`, with the bypass header only on hops to the target's origin: redirects are followed by hand,
 * so a redirect to another origin never carries the secret.
 */
export async function fetchWithBypass(
  url: string | URL,
  secret = bypassSecret,
  target = targetURL,
): Promise<Response> {
  let next = new URL(url);
  for (let hop = 0; hop < 10; hop++) {
    const response = await fetch(next, {
      headers: bypassHeadersFor(next, secret, target),
      redirect: "manual",
    });
    const location = response.headers.get("location");
    if (response.status < 300 || response.status >= 400 || !location)
      return response;
    next = new URL(location, next);
  }
  throw new Error(`too many redirects from ${url}`);
}
