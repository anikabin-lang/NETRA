import { describe, expect, it } from "vitest";

import { normalizeApiBaseUrl, originPattern } from "./config";

describe("normalizeApiBaseUrl", () => {
  it("accepts local http and strips trailing slash, query and hash", () => {
    expect(normalizeApiBaseUrl(" http://127.0.0.1:8080/?x=1#y ")).toBe("http://127.0.0.1:8080");
    expect(normalizeApiBaseUrl("http://localhost:8080/")).toBe("http://localhost:8080");
  });

  it("accepts https for remote servers", () => {
    expect(normalizeApiBaseUrl("https://api.netra.example/")).toBe("https://api.netra.example");
  });

  it("rejects plain http for non-local servers", () => {
    expect(() => normalizeApiBaseUrl("http://api.netra.example")).toThrow(/https/);
  });

  it("rejects other schemes, garbage and embedded credentials", () => {
    expect(() => normalizeApiBaseUrl("javascript:alert(1)")).toThrow();
    expect(() => normalizeApiBaseUrl("not a url")).toThrow();
    expect(() => normalizeApiBaseUrl("https://user:pw@api.netra.example")).toThrow(/credentials/);
  });
});

describe("originPattern", () => {
  it("builds a host permission pattern", () => {
    expect(originPattern("https://api.netra.example/base")).toBe("https://api.netra.example/*");
  });
});
