import type { NextConfig } from "next";

/** Backend origin for server-side requests and the browser proxy rewrite. */
const apiUrl = (process.env.NETRA_API_URL?.trim() || "http://127.0.0.1:8080").replace(/\/+$/, "");

/**
 * Defensive headers for every page and proxied API response. The CSP restricts framing, plugins, base URLs
 * and form targets; script and style sources are left to Next.js defaults (its inline bootstrap scripts).
 */
const securityHeaders = [
  { key: "X-Content-Type-Options", value: "nosniff" },
  { key: "X-Frame-Options", value: "DENY" },
  { key: "Referrer-Policy", value: "strict-origin-when-cross-origin" },
  { key: "Permissions-Policy", value: "camera=(), microphone=(), geolocation=(), payment=()" },
  { key: "Content-Security-Policy", value: "frame-ancestors 'none'; base-uri 'self'; form-action 'self'; object-src 'none'" },
  // Browsers ignore HSTS on plain-HTTP localhost, so this only takes effect on the HTTPS deployment.
  { key: "Strict-Transport-Security", value: "max-age=31536000; includeSubDomains" },
];

const nextConfig: NextConfig = {
  // Cloud Run image (deploy/cloudrun/web.Dockerfile) uses the self-contained standalone server.
  output: process.env.NETRA_WEB_STANDALONE === "1" ? "standalone" : undefined,
  poweredByHeader: false,
  cacheComponents: true,
  partialPrefetching: true,
  turbopack: {
    rules: {
      "*.css": {
        loaders: ["@tailwindcss/turbopack"],
        as: "*.css",
      },
    },
  },
  // Browser code calls `/netra-api/*` on the web origin; Next.js forwards it to
  // the backend, so future cookie sessions stay same-origin (no CORS).
  // The destination is resolved when the server starts or the app is built.
  async rewrites() {
    return [{ source: "/netra-api/:path*", destination: `${apiUrl}/:path*` }];
  },
  async headers() {
    return [{ source: "/:path*", headers: securityHeaders }];
  },
};

export default nextConfig;
