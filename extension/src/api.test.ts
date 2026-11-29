import { describe, expect, it, vi } from "vitest";

import { classifyFetchError, describeHealth, fetchHealth, isLoopbackUrl } from "./api";

const LOCAL = "http://127.0.0.1:8080";
const REMOTE = "https://api.netra.example";
const ready = { status: "ready", service: "netra-server", version: "0.1.0", checks: { database: "up" } };

const json = (body: unknown, status: number) =>
  new Response(JSON.stringify(body), { status, headers: { "content-type": "application/json" } });
const respond = (response: Response) => vi.fn().mockResolvedValue(response);
const reject = (error: unknown) => vi.fn().mockRejectedValue(error);

describe("fetchHealth", () => {
  it("reports a ready backend and calls /health/ready", async () => {
    const fetchImpl = respond(json(ready, 200));
    expect(await fetchHealth(`${LOCAL}/`, fetchImpl)).toEqual({
      ok: true,
      baseUrl: `${LOCAL}/`,
      ready: true,
      version: "0.1.0",
      database: "up",
    });
    expect(fetchImpl.mock.calls[0]?.[0]).toBe(`${LOCAL}/health/ready`);
  });

  it("reports backend up but database down on 503", async () => {
    const body = { ...ready, status: "not_ready", checks: { database: "down" } };
    expect(await fetchHealth(LOCAL, respond(json(body, 503)))).toMatchObject({
      ok: true,
      ready: false,
      database: "down",
    });
  });

  it("reports a refused local connection as backend_unavailable", async () => {
    const result = await fetchHealth(LOCAL, reject(new TypeError("Failed to fetch")));
    expect(result).toMatchObject({ ok: false, kind: "backend_unavailable" });
  });

  it("reports remote fetch failures as network_error", async () => {
    const result = await fetchHealth(REMOTE, reject(new TypeError("Failed to fetch")));
    expect(result).toMatchObject({ ok: false, kind: "network_error" });
  });

  it("reports timeouts", async () => {
    const result = await fetchHealth(LOCAL, reject(new DOMException("timed out", "TimeoutError")));
    expect(result).toMatchObject({ ok: false, kind: "timeout" });
  });

  it("times out a hanging request using the abort signal", async () => {
    const hang = vi.fn(
      (_url: string, init?: RequestInit) =>
        new Promise<Response>((_, rejectFn) =>
          init?.signal?.addEventListener("abort", () => rejectFn(init.signal?.reason)),
        ),
    );
    const result = await fetchHealth(LOCAL, hang as unknown as typeof fetch, 20);
    expect(result).toMatchObject({ ok: false, kind: "timeout" });
  });

  it.each([
    [401, "auth_required"],
    [403, "forbidden"],
  ])("maps HTTP %i to %s", async (status, kind) => {
    const result = await fetchHealth(LOCAL, respond(json({ title: "x", status }, status)));
    expect(result).toMatchObject({ ok: false, kind, status });
  });

  it("maps other statuses to http_error with the problem title", async () => {
    const problem = { type: "https://netra.invalid/problems/not-found", title: "Resource not found", status: 404 };
    const result = await fetchHealth(LOCAL, respond(json(problem, 404)));
    expect(result).toMatchObject({ ok: false, kind: "http_error", status: 404, detail: "Resource not found" });
  });

  it("rejects non-JSON bodies as invalid_response", async () => {
    const result = await fetchHealth(LOCAL, respond(new Response("<html>hello</html>", { status: 200 })));
    expect(result).toMatchObject({ ok: false, kind: "invalid_response" });
  });

  it("rejects JSON that is not a NETRA health response", async () => {
    const result = await fetchHealth(LOCAL, respond(json({ hello: "world" }, 200)));
    expect(result).toMatchObject({ ok: false, kind: "invalid_response" });
  });
});

describe("classifyFetchError / isLoopbackUrl", () => {
  it("treats localhost, 127.0.0.1 and [::1] as loopback", () => {
    for (const url of ["http://localhost:8080", LOCAL, "http://[::1]:8080"]) {
      expect(isLoopbackUrl(url)).toBe(true);
    }
    expect(isLoopbackUrl(REMOTE)).toBe(false);
    expect(isLoopbackUrl("garbage")).toBe(false);
  });

  it("classifies AbortError as timeout", () => {
    expect(classifyFetchError(new DOMException("aborted", "AbortError"), REMOTE)).toBe("timeout");
  });
});

describe("describeHealth", () => {
  it("gives a start command when the local backend is down", () => {
    const { tone, text } = describeHealth({ ok: false, baseUrl: LOCAL, kind: "backend_unavailable" });
    expect(tone).toBe("error");
    expect(text).toContain("cargo run -p netra-server");
    expect(text).toContain(LOCAL);
  });

  it("warns when the database is down", () => {
    const { tone, text } = describeHealth({ ok: true, baseUrl: LOCAL, ready: false, version: "0.1.0", database: "down" });
    expect(tone).toBe("warn");
    expect(text).toContain("database");
  });

  it("produces a distinct message for every error kind", () => {
    const kinds = [
      "backend_unavailable",
      "network_error",
      "timeout",
      "auth_required",
      "forbidden",
      "permission_denied",
      "invalid_response",
      "http_error",
    ] as const;
    const texts = kinds.map((kind) => describeHealth({ ok: false, baseUrl: LOCAL, kind }).text);
    expect(new Set(texts).size).toBe(kinds.length);
    for (const text of texts) expect(text).not.toContain("`");
  });
});
