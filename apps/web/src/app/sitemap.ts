import type { MetadataRoute } from "next";

/** Mapa del sitio para Google Search Console y Bing. */
export default function sitemap(): MetadataRoute.Sitemap {
  const base = "https://sereno.finance";
  const hoy = new Date();
  return [
    { url: base, lastModified: hoy, changeFrequency: "weekly", priority: 1 },
    {
      url: `${base}/medidor`,
      lastModified: hoy,
      changeFrequency: "monthly",
      priority: 0.9,
    },
    {
      url: `${base}/calendario-tributario-2027`,
      lastModified: hoy,
      changeFrequency: "weekly",
      priority: 0.9,
    },
    {
      url: `${base}/datos`,
      lastModified: hoy,
      changeFrequency: "yearly",
      priority: 0.3,
    },
  ];
}
