/**
 * Background service worker (Manifest V3).
 *
 * The only component that calls the NETRA API. The popup and future
 * context-menu actions send it messages. It never reads page content on its
 * own: the selection content script runs only after an explicit user action,
 * using the temporary `activeTab` grant.
 */

import { fetchHealth, type HealthResult } from "./api.js";
import { getApiBaseUrl, originPattern } from "./config.js";
import type { Request, SelectionResult } from "./messages.js";

chrome.runtime.onMessage.addListener((message: Request, sender, sendResponse) => {
  // Only accept messages from this extension's own pages.
  if (sender.id !== chrome.runtime.id || sender.tab) return false;

  switch (message.type) {
    case "netra/health":
      checkHealth().then(sendResponse);
      return true; // keep the channel open for the async response
    case "netra/selection":
      readSelection().then(sendResponse);
      return true;
    default:
      return false;
  }
});

async function checkHealth(): Promise<HealthResult> {
  const baseUrl = await getApiBaseUrl();
  // Without host permission the request would fail exactly like a dead server,
  // so check first and report it separately.
  const permitted = await chrome.permissions.contains({ origins: [originPattern(baseUrl)] });
  if (!permitted) return { ok: false, baseUrl, kind: "permission_denied" };
  return fetchHealth(baseUrl);
}

async function readSelection(): Promise<SelectionResult> {
  const [tab] = await chrome.tabs.query({ active: true, currentWindow: true });
  if (tab?.id === undefined) return { ok: false, error: "No active tab" };
  try {
    const [injection] = await chrome.scripting.executeScript({
      target: { tabId: tab.id },
      files: ["content/selection.js"],
    });
    const result = injection?.result as { length: number; preview: string } | undefined;
    if (!result) return { ok: false, error: "Could not read the selection on this page" };
    return { ok: true, ...result };
  } catch {
    // Browser-internal pages (chrome://, the Web Store) cannot be scripted.
    return { ok: false, error: "NETRA cannot read selections on this page" };
  }
}
