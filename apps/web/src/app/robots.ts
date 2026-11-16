import type { MetadataRoute } from "next";

/** The whole site is public; analytics (/ingest) and the API are not indexed. */
export default function robots(): MetadataRoute.Robots {
  return {
    rules: { userAgent: "*", allow: "/", disallow: ["/api/", "/ingest/"] },
    sitemap: "https://sereno.finance/sitemap.xml",
  };
}
