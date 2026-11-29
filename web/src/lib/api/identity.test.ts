import { describe, expect, it, vi } from "vitest";

import { ApiError } from "./client";
import {
  createInvitation,
  errorMessage,
  fieldErrors,
  getSession,
  login,
  logout,
  register,
} from "./identity";

const BASE = { baseUrl: "http://h:1" };
const session = {
  user: { id: "u1", name: "Priya", email: "priya@kaveri.example", account_status: "active" },
  memberships: [],
  csrf_token: "c".repeat(64),
  session_expires_at: "2026-11-29T00:00:00Z",
};

function respond(body: unknown, status: number, contentType = "application/json") {
  return vi.fn().mockResolvedValue(
    new Response(body === null ? null : JSON.stringify(body), { status, headers: { "content-type": contentType } }),
  );
}

function sent(fetchImpl: ReturnType<typeof vi.fn>) {
  const [url, init] = fetchImpl.mock.calls[0] as [string, RequestInit];
  return { url, init, headers: new Headers(init.headers), body: init.body ? JSON.parse(init.body as string) : null };
}

describe("identity API", () => {
  it("register posts JSON and returns the session", async () => {
    const fetchImpl = respond(session, 201);
    const result = await register(
      { name: "Priya", email: "priya@kaveri.example", password: "correct horse battery" },
      { ...BASE, fetchImpl },
    );
    expect(result.csrf_token).toBe(session.csrf_token);
    const req = sent(fetchImpl);
    expect(req.url).toBe("http://h:1/api/v1/auth/register");
    expect(req.init.method).toBe("POST");
    expect(req.headers.get("content-type")).toBe("application/json");
    expect(req.body).toEqual({ name: "Priya", email: "priya@kaveri.example", password: "correct horse battery" });
  });

  it("login failure surfaces the server's generic message", async () => {
    const fetchImpl = respond(
      { type: "x", title: "Authentication required", status: 401, detail: "Invalid email or password." },
      401,
      "application/problem+json",
    );
    const error = await login("a@b.example", "wrong", { ...BASE, fetchImpl }).catch((e) => e);
    expect(error).toBeInstanceOf(ApiError);
    expect(errorMessage(error)).toBe("Invalid email or password.");
  });

  it("getSession returns null when signed out", async () => {
    const fetchImpl = respond({ type: "x", title: "Authentication required", status: 401 }, 401, "application/problem+json");
    expect(await getSession({ ...BASE, fetchImpl })).toBeNull();
  });

  it("getSession rethrows other failures", async () => {
    const fetchImpl = vi.fn().mockRejectedValue(new TypeError("fetch failed"));
    await expect(getSession({ ...BASE, fetchImpl })).rejects.toBeInstanceOf(ApiError);
  });

  it("logout sends the CSRF token and accepts 204", async () => {
    const fetchImpl = respond(null, 204);
    await logout("csrf-123", { ...BASE, fetchImpl });
    const req = sent(fetchImpl);
    expect(req.url).toBe("http://h:1/api/v1/auth/logout");
    expect(req.headers.get("x-csrf-token")).toBe("csrf-123");
  });

  it("createInvitation targets the business, sends CSRF and JSON", async () => {
    const fetchImpl = respond({ invitation: { id: "i1", email: "x@y.example", role: "admin" } }, 201);
    await createInvitation("csrf-9", "b/1", "x@y.example", "admin", { ...BASE, fetchImpl });
    const req = sent(fetchImpl);
    expect(req.url).toBe("http://h:1/api/v1/businesses/b%2F1/invitations");
    expect(req.headers.get("x-csrf-token")).toBe("csrf-9");
    expect(req.body).toEqual({ email: "x@y.example", role: "admin" });
  });

  it("maps field errors and friendly messages", async () => {
    const fetchImpl = respond(
      {
        type: "x",
        title: "Validation failed",
        status: 422,
        detail: "One or more fields are invalid.",
        errors: [{ field: "email", code: "invalid_format", message: "Enter a valid email address." }],
      },
      422,
      "application/problem+json",
    );
    const error = await register({ name: "a", email: "bad", password: "x" }, { ...BASE, fetchImpl }).catch((e) => e);
    expect(fieldErrors(error)).toEqual({ email: "Enter a valid email address." });
    expect(errorMessage(new ApiError("x", 0))).toMatch(/backend/);
    expect(errorMessage(new ApiError("x", 429))).toMatch(/Too many/);
    expect(errorMessage(new Error("boom"))).toMatch(/Something went wrong/);
  });
});
