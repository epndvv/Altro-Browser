// WebView2's NewWindowRequested omits the mouse button but exposes the target
// name. Use the same native popup path for middle clicks, including in frames.
window.addEventListener('auxclick', event => {
  if (!event.isTrusted || event.defaultPrevented || event.button !== 1 || event.shiftKey) return;
  const link = event.composedPath().find(node => node instanceof HTMLAnchorElement || node instanceof HTMLAreaElement);
  if (!link || !['https:', 'http:'].includes(link.protocol) || link.hasAttribute('download')) return;
  event.preventDefault();
  window.open(link.href, 'altro-background-tab');
});

// Diagnostic categories only. No exception text, stack, DOM values or cookies
// cross this boundary. Messages from a page are untrusted and confer no IPC.
for (const name of ['error', 'unhandledrejection']) {
  window.addEventListener(name, event => {
    if (!event.isTrusted) return;
    const category = name === 'error' && event.target !== window ? 'resource-error' : name;
    window.chrome?.webview?.postMessage('altro:diagnostic:' + category);
  }, true);
}
