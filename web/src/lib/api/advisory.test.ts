import { describe, expect, it, vi } from "vitest";

import { ApiError } from "./client";
import { humanise, requestMessageAdvisory } from "./advisory";

const BASE = { baseUrl: "http://h:1" };

describe("advisory API", () => {
  it("posts only non-empty fields with the CSRF header to the business-scoped endpoint", async () => {
    const fetchImpl = vi.fn().mockResolvedValue(
      new Response(JSON.stringify({ model_advisory: { authoritative: false } }), { status: 200, headers: { "content-type": "application/json" } }),
    );
    await requestMessageAdvisory("c".repeat(64), "b 1", { body: "Pay today", subject: " ", from_address: "a@b.example" }, { ...BASE, fetchImpl });
    const [url, init] = fetchImpl.mock.calls[0] as [string, RequestInit];
    expect(url).toBe("http://h:1/api/v1/businesses/b%201/advisory/message");
    expect(new Headers(init.headers).get("x-csrf-token")).toBe("c".repeat(64));
    expect(JSON.parse(init.body as string)).toEqual({ body: "Pay today", from_address: "a@b.example" });
  });

  it("surfaces a 503 as an error instead of inventing a result", async () => {
    const fetchImpl = vi.fn().mockResolvedValue(
      new Response(JSON.stringify({ title: "A required dependency is unavailable", status: 503 }), {
        status: 503,
        headers: { "content-type": "application/problem+json" },
      }),
    );
    await expect(requestMessageAdvisory("c".repeat(64), "b", { body: "x" }, { ...BASE, fetchImpl })).rejects.toBeInstanceOf(ApiError);
  });

  it("humanises taxonomy ids", () => {
    expect(humanise("supplier_bank_detail_change")).toBe("Supplier bank detail change");
  });
});

describe("evidence upload", () => {
  it("sends multipart form data (file + languages) with CSRF and no JSON content type", async () => {
    const { submitEvidence } = await import("./advisory");
    const fetchImpl = vi.fn().mockResolvedValue(
      new Response(JSON.stringify({ document: { status: "processed" } }), { status: 200, headers: { "content-type": "application/json" } }),
    );
    const file = new File([new Uint8Array([0x25, 0x50, 0x44, 0x46])], "invoice.pdf", { type: "application/pdf" });
    await submitEvidence("c".repeat(64), "b1", file, "en,hi", { ...BASE, fetchImpl });
    const [url, init] = fetchImpl.mock.calls[0] as [string, RequestInit];
    expect(url).toBe("http://h:1/api/v1/businesses/b1/advisory/evidence");
    expect(init.body).toBeInstanceOf(FormData);
    expect((init.body as FormData).get("languages")).toBe("en,hi");
    expect(new Headers(init.headers).get("content-type")).toBeNull();
    expect(new Headers(init.headers).get("x-csrf-token")).toBe("c".repeat(64));
  });
});
