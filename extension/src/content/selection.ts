/**
 * Content script injected on demand (never declared for all sites).
 * Returns metadata about the user's current text selection. The value of the
 * final expression becomes the `executeScript` result.
 *
 * It sends nothing over the network. Submitting the selection as evidence is
 * a later feature and will require an explicit user action.
 */
(() => {
  const text = window.getSelection()?.toString() ?? "";
  return { length: text.length, preview: text.slice(0, 120) };
})();
