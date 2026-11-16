import type { MetadataRoute } from "next";

/** Todo el sitio es público; la medición (/ingest) y la API no se indexan. */
export default function robots(): MetadataRoute.Robots {
  return {
    rules: { userAgent: "*", allow: "/", disallow: ["/api/", "/ingest/"] },
    sitemap: "https://sereno.finance/sitemap.xml",
  };
}
