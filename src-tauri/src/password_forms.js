(() => {
  if (window !== top || location.protocol !== "https:" || !isSecureContext) return;
  const post = window.chrome?.webview?.postMessage.bind(window.chrome.webview);
  if (!post) return;
  const send = data => post("altro:password:" + JSON.stringify(data));
  const usable = el => el instanceof HTMLInputElement && !el.disabled && !el.readOnly &&
    el.getClientRects().length && getComputedStyle(el).visibility === "visible";
  function fields(input) {
    const form = input.form;
    if (form && new URL(form.action, location.href).protocol !== "https:") return;
    const all = Array.from(form ? form.elements : document.querySelectorAll("input")).filter(usable);
    const passwords = all.filter(el => el.type === "password" && !el.autocomplete.includes("one-time-code"));
    const names = all.filter(el => ["email","text","tel"].includes(el.type) &&
      !el.autocomplete.includes("one-time-code"));
    const user = names.find(el => el.autocomplete.includes("username")) ||
      names.find(el => el.type === "email" || /login|username|email/i.test(el.name)) ||
      names.filter(el => all.indexOf(el) < all.indexOf(passwords[0])).pop();
    const fresh = passwords.filter(el => el.autocomplete.includes("new-password") ||
      /new.?pass|confirm|repeat/i.test(el.name + " " + el.id));
    if (passwords.length >= 2 && !passwords[0].autocomplete.includes("current-password") &&
        !/old|current/i.test(passwords[0].name) && !fresh.includes(passwords[0]) &&
        passwords.length === 2) fresh.unshift(passwords[0]);
    return {user, passwords, fresh};
  }
  let target;
  function offer(event) {
    const input = event.target;
    if (!event.isTrusted || !usable(input)) return;
    const group = fields(input);
    if (!group || !group.passwords.length ||
        (input !== group.user && !group.passwords.includes(input))) return;
    const nonce = crypto.randomUUID();
    target = {input, nonce, time: performance.now()};
    send({kind: group.fresh.includes(input) || (input === group.user && group.fresh.length)
      ? "new" : "focus", nonce});
  }
  window.addEventListener("focusin", offer, true);
  window.addEventListener("click", e => {
    if (target?.input !== e.target || performance.now() - target.time > 400) offer(e);
  }, true);
  function set(input, value) {
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype,"value").set.call(input,value);
    input.dispatchEvent(new Event("input",{bubbles:true}));
    input.dispatchEvent(new Event("change",{bubbles:true}));
  }
  window.addEventListener("altro-password-choice", event => {
    if (!target || target.nonce !== event.detail?.nonce) return;
    const {input} = target;
    target = null;
    if (!usable(input)) return;
    const group = fields(input);
    if (!group) return;
    const {login,password} = event.detail;
    if (login) {
      const current = group.passwords.find(el => !group.fresh.includes(el));
      if (!current) return;
      if (group.user) set(group.user, login);
      set(current, password);
    } else {
      const inputs = group.fresh.length ? group.fresh :
        (input === group.user ? group.passwords.slice(0, 1) : [input]);
      for (const el of inputs) if (el.type === "password") set(el,password);
    }
  });
  window.addEventListener("submit", event => {
    if (!event.isTrusted || !navigator.userActivation.hasBeenActive) return;
    const input = Array.from(event.target.elements).find(el => el.type === "password" && usable(el));
    if (!input) return;
    const group = fields(input);
    const login = group?.user?.value.trim();
    const password = (group?.fresh[0] || group?.passwords[0])?.value;
    if (!login || !password || group.fresh.some(el => el.value !== password)) return;
    target = null;
    send({kind:"submit",login,password});
  }, true);
})();
