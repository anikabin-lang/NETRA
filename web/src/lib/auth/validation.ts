/**
 * Client-side checks mirroring the backend rules, for instant feedback only.
 * The backend validates everything again and is authoritative.
 */

export const MIN_PASSWORD_LENGTH = 12;
export const MAX_PASSWORD_LENGTH = 128;

export interface RegistrationForm {
  name: string;
  email: string;
  password: string;
  confirmPassword: string;
  businessName: string;
}

export type FormErrors = Partial<Record<keyof RegistrationForm, string>>;

const EMAIL_SHAPE = /^[^\s@]+@[^\s@.]+(\.[^\s@.]+)+$/;

export function validateRegistration(form: RegistrationForm): FormErrors {
  const errors: FormErrors = {};
  const name = form.name.trim();
  if (name.length === 0 || name.length > 100) errors.name = "Enter your name (up to 100 characters).";
  if (!EMAIL_SHAPE.test(form.email.trim())) errors.email = "Enter a valid email address.";
  const length = [...form.password].length;
  if (length < MIN_PASSWORD_LENGTH || length > MAX_PASSWORD_LENGTH) {
    errors.password = `Use ${MIN_PASSWORD_LENGTH} to ${MAX_PASSWORD_LENGTH} characters. A passphrase works well.`;
  } else if (form.password.trim().toLowerCase() === form.email.trim().toLowerCase()) {
    errors.password = "Password must not be your email address.";
  }
  if (form.confirmPassword !== form.password) errors.confirmPassword = "Passwords do not match.";
  const business = form.businessName.trim();
  if (business.length > 0 && (business.length < 2 || business.length > 200)) {
    errors.businessName = "Business name must be 2 to 200 characters.";
  }
  return errors;
}

export function validateLogin(email: string, password: string): string | null {
  if (!email.trim() || !password) return "Enter your email and password.";
  return null;
}
