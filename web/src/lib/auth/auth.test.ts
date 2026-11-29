import { describe, expect, it } from "vitest";

import { isPublicPath, routeDecision } from "./routes";
import { validateLogin, validateRegistration, type RegistrationForm } from "./validation";

describe("route protection (proxy)", () => {
  it("allows public auth pages without a session", () => {
    expect(routeDecision("/login", false)).toEqual({ action: "allow" });
    expect(routeDecision("/register", false)).toEqual({ action: "allow" });
  });

  it("redirects protected pages to /login without a session cookie", () => {
    for (const path of ["/", "/businesses/abc", "/anything"]) {
      expect(routeDecision(path, false)).toEqual({ action: "redirect", to: "/login" });
    }
  });

  it("allows protected pages when a session cookie is present (the backend validates it)", () => {
    expect(routeDecision("/", true)).toEqual({ action: "allow" });
  });

  it("does not treat look-alike paths as public", () => {
    expect(isPublicPath("/login-admin")).toBe(false);
    expect(isPublicPath("/registerx")).toBe(false);
    expect(isPublicPath("/login/")).toBe(true);
  });
});

describe("registration validation", () => {
  const valid: RegistrationForm = {
    name: "Priya Nair",
    email: "priya@kaveri.example",
    password: "correct horse battery",
    confirmPassword: "correct horse battery",
    businessName: "",
  };

  it("accepts a valid form with or without a business", () => {
    expect(validateRegistration(valid)).toEqual({});
    expect(validateRegistration({ ...valid, businessName: "Kaveri Precision Works" })).toEqual({});
  });

  it("reports each invalid field", () => {
    const errors = validateRegistration({
      name: " ",
      email: "not-an-email",
      password: "short",
      confirmPassword: "different",
      businessName: "K",
    });
    expect(Object.keys(errors).sort()).toEqual(["businessName", "confirmPassword", "email", "name", "password"]);
  });

  it("rejects using the email as the password", () => {
    const errors = validateRegistration({
      ...valid,
      password: "priya@kaveri.example",
      confirmPassword: "priya@kaveri.example",
    });
    expect(errors.password).toMatch(/email/);
  });

  it("requires login fields", () => {
    expect(validateLogin("", "")).not.toBeNull();
    expect(validateLogin("a@b.example", "x")).toBeNull();
  });
});
