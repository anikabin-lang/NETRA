import { describeHealth } from "./api.js";
import { normalizeApiBaseUrl, originPattern, getApiBaseUrl, setApiBaseUrl } from "./config.js";
import { send } from "./messages.js";

function el<T extends HTMLElement>(id: string): T {
  const node = document.getElementById(id);
  if (!node) throw new Error(`Missing element #${id}`);
  return node as T;
}

const statusEl = el<HTMLParagraphElement>("status");
const selectionEl = el<HTMLParagraphElement>("selection");
const apiUrlInput = el<HTMLInputElement>("api-url");
const settingsMsg = el<HTMLParagraphElement>("settings-msg");

async function refreshHealth(): Promise<void> {
  statusEl.textContent = "Checking backend…";
  statusEl.dataset.state = "pending";
  let tone: string;
  let text: string;
  try {
    const health = await send("netra/health");
    ({ tone, text } = describeHealth(health));
  } catch {
    // The service worker could not be reached (e.g. it failed to start).
    tone = "error";
    text = "The extension's background service is not responding. Reload the extension in chrome://extensions.";
  }
  statusEl.textContent = text;
  statusEl.dataset.state = tone;
}

async function readSelection(): Promise<void> {
  const result = await send("netra/selection");
  // textContent only: page text is untrusted and must never be rendered as HTML.
  selectionEl.textContent = result.ok
    ? result.length === 0
      ? "No text selected on this page."
      : `Selected ${result.length} characters: “${result.preview}${result.length > result.preview.length ? "…" : ""}”`
    : result.error;
}

async function saveApiUrl(event: SubmitEvent): Promise<void> {
  event.preventDefault();
  settingsMsg.textContent = "";
  let normalized: string;
  try {
    normalized = normalizeApiBaseUrl(apiUrlInput.value);
  } catch (error) {
    settingsMsg.textContent = (error as Error).message;
    return;
  }
  // Ask for access at the moment the user chooses the origin. `request` must be the
  // first await in this handler: Chrome requires it to run during the user gesture.
  // It returns true without prompting when access is already granted.
  let granted: boolean;
  try {
    granted = await chrome.permissions.request({ origins: [originPattern(normalized)] });
  } catch {
    // The origin is not declared in the manifest (e.g. http on another local port).
    settingsMsg.textContent =
      "NETRA can only connect to https:// servers or the local development API at http://127.0.0.1:8080.";
    return;
  }
  if (!granted) {
    settingsMsg.textContent = "Permission to contact that server was not granted.";
    return;
  }
  apiUrlInput.value = await setApiBaseUrl(normalized);
  settingsMsg.textContent = "Saved.";
  await refreshHealth();
}

el<HTMLButtonElement>("refresh").addEventListener("click", () => void refreshHealth());
el<HTMLButtonElement>("read-selection").addEventListener("click", () => void readSelection());
el<HTMLFormElement>("settings").addEventListener("submit", (e) => void saveApiUrl(e));

apiUrlInput.value = await getApiBaseUrl();
await refreshHealth();
