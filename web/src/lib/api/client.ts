/**
 * Reusable client for the NETRA backend API.
 *
 * - On the server (Server Components, Route Handlers) requests go directly to
 *   `NETRA_API_URL`, read at request time.
 * - In the browser, requests go to the same-origin proxy path `/netra-api`,
 *   which `next.config.ts` rewrites to the backend. This keeps future
 *   cookie-based sessions same-origin, so no CORS is needed for the web app.
 *
 * Errors follow RFC 9457 problem details (see docs/API_SPECIFICATION.md).
 */

export const DEFAULT_API_URL = "http://127.0.0.1:8080";
export const BROWSER_API_PROXY_PATH = "/netra-api";

export interface FieldError {
  field: string;
  code: string;
  message: string;
}

export interface ProblemDetails {
  type: string;
  title: string;
  status: number;
  detail?: string;
  errors?: FieldError[];
  request_id?: string;
}

/** Header carrying the CSRF token on state-changing cookie-authenticated requests. */
export const CSRF_HEADER = "X-CSRF-Token";

export interface ApiResult<T> {
  status: number;
  data: T;
  requestId: string | null;
}

/** Raised for network failures (`status === 0`) and unexpected HTTP statuses. */
export class ApiError extends Error {
  constructor(
    message: string,
    readonly status: number,
    readonly problem: ProblemDetails | null = null,
    readonly requestId: string | null = null,
    options?: ErrorOptions,
  ) {
    super(message, options);
    this.name = "ApiError";
  }
}

/** Validate and normalise the server-side backend URL (no trailing slash). */
export function serverApiBaseUrl(
  env: Record<string, string | undefined> = process.env,
): string {
  const raw = env.NETRA_API_URL?.trim() || DEFAULT_API_URL;
  let url: URL;
  try {
    url = new URL(raw);
  } catch {
    throw new Error(`NETRA_API_URL is not a valid URL: "${raw}"`);
  }
  if (url.protocol !== "http:" && url.protocol !== "https:") {
    throw new Error(`NETRA_API_URL must use http or https: "${raw}"`);
  }
  return url.toString().replace(/\/+$/, "");
}

export function resolveApiBaseUrl(): string {
  return typeof window === "undefined" ? serverApiBaseUrl() : BROWSER_API_PROXY_PATH;
}

export function joinUrl(base: string, path: string): string {
  return `${base.replace(/\/+$/, "")}/${path.replace(/^\/+/, "")}`;
}

export interface ApiFetchOptions extends RequestInit {
  /** Non-2xx statuses that should be returned as data instead of thrown. */
  acceptStatuses?: number[];
  /** Override the base URL (mainly for tests). */
  baseUrl?: string;
  /** Override `fetch` (mainly for tests). */
  fetchImpl?: typeof fetch;
  /** CSRF token from the session; sent as `X-CSRF-Token`. */
  csrfToken?: string;
  /** JSON request body (sets `Content-Type: application/json`). */
  json?: unknown;
}

export async function apiFetch<T>(
  path: string,
  options: ApiFetchOptions = {},
): Promise<ApiResult<T>> {
  const { acceptStatuses = [], baseUrl, fetchImpl = fetch, headers, csrfToken, json, ...init } = options;
  const url = joinUrl(baseUrl ?? resolveApiBaseUrl(), path);

  const mergedHeaders = new Headers(headers);
  if (!mergedHeaders.has("Accept")) mergedHeaders.set("Accept", "application/json");
  if (csrfToken) mergedHeaders.set(CSRF_HEADER, csrfToken);
  if (json !== undefined) {
    mergedHeaders.set("Content-Type", "application/json");
    init.body = JSON.stringify(json);
  }

  let response: Response;
  try {
    response = await fetchImpl(url, { cache: "no-store", ...init, headers: mergedHeaders });
  } catch (cause) {
    throw new ApiError(`Could not reach the NETRA API at ${url}`, 0, null, null, { cause });
  }

  const requestId = response.headers.get("x-request-id");

  if (!response.ok && !acceptStatuses.includes(response.status)) {
    const problem = await readProblem(response);
    throw new ApiError(
      problem?.detail ?? problem?.title ?? `Unexpected response (HTTP ${response.status})`,
      response.status,
      problem,
      requestId,
    );
  }

  if (response.status === 204) {
    return { status: 204, data: null as T, requestId };
  }

  let data: T;
  try {
    data = (await response.json()) as T;
  } catch {
    throw new ApiError("The NETRA API returned an invalid JSON body", response.status, null, requestId);
  }
  return { status: response.status, data, requestId };
}

async function readProblem(response: Response): Promise<ProblemDetails | null> {
  const contentType = response.headers.get("content-type") ?? "";
  if (!contentType.includes("json")) return null;
  try {
    const body = (await response.json()) as Partial<ProblemDetails>;
    // Prefer the human-readable detail when the server sends one.
    return typeof body.title === "string" && typeof body.status === "number"
      ? (body as ProblemDetails)
      : null;
  } catch {
    return null;
  }
}
