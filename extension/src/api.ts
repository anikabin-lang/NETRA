/**
 * Minimal NETRA API client for the extension. Requests run in the background
 * service worker, the single place that talks to the backend. Its
 * `host_permissions` let it call the API without CORS.
 *
 * Failures are classified so the popup can say what went wrong instead of
 * showing one generic message.
 */

export interface ReadyResponse {
  status: "ready" | "not_ready";
  service: string;
  version: string;
  checks: { database: "up" | "down" };
}

export type HealthErrorKind =
  /** Nothing answered at a local API URL; the backend is most likely not running. */
  | "backend_unavailable"
  /** The request failed before any HTTP response (DNS, TLS, offline, blocked). */
  | "network_error"
  /** No response within the timeout. */
  | "timeout"
  /** HTTP 401. */
  | "auth_required"
  /** HTTP 403. */
  | "forbidden"
  /** The extension lacks host permission for the configured API origin. */
  | "permission_denied"
  /** Something answered, but not with a NETRA health response. */
  | "invalid_response"
  /** Any other unexpected HTTP status. */
  | "http_error";

export type HealthResult =
  | { ok: true; baseUrl: string; ready: boolean; version: string; database: "up" | "down" }
  | { ok: false; baseUrl: string; kind: HealthErrorKind; status?: number; detail?: string };

export const HEALTH_TIMEOUT_MS = 5000;

export async function fetchHealth(
  baseUrl: string,
  fetchImpl: typeof fetch = fetch,
  timeoutMs = HEALTH_TIMEOUT_MS,
): Promise<HealthResult> {
  const url = `${baseUrl.replace(/\/+$/, "")}/health/ready`;

  let response: Response;
  try {
    response = await fetchImpl(url, {
      headers: { Accept: "application/json" },
      signal: AbortSignal.timeout(timeoutMs),
    });
  } catch (error) {
    return { ok: false, baseUrl, kind: classifyFetchError(error, baseUrl) };
  }

  const { status } = response;
  if (status === 401) return { ok: false, baseUrl, kind: "auth_required", status };
  if (status === 403) return { ok: false, baseUrl, kind: "forbidden", status };
  if (status !== 200 && status !== 503) {
    return { ok: false, baseUrl, kind: "http_error", status, detail: await problemTitle(response) };
  }

  let body: unknown;
  try {
    body = await response.json();
  } catch {
    return { ok: false, baseUrl, kind: "invalid_response", status, detail: "body is not JSON" };
  }
  if (!isReadyResponse(body)) {
    return { ok: false, baseUrl, kind: "invalid_response", status, detail: "not a NETRA health response" };
  }
  return {
    ok: true,
    baseUrl,
    ready: body.status === "ready",
    version: body.version,
    database: body.checks.database,
  };
}

/**
 * `fetch` rejects with a `TypeError` for every pre-response failure (refused
 * connection, DNS, TLS, missing permission), so the cause cannot be read from
 * the error. For a loopback URL, a refused local connection is by far the most
 * likely cause, so it is reported as "backend unavailable".
 */
export function classifyFetchError(error: unknown, baseUrl: string): HealthErrorKind {
  if (error instanceof DOMException && (error.name === "TimeoutError" || error.name === "AbortError")) {
    return "timeout";
  }
  return isLoopbackUrl(baseUrl) ? "backend_unavailable" : "network_error";
}

export function isLoopbackUrl(baseUrl: string): boolean {
  try {
    const { hostname } = new URL(baseUrl);
    return hostname === "localhost" || hostname === "127.0.0.1" || hostname === "[::1]";
  } catch {
    return false;
  }
}

function isReadyResponse(body: unknown): body is ReadyResponse {
  if (typeof body !== "object" || body === null) return false;
  const b = body as Record<string, unknown>;
  const checks = b.checks as Record<string, unknown> | undefined;
  return (
    (b.status === "ready" || b.status === "not_ready") &&
    typeof b.version === "string" &&
    typeof checks === "object" &&
    checks !== null &&
    (checks.database === "up" || checks.database === "down")
  );
}

async function problemTitle(response: Response): Promise<string | undefined> {
  try {
    const body = (await response.json()) as { title?: unknown };
    return typeof body.title === "string" ? body.title : undefined;
  } catch {
    return undefined;
  }
}

export type Tone = "ok" | "warn" | "error";

/** Human-readable popup text for a health result. */
export function describeHealth(result: HealthResult): { tone: Tone; text: string } {
  const url = result.baseUrl;
  if (result.ok) {
    return result.ready
      ? { tone: "ok", text: `Backend ready (v${result.version}, database up) at ${url}` }
      : {
          tone: "warn",
          text: `Backend is running at ${url}, but its database is unavailable. Start PostgreSQL with: docker compose up -d --wait`,
        };
  }
  const status = result.status !== undefined ? ` (HTTP ${result.status})` : "";
  switch (result.kind) {
    case "backend_unavailable":
      return {
        tone: "error",
        text: `The NETRA backend is not running at ${url}. Start it from the repository root with: cargo run -p netra-server`,
      };
    case "network_error":
      return { tone: "error", text: `Network error contacting ${url} (DNS, TLS or connectivity).` };
    case "timeout":
      return { tone: "error", text: `The NETRA API at ${url} did not respond within ${HEALTH_TIMEOUT_MS / 1000} seconds.` };
    case "auth_required":
      return { tone: "error", text: `The NETRA API requires sign-in${status}.` };
    case "forbidden":
      return { tone: "error", text: `The NETRA API refused this request${status}.` };
    case "permission_denied":
      return {
        tone: "error",
        text: `The extension is not allowed to contact ${url}. Open Settings and save the API URL again to grant access.`,
      };
    case "invalid_response":
      return {
        tone: "error",
        text: `Something answered at ${url}${status}, but it is not a NETRA API (${result.detail ?? "unexpected response"}). Check the API URL and port.`,
      };
    case "http_error":
      return {
        tone: "error",
        text: `Unexpected response from the NETRA API${status}${result.detail ? `: ${result.detail}` : ""}.`,
      };
  }
}
