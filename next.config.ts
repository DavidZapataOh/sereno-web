import type { NextConfig } from "next";

const nextConfig: NextConfig = {
  devIndicators: false,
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
        headers: [{ key: "Cache-Control", value: "public, max-age=31536000, immutable" }],
      },
    ];
  },
  images: {
    formats: ["image/avif", "image/webp"],
    qualities: [75, 82],
    deviceSizes: [390, 640, 828, 1080, 1280, 1536, 1920, 2560, 3600],
  },
};

export default nextConfig;
