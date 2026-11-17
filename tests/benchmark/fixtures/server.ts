import { readFile } from "node:fs/promises";
import { createServer, type IncomingHttpHeaders } from "node:http";
import type { AddressInfo } from "node:net";
import { extname, join, normalize } from "node:path";
import { fileURLToPath } from "node:url";

const ROOT = fileURLToPath(new URL(".", import.meta.url));

const TYPES: Record<string, string> = {
  ".html": "text/html; charset=utf-8",
  ".js": "text/javascript; charset=utf-8",
};

const BYPASS_COOKIE = "_vercel_jwt=bypass";

export type RecordedRequest = { url: string; headers: IncomingHttpHeaders };

/** `index` is the path served at `/`; every request is kept in `requests`. */
export async function startFixtureServer({
  bypassSecret,
  index,
}: { bypassSecret?: string; index?: string } = {}): Promise<{
  origin: string;
  requests: RecordedRequest[];
  close(): Promise<void>;
}> {
  const requests: RecordedRequest[] = [];
  const server = createServer(async (req, res) => {
    requests.push({ url: req.url ?? "/", headers: req.headers });
    const requestUrl = new URL(req.url ?? "/", "http://localhost");
    let { pathname } = requestUrl;
    if (pathname === "/" && index) pathname = index;
    if (pathname.startsWith("/protected/")) {
      // Mirrors Vercel's Protection Bypass for Automation: the header plus
      // x-vercel-set-bypass-cookie answers with a redirect that sets the cookie.
      const hasCookie = (req.headers.cookie ?? "").includes(BYPASS_COOKIE);
      const authorized =
        bypassSecret !== undefined &&
        req.headers["x-vercel-protection-bypass"] === bypassSecret;
      if (!hasCookie && !authorized) {
        res.writeHead(401, { "content-type": "text/plain; charset=utf-8" });
        res.end("Unauthorized");
        return;
      }
      if (!hasCookie && req.headers["x-vercel-set-bypass-cookie"] === "true") {
        res.writeHead(307, {
          location: req.url,
          "set-cookie": `${BYPASS_COOKIE}; Path=/; HttpOnly; SameSite=Lax`,
        });
        res.end();
        return;
      }
      pathname = pathname.slice("/protected".length);
    }
    if (pathname === "/redirect") {
      res.writeHead(307, {
        location: requestUrl.searchParams.get("to") ?? "/",
      });
      res.end();
      return;
    }
    if (pathname === "/401") {
      res.writeHead(401, { "content-type": "text/plain; charset=utf-8" });
      res.end("Unauthorized");
      return;
    }
    if (pathname === "/ping") {
      res.writeHead(204).end();
      return;
    }
    if (pathname === "/late-challenge.html") {
      const seen = /(?:^|;\s*)seen=1(?:;|$)/.test(req.headers.cookie ?? "");
      const body = await readFile(
        join(ROOT, seen ? "challenge.html" : "light.html"),
      );
      res.writeHead(200, {
        "content-type": TYPES[".html"],
        "content-length": body.length,
        "set-cookie": "seen=1; Path=/",
      });
      res.end(body);
      return;
    }
    const type = TYPES[extname(pathname)];
    const file = normalize(join(ROOT, pathname));
    if (!type || !file.startsWith(ROOT)) {
      res.writeHead(404).end();
      return;
    }
    try {
      const body = await readFile(file);
      res.writeHead(200, {
        "content-type": type,
        "content-length": body.length,
      });
      res.end(body);
    } catch {
      res.writeHead(404).end();
    }
  });

  await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
  const { port } = server.address() as AddressInfo;
  return {
    origin: `http://127.0.0.1:${port}`,
    requests,
    close: () =>
      new Promise((resolve, reject) =>
        server.close((err) => (err ? reject(err) : resolve())),
      ),
  };
}
