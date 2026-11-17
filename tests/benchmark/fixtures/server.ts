import { readFile } from "node:fs/promises";
import { createServer } from "node:http";
import type { AddressInfo } from "node:net";
import { extname, join, normalize } from "node:path";
import { fileURLToPath } from "node:url";

const ROOT = fileURLToPath(new URL(".", import.meta.url));

const TYPES: Record<string, string> = {
  ".html": "text/html; charset=utf-8",
  ".js": "text/javascript; charset=utf-8",
};

export async function startFixtureServer(): Promise<{
  origin: string;
  close(): Promise<void>;
}> {
  const server = createServer(async (req, res) => {
    const { pathname } = new URL(req.url ?? "/", "http://localhost");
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
    close: () =>
      new Promise((resolve, reject) =>
        server.close((err) => (err ? reject(err) : resolve())),
      ),
  };
}
