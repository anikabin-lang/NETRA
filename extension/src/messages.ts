/** Messages exchanged between the popup and the background service worker. */

import type { HealthResult } from "./api.js";

export type Request = { type: "netra/health" } | { type: "netra/selection" };

export type SelectionResult =
  | { ok: true; length: number; preview: string }
  | { ok: false; error: string };

export interface ResponseMap {
  "netra/health": HealthResult;
  "netra/selection": SelectionResult;
}

export function send<T extends Request["type"]>(type: T): Promise<ResponseMap[T]> {
  return chrome.runtime.sendMessage({ type }) as Promise<ResponseMap[T]>;
}
