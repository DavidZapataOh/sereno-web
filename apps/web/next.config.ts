import type { NextConfig } from "next";
import { withSentryConfig } from "@sentry/nextjs/config";

const nextConfig: NextConfig = {
  devIndicators: false,
  // PostHog is served from our own domain (/ingest) so ad blockers and third-party cookie rules do not drop events.
  skipTrailingSlashRedirect: true,
  async rewrites() {
    const host = process.env.POSTHOG_INGEST_HOST ?? "https://us.i.posthog.com";
    const assets = host
      .replace("://us.i.", "://us-assets.i.")
      .replace("://eu.i.", "://eu-assets.i.");
    return [
      // Serves tabs loaded before the endpoint rename.
      { source: "/api/avisame", destination: "/api/waitlist" },
      {
        source: "/ingest/static/:path*",
        destination: `${assets}/static/:path*`,
      },
      { source: "/ingest/array/:path*", destination: `${assets}/array/:path*` },
      { source: "/ingest/:path*", destination: `${host}/:path*` },
    ];
  },
  async redirects() {
    return [
      {
        source: "/:path*",
        has: [{ type: "host", value: "www.sereno.finance" }],
        destination: "https://sereno.finance/:path*",
        permanent: true,
      },
    ];
  },
  async headers() {
    return [
      {
        source: "/rive/:file*",
        headers: [
          {
            key: "Cache-Control",
            value: "public, max-age=31536000, immutable",
          },
        ],
      },
    ];
  },
  images: {
    formats: ["image/avif", "image/webp"],
    qualities: [75, 82],
    deviceSizes: [390, 640, 828, 1080, 1280, 1536, 1920, 2560, 3600],
  },
};

export default withSentryConfig(nextConfig, {
  org: "sereno-kx",
  project: "sereno-web",
  // A sensitive Vercel variable; without it no source maps are built or uploaded.
  authToken: process.env.SENTRY_AUTH_TOKEN,
  sourcemaps: {
    disable: !process.env.SENTRY_AUTH_TOKEN,
    deleteSourcemapsAfterUpload: true,
  },
  widenClientFileUpload: true,
  silent: !process.env.CI,
  telemetry: false,
  // Sentry receives errors only; tracing lives in OpenTelemetry.
  bundleSizeOptimizations: {
    excludeDebugStatements: true,
    excludeTracing: true,
    excludeReplayIframe: true,
    excludeReplayShadowDom: true,
    excludeReplayWorker: true,
  },
  routeManifestInjection: false,
  buildTimeInstrumentation: false,
  suppressOnRouterTransitionStartWarning: true,
});
