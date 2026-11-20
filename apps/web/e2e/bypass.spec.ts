import { createServer, type IncomingHttpHeaders, type Server } from "node:http";
import type { AddressInfo } from "node:net";
import { expect, test } from "@playwright/test";
import { authorizeBypass, bypassHeadersFor, fetchWithBypass } from "./bypass";

// Two local origins stand in for a protected deployment and a third party. The deployment acts as
// Vercel does: the bypass header with x-vercel-set-bypass-cookie answers a redirect that sets a cookie
// for its host, and only that cookie lets a page through.
const secret = "bypass-secret-for-tests";
const seen = {
  target: [] as IncomingHttpHeaders[],
  other: [] as IncomingHttpHeaders[],
};
let target: Server;
let other: Server;
let targetURL = "";
let otherURL = "";

function listen(server: Server, host: string): Promise<string> {
  return new Promise((resolve) =>
    server.listen(0, host, () =>
      resolve(
        `http://${host === "127.0.0.1" ? "127.0.0.1" : "localhost"}:${(server.address() as AddressInfo).port}`,
      ),
    ),
  );
}

test.beforeAll(async () => {
  other = createServer((request, response) => {
    seen.other.push(request.headers);
    response.writeHead(200, { "content-type": "text/plain" }).end("ok");
  });
  otherURL = await listen(other, "127.0.0.1");
  target = createServer((request, response) => {
    seen.target.push(request.headers);
    if (request.url === "/hop") {
      response.writeHead(302, { location: `${otherURL}/landed` }).end();
    } else if (request.url === "/same-hop") {
      response.writeHead(302, { location: "/asset.txt" }).end();
    } else if (request.url === "/asset.txt") {
      response
        .writeHead(
          request.headers["x-vercel-protection-bypass"] === secret ? 200 : 401,
        )
        .end("asset");
    } else if (
      request.headers["x-vercel-protection-bypass"] === secret &&
      request.headers["x-vercel-set-bypass-cookie"] === "true"
    ) {
      response
        .writeHead(307, {
          location: request.url ?? "/",
          "set-cookie": "_vercel_jwt=ok; Path=/; HttpOnly; SameSite=Lax",
        })
        .end();
    } else if (request.headers.cookie?.includes("_vercel_jwt=ok")) {
      response
        .writeHead(200, { "content-type": "text/html" })
        .end(
          `<img src="${otherURL}/pixel.png"><script src="${otherURL}/third-party.js"></script><link rel="stylesheet" href="/site.css">`,
        );
    } else {
      response.writeHead(401).end("protected");
    }
  });
  targetURL = await listen(target, "localhost");
});

test.afterAll(async () => {
  await Promise.all(
    [target, other].map(
      (server) => new Promise((resolve) => server.close(resolve)),
    ),
  );
});

test.beforeEach(() => {
  seen.target.length = 0;
  seen.other.length = 0;
});

test("the secret reaches the target once, and no other origin", async ({
  browser,
}) => {
  const context = await browser.newContext();
  await authorizeBypass(context.request, targetURL, secret, targetURL);
  const page = await context.newPage();

  const response = await page.goto(`${targetURL}/page`, {
    waitUntil: "networkidle",
  });

  expect(response?.status()).toBe(200);
  expect(seen.other.length).toBeGreaterThan(0);
  for (const headers of seen.other) {
    expect(headers["x-vercel-protection-bypass"]).toBeUndefined();
    expect(headers.cookie ?? "").not.toContain("_vercel_jwt");
  }
  const withSecret = seen.target.filter(
    (headers) => headers["x-vercel-protection-bypass"],
  );
  expect(withSecret).toHaveLength(1);
  await context.close();
});

test("another origin is never authorized", async ({ browser }) => {
  const context = await browser.newContext();

  await authorizeBypass(context.request, `${otherURL}/`, secret, targetURL);

  expect(seen.other).toHaveLength(0);
  expect(bypassHeadersFor(`${otherURL}/x`, secret, targetURL)).toEqual({});
  expect(bypassHeadersFor(`${targetURL}/x`, secret, targetURL)).toEqual({
    "x-vercel-protection-bypass": secret,
  });
  await context.close();
});

test("a refused bypass fails loudly", async ({ browser }) => {
  const context = await browser.newContext();

  await expect(
    authorizeBypass(context.request, targetURL, "wrong-secret", targetURL),
  ).rejects.toThrow(/bypass.*HTTP 401/);
  await context.close();
});

test("the secret never follows a redirect to another origin", async () => {
  const response = await fetchWithBypass(`${targetURL}/hop`, secret, targetURL);

  expect(await response.text()).toBe("ok");
  expect(seen.other).toHaveLength(1);
  expect(seen.other[0]["x-vercel-protection-bypass"]).toBeUndefined();
  expect(
    seen.target.filter((headers) => headers["x-vercel-protection-bypass"]),
  ).toHaveLength(1);
});

test("a redirect within the target keeps the secret", async () => {
  const response = await fetchWithBypass(
    `${targetURL}/same-hop`,
    secret,
    targetURL,
  );

  expect(response.status).toBe(200);
  expect(await response.text()).toBe("asset");
});
