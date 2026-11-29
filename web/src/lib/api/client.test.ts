import { describe, expect, it, vi } from "vitest";

import { ApiError, DEFAULT_API_URL, apiFetch, joinUrl, serverApiBaseUrl } from "./client";
import { getBackendHealth } from "./health";

function jsonResponse(body: unknown, status: number, contentType = "application/json") {
  return new Response(JSON.stringify(body), {
    status,
    headers: { "content-type": contentType, "x-request-id": "req-1" },
  });
}

describe("serverApiBaseUrl", () => {
  it("defaults to the local backend", () => {
    expect(serverApiBaseUrl({})).toBe(DEFAULT_API_URL);
  });

  it("strips trailing slashes", () => {
    expect(serverApiBaseUrl({ NETRA_API_URL: "https://api.netra.example/" })).toBe(
      "https://api.netra.example",
    );
  });

  it("rejects invalid or non-http URLs", () => {
    expect(() => serverApiBaseUrl({ NETRA_API_URL: "not a url" })).toThrow();
    expect(() => serverApiBaseUrl({ NETRA_API_URL: "file:///etc/passwd" })).toThrow();
  });
});

describe("joinUrl", () => {
  it("joins without duplicate slashes", () => {
    expect(joinUrl("http://h:1/", "/health/live")).toBe("http://h:1/health/live");
    expect(joinUrl("/netra-api", "health/ready")).toBe("/netra-api/health/ready");
  });
});

describe("apiFetch", () => {
  it("returns data, status and request id on success", async () => {
    const fetchImpl = vi.fn().mockResolvedValue(jsonResponse({ status: "ok" }, 200));
    const result = await apiFetch<{ status: string }>("health/live", {
      baseUrl: "http://h:1",
      fetchImpl,
    });
    expect(result).toEqual({ status: 200, data: { status: "ok" }, requestId: "req-1" });
    const [url, init] = fetchImpl.mock.calls[0];
    expect(url).toBe("http://h:1/health/live");
    expect(new Headers(init.headers).get("accept")).toBe("application/json");
  });

  it("returns accepted non-2xx statuses as data", async () => {
    const fetchImpl = vi.fn().mockResolvedValue(jsonResponse({ status: "not_ready" }, 503));
    const result = await apiFetch("health/ready", {
      baseUrl: "http://h:1",
      fetchImpl,
      acceptStatuses: [503],
    });
    expect(result.status).toBe(503);
  });

  it("throws ApiError with problem details for unexpected statuses", async () => {
    const problem = { type: "https://netra.invalid/problems/not-found", title: "Resource not found", status: 404 };
    const fetchImpl = vi.fn().mockResolvedValue(jsonResponse(problem, 404, "application/problem+json"));
    const error = await apiFetch("nope", { baseUrl: "http://h:1", fetchImpl }).catch((e) => e);
    expect(error).toBeInstanceOf(ApiError);
    expect(error.status).toBe(404);
    expect(error.problem).toEqual(problem);
    expect(error.requestId).toBe("req-1");
  });

  it("maps network failures to ApiError with status 0", async () => {
    const fetchImpl = vi.fn().mockRejectedValue(new TypeError("fetch failed"));
    const error = await apiFetch("health/live", { baseUrl: "http://h:1", fetchImpl }).catch((e) => e);
    expect(error).toBeInstanceOf(ApiError);
    expect(error.status).toBe(0);
  });
});

describe("getBackendHealth", () => {
  it("reports ready", async () => {
    const fetchImpl = vi.fn().mockResolvedValue(
      jsonResponse({ status: "ready", service: "netra-server", version: "0.1.0", checks: { database: "up" } }, 200),
    );
    expect(await getBackendHealth({ baseUrl: "http://h:1", fetchImpl })).toEqual({
      state: "ready",
      version: "0.1.0",
      database: "up",
    });
  });

  it("reports not_ready on 503", async () => {
    const fetchImpl = vi.fn().mockResolvedValue(
      jsonResponse({ status: "not_ready", service: "netra-server", version: "0.1.0", checks: { database: "down" } }, 503),
    );
    expect((await getBackendHealth({ baseUrl: "http://h:1", fetchImpl })).state).toBe("not_ready");
  });

  it("reports unreachable instead of throwing", async () => {
    const fetchImpl = vi.fn().mockRejectedValue(new TypeError("fetch failed"));
    expect((await getBackendHealth({ baseUrl: "http://h:1", fetchImpl })).state).toBe("unreachable");
  });
});
