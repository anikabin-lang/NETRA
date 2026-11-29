"use client";

import { useState, type FormEvent } from "react";
import Link from "next/link";
import { useRouter } from "next/navigation";

import { FormAlert, FormField } from "@/components/auth/form-field";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardDescription, CardFooter, CardHeader, CardTitle } from "@/components/ui/card";
import { Label } from "@/components/ui/label";
import { errorMessage, fieldErrors, register } from "@/lib/api/identity";
import { BUSINESS_TYPES, type BusinessType } from "@/lib/api/types";
import { MIN_PASSWORD_LENGTH, validateRegistration, type FormErrors, type RegistrationForm } from "@/lib/auth/validation";

const EMPTY: RegistrationForm = { name: "", email: "", password: "", confirmPassword: "", businessName: "" };

export default function RegisterPage() {
  const router = useRouter();
  const [form, setForm] = useState<RegistrationForm>(EMPTY);
  const [businessType, setBusinessType] = useState<BusinessType>("private_limited");
  const [errors, setErrors] = useState<FormErrors>({});
  const [error, setError] = useState<string | null>(null);
  const [pending, setPending] = useState(false);

  const set = (key: keyof RegistrationForm) => (e: React.ChangeEvent<HTMLInputElement>) =>
    setForm((f) => ({ ...f, [key]: e.target.value }));

  async function onSubmit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const found = validateRegistration(form);
    setErrors(found);
    if (Object.keys(found).length > 0) return;
    setPending(true);
    setError(null);
    try {
      const businessName = form.businessName.trim();
      await register({
        name: form.name.trim(),
        email: form.email.trim(),
        password: form.password,
        ...(businessName ? { business: { business_name: businessName, business_type: businessType } } : {}),
      });
      router.replace("/");
      router.refresh();
    } catch (e) {
      const server = fieldErrors(e);
      setErrors({
        name: server.name,
        email: server.email,
        password: server.password,
        businessName: server.business_name ?? server.business_type,
      });
      setError(errorMessage(e));
      setPending(false);
    }
  }

  return (
    <Card>
      <CardHeader>
        <CardTitle as="h1">Create your account</CardTitle>
        <CardDescription>Set up NETRA for your business. You can invite your team afterwards.</CardDescription>
      </CardHeader>
      <form onSubmit={onSubmit} noValidate>
        <CardContent className="space-y-4">
          <FormAlert message={error} />
          <FormField id="name" label="Your name" autoComplete="name" value={form.name} onChange={set("name")} error={errors.name} />
          <FormField
            id="email"
            label="Work email"
            type="email"
            autoComplete="email"
            value={form.email}
            onChange={set("email")}
            error={errors.email}
          />
          <FormField
            id="password"
            label="Password"
            type="password"
            autoComplete="new-password"
            value={form.password}
            onChange={set("password")}
            error={errors.password}
            hint={`At least ${MIN_PASSWORD_LENGTH} characters. A passphrase works well.`}
          />
          <FormField
            id="confirmPassword"
            label="Confirm password"
            type="password"
            autoComplete="new-password"
            value={form.confirmPassword}
            onChange={set("confirmPassword")}
            error={errors.confirmPassword}
          />
          <FormField
            id="businessName"
            label="Business name (optional)"
            autoComplete="organization"
            value={form.businessName}
            onChange={set("businessName")}
            error={errors.businessName}
            hint="Creates your workspace with you as owner. Leave empty to join an existing one by invitation."
          />
          {form.businessName.trim() && (
            <div className="space-y-1.5">
              <Label htmlFor="businessType">Business type</Label>
              <select
                id="businessType"
                className="border-input bg-background h-8 w-full rounded-lg border px-2.5 text-sm"
                value={businessType}
                onChange={(e) => setBusinessType(e.target.value as BusinessType)}
              >
                {Object.entries(BUSINESS_TYPES).map(([value, label]) => (
                  <option key={value} value={value}>
                    {label}
                  </option>
                ))}
              </select>
            </div>
          )}
        </CardContent>
        <CardFooter className="mt-4 flex flex-col gap-3">
          <Button type="submit" className="w-full" disabled={pending}>
            {pending ? "Creating account…" : "Create account"}
          </Button>
          <p className="text-muted-foreground text-sm">
            Already registered?{" "}
            <Link href="/login" className="text-foreground underline underline-offset-4">
              Sign in
            </Link>
          </p>
        </CardFooter>
      </form>
    </Card>
  );
}
