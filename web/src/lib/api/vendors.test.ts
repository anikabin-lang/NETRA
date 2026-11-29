import { describe, expect, it, vi } from "vitest";

import { submitEvidence } from "./advisory";
import {
  approveChangeRequest,
  createChangeRequest,
  createVendor,
  formatPaise,
  label,
  listVendors,
  parseRupeesToPaise,
  verifyChangeRequest,
} from "./vendors";

const BASE = { baseUrl: "http://h:1" };
const CSRF = "c".repeat(64);
const ok = (body: unknown) =>
  vi.fn().mockImplementation(async () => new Response(JSON.stringify(body), { status: 200, headers: { "content-type": "application/json" } }));

describe("money formatting (integer paise, no floating point)", () => {
  it("formats with Indian digit grouping", () => {
    expect(formatPaise(24_500_050)).toBe("₹2,45,000.50");
    expect(formatPaise(99)).toBe("₹0.99");
    expect(formatPaise(1_000_000_000)).toBe("₹1,00,00,000.00");
    expect(formatPaise(12_345, "USD")).toBe("USD 123.45");
    expect(formatPaise(0.5)).toBe("—");
  });

  it("parses rupee input to paise exactly", () => {
    expect(parseRupeesToPaise("2,45,000.50")).toBe(24_500_050);
    expect(parseRupeesToPaise("₹ 12500")).toBe(1_250_000);
    expect(parseRupeesToPaise("0.1")).toBe(10);
    expect(parseRupeesToPaise("1.005")).toBeNull();
    expect(parseRupeesToPaise("-5")).toBeNull();
    expect(parseRupeesToPaise("0")).toBeNull();
    expect(parseRupeesToPaise("abc")).toBeNull();
  });
});

describe("vendor API", () => {
  it("lists vendors with only the filters that are set", async () => {
    const fetchImpl = ok({ vendors: [], total: 0, limit: 50, offset: 0 });
    await listVendors("b1", { q: "acme steel", status: "", verification: "needs_verification" }, { ...BASE, fetchImpl });
    const [url] = fetchImpl.mock.calls[0] as [string];
    expect(url).toBe("http://h:1/api/v1/businesses/b1/vendors?q=acme+steel&verification=needs_verification");
  });

  it("creates vendors with CSRF and without empty fields", async () => {
    const fetchImpl = ok({ id: "v1" });
    await createVendor(CSRF, "b1", { legal_name: "Acme Steel Pvt Ltd", gstin: "", vendor_code: "SUP-1" }, { ...BASE, fetchImpl });
    const [, init] = fetchImpl.mock.calls[0] as [string, RequestInit];
    expect(new Headers(init.headers).get("x-csrf-token")).toBe(CSRF);
    expect(JSON.parse(init.body as string)).toEqual({ legal_name: "Acme Steel Pvt Ltd", vendor_code: "SUP-1" });
  });

  it("sends the account number only in the change request body, to the vendor-scoped endpoint", async () => {
    const fetchImpl = ok({ id: "r1" });
    await createChangeRequest(
      CSRF,
      "b1",
      "v 1",
      { change_type: "add_payment_method", method_type: "bank_account", beneficiary_name: "Acme", ifsc: "TEST0123456", account_number: "111122223333", reason: "letter", request_channel: "email", upi_id: "" },
      { ...BASE, fetchImpl },
    );
    const [url, init] = fetchImpl.mock.calls[0] as [string, RequestInit];
    expect(url).toBe("http://h:1/api/v1/businesses/b1/vendors/v%201/payment-change-requests");
    expect(url).not.toContain("111122223333");
    const body = JSON.parse(init.body as string);
    expect(body.account_number).toBe("111122223333");
    expect(body).not.toHaveProperty("upi_id");
  });

  it("verification and approval carry the optimistic-concurrency version", async () => {
    const fetchImpl = ok({});
    await verifyChangeRequest(CSRF, "b1", "r1", { method: "callback_known_number", trusted_contact_id: "c1", confirmed_account_number: "1", row_version: 1 }, { ...BASE, fetchImpl });
    await approveChangeRequest(CSRF, "b1", "r1", { row_version: 2 }, { ...BASE, fetchImpl });
    const urls = fetchImpl.mock.calls.map((c) => c[0]);
    expect(urls).toEqual([
      "http://h:1/api/v1/businesses/b1/payment-change-requests/r1/verify",
      "http://h:1/api/v1/businesses/b1/payment-change-requests/r1/approve",
    ]);
    expect(JSON.parse((fetchImpl.mock.calls[1][1] as RequestInit).body as string)).toEqual({ row_version: 2 });
  });

  it("evidence upload includes the claimed vendor only when chosen", async () => {
    const fetchImpl = ok({});
    const file = new File([new Uint8Array([37, 80, 68, 70])], "invoice.pdf");
    await submitEvidence(CSRF, "b1", file, "en", { ...BASE, fetchImpl }, "v1");
    expect(((fetchImpl.mock.calls[0][1] as RequestInit).body as FormData).get("vendor_id")).toBe("v1");
    await submitEvidence(CSRF, "b1", file, "en", { ...BASE, fetchImpl });
    expect(((fetchImpl.mock.calls[1][1] as RequestInit).body as FormData).has("vendor_id")).toBe(false);
  });

  it("labels never call a format check or team attestation a bank verification", () => {
    expect(label("format_validated")).toBe("Format checked only");
    expect(label("internally_verified")).toBe("Verified by your team");
    expect(label("superseded")).toContain("history");
    expect(label(null)).toBe("—");
  });
});
