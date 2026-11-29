import { ApiError, apiFetch, type ApiFetchOptions } from "./client";

/** `GET /health/live` response (docs/API_SPECIFICATION.md). */
export interface LiveResponse {
  status: "ok";
  service: string;
  version: string;
}

/** `GET /health/ready` response, returned with HTTP 200 or 503. */
export interface ReadyResponse {
  status: "ready" | "not_ready";
  service: string;
  version: string;
  checks: { database: "up" | "down" };
}

export type BackendHealth =
  | { state: "ready" | "not_ready"; version: string; database: "up" | "down" }
  | { state: "unreachable"; message: string };

/** Summarise backend readiness for display. Never throws. */
export async function getBackendHealth(
  options: Pick<ApiFetchOptions, "baseUrl" | "fetchImpl"> = {},
): Promise<BackendHealth> {
  try {
    const { data } = await apiFetch<ReadyResponse>("health/ready", {
      ...options,
      acceptStatuses: [503],
    });
    return { state: data.status, version: data.version, database: data.checks.database };
  } catch (error) {
    return {
      state: "unreachable",
      message: error instanceof ApiError ? error.message : "Unexpected error contacting the API",
    };
  }
}
