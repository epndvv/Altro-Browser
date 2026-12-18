(domain, selectors, observe) => {
  if (location.hostname.replace(/\.+$/, "") !== domain) return;
  if (selectors.length) {
    // Constructed sheets also work on pages with a strict style-src policy.
    const sheet = new CSSStyleSheet();
    for (const selector of selectors) {
      try { sheet.insertRule(selector + "{display:none!important}", sheet.cssRules.length); }
      catch { /* Unsupported selectors should not invalidate the other rules. */ }
    }
    document.adoptedStyleSheets = [...document.adoptedStyleSheets, sheet];
  }
  if (!observe || !window.chrome?.webview) return;
  const seen = new Set();
  const classes = [], ids = [];
  let timer;
  function flush() {
    timer = undefined;
    while (classes.length || ids.length) {
      window.chrome.webview.postMessage("altro:selectors:" +
        JSON.stringify([classes.splice(0, 64), ids.splice(0, 64)]));
    }
  }
  function add(value, list) {
    if (!value || value.length > 100 || seen.size >= 4096) return;
    const key = (list === ids ? "#" : ".") + value;
    if (seen.has(key)) return;
    seen.add(key);
    list.push(value);
    timer ??= setTimeout(flush, 40);
  }
  function collect(element) {
    add(element.id, ids);
    for (const name of element.classList) add(name, classes);
  }
  function scan(node) {
    collect(node);
    if (!node.firstElementChild || seen.size >= 4096) return;
    for (const element of node.querySelectorAll("[class],[id]")) {
      if (seen.size >= 4096) break;
      collect(element);
    }
  }
  scan(document.documentElement);
  if (seen.size >= 4096) return;
  const observer = new MutationObserver(records => {
    // A framework can append a parent and then its children in the same batch.
    let scanned;
    for (const record of records) {
      if (record.type === "attributes") {
        if (!scanned?.contains(record.target)) collect(record.target);
      } else for (const node of record.addedNodes) {
        if (node.nodeType !== Node.ELEMENT_NODE || scanned?.contains(node)) continue;
        scan(node);
        if (seen.size >= 4096) break;
        if (node.firstElementChild) scanned = node;
      }
      if (seen.size >= 4096) { observer.disconnect(); break; }
    }
  });
  observer.observe(document, {subtree: true, childList: true, attributes: true, attributeFilter: ["class", "id"]});
}
