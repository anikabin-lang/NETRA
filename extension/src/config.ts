/**
 * Extension configuration.
 *
 * The backend API base URL is a non-secret setting kept in `chrome.storage.sync`.
 * The default points at the local development backend. No credentials are
 * hardcoded; API tokens (planned, OD-09) will be issued by a pairing flow.
 */

export const DEFAULT_API_BASE_URL = "http://127.0.0.1:8080";
const STORAGE_KEY = "apiBaseUrl";

/** Validate and normalise a user-supplied API base URL (no trailing slash). */
export function normalizeApiBaseUrl(raw: string): string {
  let url: URL;
  try {
    url = new URL(raw.trim());
  } catch {
    throw new Error("Enter a full URL, for example http://127.0.0.1:8080");
  }
  if (url.protocol !== "http:" && url.protocol !== "https:") {
    throw new Error("The API URL must start with http:// or https://");
  }
  if (url.protocol === "http:" && !isLoopback(url.hostname)) {
    throw new Error("Use https:// for non-local API servers");
  }
  if (url.username || url.password) {
    throw new Error("The API URL must not contain credentials");
  }
  url.hash = "";
  url.search = "";
  return url.toString().replace(/\/+$/, "");
}

/** Origin match pattern for `chrome.permissions`, e.g. `https://api.example/*`. */
export function originPattern(baseUrl: string): string {
  return `${new URL(baseUrl).origin}/*`;
}

function isLoopback(hostname: string): boolean {
  return hostname === "localhost" || hostname === "127.0.0.1" || hostname === "[::1]";
}

export async function getApiBaseUrl(): Promise<string> {
  const stored = await chrome.storage.sync.get(STORAGE_KEY);
  const value = stored[STORAGE_KEY];
  if (typeof value === "string") {
    try {
      return normalizeApiBaseUrl(value);
    } catch {
      // Fall through to the default if a stored value is somehow invalid.
    }
  }
  return DEFAULT_API_BASE_URL;
}

export async function setApiBaseUrl(raw: string): Promise<string> {
  const normalized = normalizeApiBaseUrl(raw);
  await chrome.storage.sync.set({ [STORAGE_KEY]: normalized });
  return normalized;
}
