// Run only against an isolated QA build with WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS
// containing --remote-debugging-port=38942. Node 22+, no driver dependencies.
import assert from 'node:assert/strict';
import { setTimeout as delay } from 'node:timers/promises';

const endpoint = 'http://127.0.0.1:38942/json/list';
async function until(read, timeout = 10000) {
  const end = Date.now() + timeout;
  let last;
  do {
    try { const value = await read(); if (value) return value; } catch (error) { last = error; }
    await delay(80);
  } while (Date.now() < end);
  throw last || Error('QA condition timed out');
}
const targets = () => fetch(endpoint).then(r => r.json());
async function connect(target) {
  const socket = new WebSocket(target.webSocketDebuggerUrl);
  await new Promise((resolve, reject) => { socket.onopen = resolve; socket.onerror = reject; });
  const pending = new Map();
  socket.onmessage = event => {
    const reply = JSON.parse(event.data);
    const waiter = pending.get(reply.id);
    if (!waiter) return;
    pending.delete(reply.id);
    if (reply.error) waiter.reject(Error(reply.error.message)); else waiter.resolve(reply.result);
  };
  let next = 0;
  function send(method, params = {}) {
    return new Promise((resolve, reject) => {
      pending.set(++next, {resolve, reject});
      socket.send(JSON.stringify({id: next, method, params}));
    });
  }
  async function evaluate(expression) {
    const result = await send('Runtime.evaluate', {expression, awaitPromise: true, returnByValue: true});
    if (result.exceptionDetails) throw Error(result.exceptionDetails.exception?.description || 'Evaluation failed');
    return result.result.value;
  }
  return {send, evaluate, close: () => socket.close()};
}
async function chrome() {
  const target = await until(async () => (await targets()).find(t => /^https?:\/\/tauri\.localhost\//.test(t.url)));
  const client = await connect(target);
  const identifier = await until(() => client.evaluate(`window.__TAURI_INTERNALS__?.invoke('plugin:app|identifier')`));
  assert.match(identifier, /^com\.altro\.altro-qa-/);
  if (process.env.ALTRO_QA_PROFILE) {
    assert.equal(identifier, 'com.altro.altro-qa-' + process.env.ALTRO_QA_PROFILE);
    assert.equal(await client.evaluate("window.__TAURI_INTERNALS__.invoke('plugin:app|version')"),
      process.env.ALTRO_QA_VERSION);
    assert.equal(await client.evaluate("window.__TAURI_INTERNALS__.invoke('update_target')"),
      'windows-x86_64-' + process.env.ALTRO_QA_CHANNEL);
  }
  return client;
}
const c = await chrome();
const run = c.evaluate;
const snapshot = () => run(`window.__TAURI_INTERNALS__.invoke('snapshot')`);
// Command replies are consumed by the caller. Exercise the real UI for checks
// that also depend on a page or error being rendered in chrome.
async function submitAddress(input) {
  await run(`(() => {
    const field = document.querySelector('#omnibox');
    field.focus();
    field.value = ${JSON.stringify(input)};
    field.dispatchEvent(new Event('input', { bubbles: true }));
  })()`);
  await run(`document.querySelector('#omnibox').dispatchEvent(new KeyboardEvent('keydown', {
    key: 'Enter', code: 'Enter', bubbles: true, cancelable: true
  }))`);
}
const mode = process.argv[2];
try {
  // Fresh QA profiles see the import dialog. Skip it before exercising
  // shortcuts or the shield, without selecting or reading a browser profile.
  if (['shield', 'page', 'fixture', 'fullscreen', 'cache'].includes(mode)) {
    const pending = await run("window.__TAURI_INTERNALS__.invoke('import_sources',{first:true}).then(value=>value!==null)");
    if (pending) {
      await until(() => run("!!document.querySelector('dialog.welcome[open]')"));
      await run("document.querySelector('dialog.welcome').dispatchEvent(new Event('cancel',{cancelable:true}))");
      await until(() => run("!document.querySelector('dialog.welcome')"));
      assert.equal(await run("window.__TAURI_INTERNALS__.invoke('import_sources',{first:true})"), null);
    }
  }
  if (mode === 'shield') {
    const url = 'http://altro-qa.test:38943/shield';
    const {activeTabId:id} = await run("window.__TAURI_INTERNALS__.invoke('tab_new',{})");
    await run(`window.__TAURI_INTERNALS__.invoke('nav_to',${JSON.stringify({id,input:url})})`);
    const page = await connect(await until(async () => (await targets()).find(t => t.url === url)));
    const click = selector => run(`document.querySelector(${JSON.stringify(selector)}).click()`);
    const button = '.shield-button';
    const site = '.shield-panel [role=switch]';
    const reload = '.shield-reload';
    const hits = () => fetch('http://127.0.0.1:38943/shield-hits').then(r=>r.json());
    const read = () => page.evaluate(`({
      normal: !!window.normalLoaded, ad: !!window.adLoaded, tracking: !!window.trackerLoaded,
      banner: document.querySelector('#banner')?.offsetHeight, article: document.querySelector('#article')?.offsetHeight
    })`);
    try {
      await until(() => page.evaluate("document.querySelector('#banner') !== null"));
      await delay(500);
      const state = await read();
      console.log('Shield page', state);
      assert.ok(state.normal && state.article && !state.ad && !state.tracking && state.banner === 0);
      assert.deepEqual(await hits(), {normalLoaded:1});
      await click(button);
      const counts = await until(() => run(`document.querySelector('${site}') &&
        Array.from(document.querySelectorAll('.shield-stats strong'), e=>+e.textContent)`));
      console.log('Shield counters', counts);
      assert.ok(counts.every(n=>n>0) && counts.length===3);
      assert.equal((await targets()).some(t=>t.url.endsWith('/unwanted')),false);
      await click(site);
      await until(() => run(`!!document.querySelector('${reload}')`));
      await click(reload);
      await until(async () => { const s = await read(); return s.ad && s.tracking && s.banner; });
      assert.deepEqual(await hits(), {normalLoaded:1, adLoaded:1, trackerLoaded:1});
      await click(button);
      await until(() => run(`document.querySelector('${site}')?.getAttribute('aria-checked')==='false'`));
      await click(site);
      await until(() => run(`!!document.querySelector('${reload}')`));
      await click(reload);
      await until(async () => { const s = await read(); return !s.ad && !s.tracking && s.banner===0; });
      assert.deepEqual(await hits(), {normalLoaded:1});
      console.log('PASS Shield blocking, late banner, counters, site exception and reactivation');
      await click(button);
      await until(() => run(`!!document.querySelector('.shield-panel .downloads-all')`));
      await click('.shield-panel .downloads-all');
      await until(() => run(`document.querySelectorAll('.settings .shield-switch').length===3`));
      const trackingSwitch = '.settings [aria-label="Трекеры"]';
      for (const enabled of [false, true]) {
        await until(() => run(`(() => {
          const btn = document.querySelector('${trackingSwitch}');
          if (!btn || btn.disabled) return false;
          btn.click();
          return true;
        })()`));
        await until(() => run(`document.querySelector('${trackingSwitch}')?.getAttribute('aria-checked')==='${enabled}'`));
        const status = await run(`window.__TAURI_INTERNALS__.invoke('shield_status',${JSON.stringify({id})})`);
        assert.equal(status.trackers,enabled);
        assert.ok(status.ads && status.popups && status.versions.every(v => v > 0));
      }
      const invoke = (name,args) => run(`window.__TAURI_INTERNALS__.invoke(${JSON.stringify(name)},${JSON.stringify(args)})`);
      const priv = (await invoke('tab_new',{private:true})).activeTabId;
      await invoke('nav_to',{id:priv,input:url});
      await until(async () => (await invoke('shield_status',{id:priv})).counts.ads > 0);
      const disabled = await invoke('shield_status',{id:priv,change:{site:{host:'altro-qa.test',on:false}}});
      assert.equal(disabled.enabled,false);
      assert.equal((await invoke('shield_status',{id})).enabled,true);
      await invoke('tab_close',{id:priv});
      await invoke('tab_select',{id});
      console.log('PASS Shield global settings and private exception isolation');
    } finally { page.close(); }
  } else if (mode === 'cache') {
    const url = 'http://altro-qa.test:38943/page?cache';
    await submitAddress(url);
    const p = await connect(await until(async () => (await targets()).find(t => t.url === url)));
    const click = async expression => {
      const point = await until(() => run(`(() => {
        const el = ${expression};
        if (!el || el.disabled) return;
        el.scrollIntoView({block:'center'});
        const r = el.getBoundingClientRect();
        const x = r.x+r.width/2, y = r.y+r.height/2;
        if (el.contains(document.elementFromPoint(x,y))) return {x,y};
      })()`));
      for (const type of ['mousePressed','mouseReleased']) {
        await c.send('Input.dispatchMouseEvent',{type,...point,button:'left',clickCount:1});
      }
    };
    try {
      await until(() => p.evaluate("document.readyState==='complete' && !!document.querySelector('#link')"));
      const read = () => p.evaluate("fetch('/cached.css').then(r=>r.text())");
      const first = await read();
      assert.match(first, /^\/\* request \d+ \*\/$/);
      assert.equal(await read(), first);
      await p.evaluate("localStorage.setItem('keep','yes'); document.cookie='keep=yes; path=/'");
      await until(async () => (await snapshot()).history.some(h => h.url === url));
      await click('document.querySelector(\'button[aria-label="Меню"]\')');
      await click('[...document.querySelectorAll(".menu-item")].find(el=>el.textContent.includes("Настройки"))');
      await click('[...document.querySelectorAll(".settings-row button")].find(el=>el.textContent==="Очистить кэш")');
      const result = await until(() => run(`[...document.querySelectorAll('.settings-row')]
        .find(el=>el.textContent.includes('Кэш сайтов'))?.querySelector('[role=status]')?.textContent`));
      assert.equal(result,'Кэш сайтов очищен.');
      const next = await read();
      assert.match(next, /^\/\* request \d+ \*\/$/);
      assert.notEqual(next, first);
      assert.equal(await read(), next);
      assert.equal(await p.evaluate("document.cookie.includes('keep=yes') && localStorage.getItem('keep')==='yes'"),true);
      assert.ok((await snapshot()).history.some(h => h.url === url));
      console.log('PASS Settings cleared cached CSS and retained cookies, local storage and history', first, next);
    } finally { p.close(); }
  } else if (mode === 'fullscreen') {
    const invoke = (name, args) => run(`window.__TAURI_INTERNALS__.invoke(${JSON.stringify(name)},${JSON.stringify(args)})`);
    const input = 'http://altro-qa.test:38943/page?fullscreen';
    const other = (await snapshot()).activeTabId;
    const {activeTabId:id} = await invoke('tab_new', {input});
    const p = await connect(await until(async () => (await targets()).find(t => t.url === input)));
    const viewport = `({width:innerWidth,height:innerHeight,visible:document.visibilityState==='visible'})`;
    const windowFullscreen = () => invoke('plugin:window|is_fullscreen', {label:'main'});
    const chromeRestored = async () => !(await windowFullscreen()) && await run(
      `document.visibilityState==='visible' && !!document.querySelector('#omnibox') && !!document.querySelector('.tab')`,
    );
    const dock = width => invoke('page_dock', {id, width});
    const normal = width => until(async () => {
      const chrome = await run(viewport);
      const page = await p.evaluate(viewport);
      return chrome.visible && page.visible && !(await windowFullscreen())
        && Math.abs(chrome.height - page.height - 84) <= 1
        && Math.abs(chrome.width - page.width - width) <= 1;
    });
    const enter = async () => {
      const {exceptionDetails} = await p.send('Runtime.evaluate', {
        expression:'document.querySelector("#fullscreen-test").requestFullscreen()',
        userGesture:true, awaitPromise:true,
      });
      assert.equal(exceptionDetails, undefined);
      await until(async () => {
        const chrome = await run(viewport);
        const page = await p.evaluate(viewport);
        return !chrome.visible && page.visible && await windowFullscreen()
          && Math.abs(page.width - chrome.width) <= 1
          && Math.abs(page.height - chrome.height) <= 1;
      });
    };
    try {
      // CDP may advertise the target URL while the initial about:blank is still complete.
      await until(() => p.evaluate(`location.href === ${JSON.stringify(input)}
        && document.readyState === 'complete' && !!document.querySelector('#link')`));
      await dock(280);
      await normal(280);
      await p.evaluate(`document.body.insertAdjacentHTML('beforeend', '<video id="fullscreen-test"></video>')`);
      await enter();
      await p.evaluate('document.exitFullscreen()');
      await normal(280);
      console.log('PASS fullscreen video fills the window and restores chrome and the inspector dock');

      await enter();
      await invoke('tab_select', {id:other});
      await until(chromeRestored);
      await invoke('tab_select', {id});
      await normal(280);
      assert.equal(await p.evaluate('document.fullscreenElement === null'), true);
      console.log('PASS switching tabs exits fullscreen and restores the original tab layout');

      await enter();
      await invoke('tab_close', {id});
      await until(chromeRestored);
      assert.equal((await snapshot()).activeTabId, other);
      console.log('PASS closing the fullscreen tab restores chrome');
    } finally { p.close(); }
  } else if (mode === 'install') {
    await until(() => run(`!!document.querySelector('.update-notice-action')`), 60000);
    await run(`document.querySelector('.update-notice-action').click()`);
    console.log('Verified package: install requested in browser');
  } else if (mode === 'defer') {
    await until(() => run(`!!document.querySelector('.update-notice-action')`), 60000);
    await run(`document.querySelector('.update-notice-close').click()`);
    assert.equal(await run(`document.querySelector('.update-notice-action')===null && localStorage.getItem('altro.update.expected')===null`),true);
    assert.equal(await run(`window.__TAURI_INTERNALS__.invoke('plugin:app|version')`),'0.1.1');
    console.log('PASS dismissed verified update, original browser still running');
  } else if (mode === 'confirm') {
    const version = await run(`window.__TAURI_INTERNALS__.invoke('plugin:app|version')`);
    assert.equal(await until(() => run(`document.querySelector('.whats-new[open] h2')?.textContent`)), 'Что нового в Altro ' + version);
    assert.ok(await run(`document.querySelectorAll('.whats-new li').length > 0 && !localStorage.getItem('altro.update.expected')`));
    await run(`document.querySelector('.whats-new button').click()`);
    await until(() => run(`!document.querySelector('.whats-new')`));
    console.log('Confirmed: running', version);
  } else if (mode === 'inspect') {
    console.log(await run(`({focused:document.activeElement?.id,value:document.querySelector('#omnibox')?.value, notice:document.querySelector('.update-notice-text')?.innerText,tabs:document.querySelectorAll('.tab').length})`));
  } else if (mode === 'typed') {
    assert.equal(await run(`document.activeElement?.id`),'omnibox');
    assert.match(await run(`document.activeElement.value`), /^(abc|фис)$/);
    console.log('PASS three immediate characters');
  } else if (mode === 'late-focus') {
    // Both arrival orders occur in WebView2. Force the rarer input-before-IPC
    // order independently of scheduler timing, including a nonempty old URL.
    await run(`(()=>{const field=document.querySelector('#omnibox');window.dispatchEvent(new Event('blur'));field.focus();field.value='old-address';field.select();field.dispatchEvent(new InputEvent('beforeinput',{data:'тест',inputType:'insertText'}));field.value='тест';field.dispatchEvent(new InputEvent('input',{bubbles:true}));window.dispatchEvent(new CustomEvent('altro:blank-input',{detail:{fromPage:true}}));})()`);
    assert.equal(await run(`document.activeElement.value`),'тест');
    await run(`window.dispatchEvent(new CustomEvent('altro:blank-input',{detail:{fromPage:false}}))`);
    assert.equal(await run(`document.activeElement.value`),'');
    console.log('PASS late native handoff and empty subsequent new tab');
  } else if (mode === 'selection') {
    const s = await snapshot();
    console.log(s.tabs.length, s.activeTabId, s.tabs.at(-1)?.url, s.tabs.findIndex(t=>t.id===s.activeTabId)+1);
  } else if (mode === 'seed' || mode === 'restored') {
    const url = 'http://altro-qa.test:38943/profile-check';
    const invoke = (name,args) => run(`window.__TAURI_INTERNALS__.invoke(${JSON.stringify(name)},${JSON.stringify(args)})`);
    if (mode === 'seed') {
      const {activeTabId:id} = await invoke('tab_new', {});
      await invoke('nav_to', {id,input:url});
      const page = await connect(await until(async()=> (await targets()).find(t=>t.url===url)));
      try {
        await page.evaluate(`localStorage.setItem('persist-test','seeded');document.cookie='persist=seeded; Max-Age=86400; SameSite=Lax'`);
        if (!(await snapshot()).bookmarks.some(b=>b.url===url)) await invoke('bookmark_save',{title:'QA profile',url});
        await page.send('Runtime.evaluate',{userGesture:true,expression:`(()=>{const a=document.createElement('a');a.href='/download';a.download='altro-qa.txt';a.click()})()`});
        await until(async()=> (await snapshot()).downloads.some(d=>d.url.endsWith('/download') && d.state==='completed'));
        const priv = await invoke('tab_new',{private:true});
        await invoke('nav_to',{id:priv.activeTabId,input:'http://altro-qa.test:38943/private-profile-marker'});
        await invoke('tab_select',{id});
        await invoke('prepare_update',{});
      } finally {page.close();}
    } else {
      const s=await snapshot();
      assert.equal(s.tabs.find(t=>t.id===s.activeTabId)?.url,url);
      assert.ok(s.history.some(h=>h.url===url));
      assert.ok(s.bookmarks.some(b=>b.url===url));
      assert.ok(s.downloads.some(d=>d.state==='completed' && d.url.endsWith('/download')));
      assert.ok(s.tabs.every(t=>!t.private) && !JSON.stringify(s).includes('private-profile-marker'));
      const page=await connect(await until(async()=> (await targets()).find(t=>t.url===url)));
      try { assert.ok(await page.evaluate(`localStorage.getItem('persist-test')==='seeded' && document.cookie.includes('persist=seeded')`)); } finally {page.close();}
    }
    console.log('PASS profile', mode);
  } else if (mode === 'check') {
    console.log(await run(`window.__TAURI_INTERNALS__.invoke('plugin:updater|check',{target:'windows-x86_64-nsis'}).then(u=>u?.version).catch(String)`));
  } else if (mode === 'zoom') {
    const target = await until(async()=> (await targets()).find(t=>t.url.endsWith('/page?native')));
    const p = await connect(target);
    try {console.log(await p.evaluate('devicePixelRatio'));} finally {p.close();}
  } else if (mode === 'settings' || mode === 'page') {
    const input = mode === 'settings' ? 'altro://settings' : 'http://altro-qa.test:38943/page?native';
    await submitAddress(input);
    if (mode === 'page') {
      const target = await until(async()=> (await targets()).find(t=>t.url===input));
      const page = await connect(target);
      try { await until(()=>page.evaluate(`document.readyState==='complete' && document.querySelector('#link')!==null`)); } finally {page.close();}
    }
    if (mode==='settings') console.log(await until(()=>run(`document.querySelector('.settings-section:nth-last-child(2) small')?.textContent`)));
  } else if (mode === 'retry') {
    // Retry through the settings button after an interrupted or tampered transfer.
    await run(`document.querySelector('[aria-label="Скрыть уведомление"]')?.click(); document.querySelectorAll('.settings-section button').forEach(b=>{if(b.textContent.includes('Проверить обновления'))b.click()})`);
  } else if (mode === 'rejected') {
    const expected = process.argv[3];
    const status = await until(async()=> {
      const text = await run(`document.querySelector('.settings-section:nth-last-child(2) small')?.textContent`);
      return text?.includes(expected) && text;
    });
    assert.equal(await run(`!!document.querySelector('.update-notice-action')`),false);
    console.log(status);
  } else if (mode === 'loading') {
    const base = 'http://altro-qa.test:38943';
    const slow = () => fetch('http://127.0.0.1:38943/slow-status').then(r => r.text());
    const idle = () => run(`!!document.querySelector('.navbar [aria-label="Обновить"]') && !document.querySelector('.tab.is-active .tab-spinner')`);
    const pending = () => run(`!!document.querySelector('.navbar [aria-label="Остановить загрузку"]')
      && !!document.querySelector('.tab.is-active .tab-spinner') && !document.querySelector('.tab.is-active img')`);
    await submitAddress(base + '/icon-page');
    await until(async () => (await snapshot()).tabs.some(t => t.url === base + '/icon-page' && !t.loading && t.favicon && !t.loadError));
    await until(() => run(`!!document.querySelector('.tab.is-active .site-favicon[data-tone="dark"]')`));
    assert.ok(await idle());
    const icon = await run(`document.querySelector('.tab.is-active img').src`);
    // A red logo with a white play button has low average luminance.
    // It must bypass the contrast filter even on a dark background.
    await run(`(()=>{
      const canvas=document.createElement('canvas');
      canvas.width=canvas.height=16;
      const ctx=canvas.getContext('2d');
      ctx.fillStyle='#ff0033'; ctx.fillRect(0,2,16,12);
      ctx.fillStyle='white'; ctx.beginPath(); ctx.moveTo(6,5);
      ctx.lineTo(11,8); ctx.lineTo(6,11); ctx.fill();
      document.querySelector('.tab.is-active img').src=canvas.toDataURL();
    })()`);
    await until(() => run(`document.querySelector('.tab.is-active img')?.dataset.tone==='neutral'`));
    await run(`document.querySelector('.tab.is-active img').src=${JSON.stringify(icon)}`);
    await until(() => run(`document.querySelector('.tab.is-active img')?.dataset.tone==='dark'`));
    await submitAddress(base + '/slow-page');
    await until(pending);
    await until(async () => await slow() === 'loading');
    const transform = () => run(`getComputedStyle(document.querySelector('.tab-spinner')).transform`);
    const initial = await transform();
    await delay(240);
    if (!await run(`matchMedia('(prefers-reduced-motion: reduce)').matches`)) assert.notEqual(await transform(), initial);
    await run(`document.querySelector('.navbar [aria-label="Остановить загрузку"]').click()`);
    await until(idle);
    await until(async () => await slow() === 'cancelled');
    await until(() => run(`!!document.querySelector('.tab.is-active img')`));
    assert.equal(await run(`document.querySelector('.tab.is-active img').src`), icon);
    console.log('PASS spinner replaces favicon, Stop cancels the HTTP request and restores the icon');
    await submitAddress(base + '/slow-page');
    await until(pending);
    await run(`document.querySelector('.tab-add').click()`);
    await until(async () => await idle() && await run(`!!document.querySelector('.tab:not(.is-active) .tab-spinner')`));
    await run(`document.querySelector('.tab.is-loading').click()`);
    await until(pending);
    await run(`window.dispatchEvent(new KeyboardEvent('keydown',{key:'Escape'}))`);
    await until(idle);
    await submitAddress(base + '/missing');
    await until(async () => (await snapshot()).tabs.some(t => t.url === base + '/missing' && !t.loading));
    await until(idle);
    console.log('PASS foreground/background loading, Escape, HTTP 404');
    await run(`window.dispatchEvent(new KeyboardEvent('keydown',{ctrlKey:true,key:'h',code:'KeyH'}))`);
    await until(() => run(`document.querySelectorAll('.chrome-history-row').length >= 2`));
    // FLIP can still be moving adjacent tabs when the history rows appear.
    await until(() => run(`[...document.querySelectorAll('.tab')].every((t,i,all) =>
      getComputedStyle(t).borderLeftWidth==='0px' && (!i || Math.abs(t.getBoundingClientRect().left-all[i-1].getBoundingClientRect().right)<0.1))`));
    await run(`document.querySelector('.history-clear').click()`);
    await until(() => run(`!!document.querySelector('.confirm-dialog')`));
    await run(`document.querySelector('.confirm-btn').click()`);
    const count = (await snapshot()).history.length;
    await run(`document.querySelector('.history-remove').click()`);
    await until(async () => (await snapshot()).history.length === count - 1);
    await run(`(()=>{const field=document.querySelector('.history-search input');field.value='no-match-for-qa';field.dispatchEvent(new Event('input',{bubbles:true}))})()`);
    await until(() => run(`!!document.querySelector('.chrome-empty-state')`));
    await run(`document.querySelector('.history-search button').click()`);
    await until(() => run(`!!document.querySelector('.chrome-history-row')`));
    console.log('PASS tab spacing, history search, clear confirmation and single-entry removal');
    await run(`document.querySelector('[aria-label="Меню"]').click()`);
    await until(() => run(`!!document.querySelector('.history-menu .menu-item')`));
    await run(`document.querySelector('.history-menu .menu-item').focus()`);
    await until(() => run(`document.querySelector('.recent-pages')?.offsetWidth > 0`));
    const addresses = await run(`[...document.querySelectorAll('.recent-pages button[title]')].map(b=>b.title)`);
    assert.ok(addresses.length > 0 && addresses.length <= 5 && new Set(addresses).size === addresses.length);
    await run(`document.querySelector('.menu-backdrop').click()`);
    const originalTheme = await run(`document.documentElement.dataset.theme`);
    for (const theme of ['dark','light']) {
      await run(`document.documentElement.dataset.theme='${theme}'`);
      const icons = await run(`[...document.querySelectorAll('.site-favicon[data-tone]')].map(e=>[e.dataset.tone, getComputedStyle(e).filter])`);
      assert.ok(icons.length);
      for (const [tone, filter] of icons) assert.equal(filter !== 'none', tone === theme);
    }
    await run(`document.documentElement.dataset.theme='${originalTheme}'`);
    console.log('PASS recent pages and theme-specific favicon contrast');
    const bareIcon = selector => run(`(()=>{
      const style=getComputedStyle(document.querySelector(${JSON.stringify(selector)}));
      return style.backgroundColor==='rgba(0, 0, 0, 0)' && style.borderWidth==='0px' && style.borderRadius==='0px';
    })()`);
    assert.ok(await bareIcon('.chrome-history-favicon'));
    assert.ok(await bareIcon('.tab-favicon'));
    const url = base + '/icon-page';
    if (!(await snapshot()).bookmarks.some(b => b.url === url))
      await run(`window.__TAURI_INTERNALS__.invoke('bookmark_save',{title:'QA icon',url:${JSON.stringify(url)}})`);
    await run(`document.querySelector('.tab-add').click()`);
    await until(() => bareIcon('.bookmark-tile-mark'));
    console.log('PASS unframed favicons in tabs, history and bookmarks');
  } else if (mode === 'failures') {
    const id = (await snapshot()).activeTabId;
    const nav = input => run(`window.__TAURI_INTERNALS__.invoke('nav_to',${JSON.stringify({id,input})})`);
    await submitAddress('http://127.0.0.1:38943/');
    await until(()=>run(`document.querySelector('[role="alert"] button')?.textContent==='Повторить'`));
    await run(`document.querySelector('[role="alert"] button').click()`);
    assert.ok((await snapshot()).tabs.find(t=>t.id===id).loadError);
    for (const url of ['http://altro-qa.test:38943/missing','https://altro-qa.test:38941/tls','http://altro-qa-dns.invalid/missing']) {
      await nav(url);
      await until(async()=> (await snapshot()).tabs.some(t=>t.id===id && t.url===url && !t.loading),20000);
    }
    console.log('PASS policy retry, HTTP/TLS/DNS navigation completed (see numeric engine statuses in diagnostics)');
  } else if (mode === 'fixture') {
    const id = (await snapshot()).activeTabId;
    const nav = input => run(`window.__TAURI_INTERNALS__.invoke('nav_to',${JSON.stringify({id,input})})`);
    await nav('http://altro-qa.test:38943/start');
    const target = await until(async () => (await targets()).find(t => t.url.endsWith('/page')));
    const p = await connect(target);
    try {
      await until(() => p.evaluate(`document.querySelector('#link') && document.readyState==='complete'`));
      assert.equal(await p.evaluate(`document.cookie.includes('qa=1') && localStorage.getItem('qa')==='1'`),true);
      const {x,y} = await p.evaluate(`(()=>{const r=document.querySelector('#link').getBoundingClientRect();return {x:r.x+3,y:r.y+3}})()`);
      const before = await snapshot();
      for (const type of ['mousePressed','mouseReleased']) await p.send('Input.dispatchMouseEvent',{type, x,y, button:'middle',clickCount:1});
      await until(async () => (await snapshot()).tabs.length > before.tabs.length);
      await delay(250);
      const after = await snapshot();
      assert.equal(after.tabs.length, before.tabs.length+1);
      assert.equal(after.activeTabId, id);
      assert.match(after.tabs.at(-1).url,/\/other$/);
      const dpr = await p.evaluate('devicePixelRatio');
      const chromeDpr = await run('devicePixelRatio');
      // CDP input targets Chromium's renderer, bypassing WebView2's native
      // accelerator/wheel path. Test controller zoom here; use Win32 for wheel.
      await run(`window.__TAURI_INTERNALS__.invoke('page_zoom',${JSON.stringify({id,direction:1})})`);
      await until(async () => (await p.evaluate('devicePixelRatio')) > dpr);
      assert.equal(await run('devicePixelRatio'),chromeDpr);
      const enlarged = await p.evaluate('devicePixelRatio');
      await nav('http://altro-qa-other.test:38943/zoom');
      await until(()=>p.evaluate(`location.hostname==='altro-qa-other.test' && document.readyState==='complete' && devicePixelRatio===${dpr}`));
      await nav('http://altro-qa.test:38943/page');
      await until(()=>p.evaluate(`location.pathname==='/page' && document.readyState==='complete' && devicePixelRatio===${enlarged}`));
      // Exercise diagnostics without emitting a real exception message to the host.
      await p.evaluate(`setTimeout(()=>{throw Error('QA')},0);setTimeout(()=>Promise.reject('QA'),0);true`);
      await run(`window.__TAURI_INTERNALS__.invoke('page_zoom',${JSON.stringify({id,direction:0})})`);
      await until(async () => (await p.evaluate('devicePixelRatio'))===dpr);
      console.log('PASS redirect, JS, cookies/storage, exactly one background link, page-only controller zoom and reset');
      await p.send('Runtime.evaluate',{userGesture:true,expression:`document.querySelector('#popup').click()`});
      await until(async () => (await snapshot()).activeTabId !== id);
      assert.equal(await until(async()=> (await targets()).some(t=>t.url.endsWith('/popup'))),true);
      console.log('PASS foreground popup');
      await run(`window.__TAURI_INTERNALS__.invoke('tab_select',${JSON.stringify({id})})`);
      // Test a real POST+cookie popup and its opener. URL replay as GET fails here.
      const posted = await p.send('Runtime.evaluate',{userGesture:true,expression:`(()=>{const f=document.createElement('form'); f.action='/authorize';f.method='post';f.target='qa_auth';const v=document.createElement('input');v.name='fixture';v.value='1';f.append(v);document.body.append(f);f.submit();})()`});
      assert.equal(posted.exceptionDetails,undefined);
      const auth = await connect(await until(async()=> (await targets()).find(t=>t.url.endsWith('/authorize'))));
      try { await until(()=>auth.evaluate(`document.title==='QA authorized' && window.opener?.document.querySelector('#link')!==null && !!window.opener`)); } finally {auth.close();}
      console.log('PASS POST, session cookie and same-origin popup opener');
    } finally { p.close(); }
  } else {
    const key = async (code,key,shiftKey=false) => run(`window.dispatchEvent(new KeyboardEvent('keydown',${JSON.stringify({ctrlKey:true,shiftKey,code,key,cancelable:true})}))`);
    const count = (await snapshot()).tabs.length;
    await key('KeyT','t'); await key('KeyT','t');
    await until(async () => (await snapshot()).tabs.length===count+2);
    await until(()=>run(`document.querySelectorAll('.tab').length===${count+2} && document.activeElement?.id==='omnibox'`));
    await c.send('Input.insertText',{text:'быстрый ввод'});
    await delay(300);
    assert.equal(await run(`document.querySelector('#omnibox').value`),'быстрый ввод');
    const list = (await snapshot()).tabs;
    for (const [code,keyName,shift,index] of [['Digit1','1',false,0],['Tab','Tab',true,list.length-1],['Tab','Tab',false,0],['Digit9','9',false,list.length-1],['Digit2','2',false,1]]) {
      await key(code,keyName,shift);
      await until(async () => (await snapshot()).activeTabId===list[index].id);
    }
    if (list.length < 8) { await key('Digit8','8'); await delay(200); assert.equal((await snapshot()).activeTabId,list[1].id); }
    console.log('PASS rapid new tabs, typing, cycle in both directions, numeric shortcuts');
  }
} finally { c.close(); }
