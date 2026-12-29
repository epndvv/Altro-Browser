// Node 22+. Use an already-running isolated Altro build with
// ALTRO_QA_PROFILE=<32 lowercase hex> and --remote-debugging-port=38942.
// Run qa-webview-server.mjs in HTTP-only mode on its default port first.
import assert from 'node:assert/strict';
import { randomUUID } from 'node:crypto';
import { once } from 'node:events';
import { setTimeout as delay } from 'node:timers/promises';

const profile = process.env.ALTRO_QA_PROFILE;
assert.match(profile ?? '', /^[0-9a-f]{32}$/, 'Set ALTRO_QA_PROFILE to the running QA profile ID');

const endpoint = 'http://127.0.0.1:38942/json/list';
const bootstrap = 'http://127.0.0.1:38943/shield-youtube-bootstrap?' + randomUUID();
const watch = 'https://www.youtube.com/watch?v=altrotest01';
const spa = 'https://www.youtube.com/watch?v=altrotest02';
const playerApi = 'https://www.youtube.com/youtubei/v1/player';
const adsApi = 'https://www.youtube.com/api/stats/ads?x=1';
const siteSwitch = '.shield-panel [aria-label="Защита сайта"]';

async function until(read, description, timeout = 15_000) {
  const deadline = performance.now() + timeout;
  let lastError;
  do {
    try {
      const value = await read();
      if (value) return value;
    } catch (error) {
      lastError = error;
    }
    await delay(80);
  } while (performance.now() < deadline);
  throw Error('Timed out waiting for ' + description, { cause: lastError });
}

function targetFor(matches) {
  return until(async () => {
    const response = await fetch(endpoint, { redirect: 'error', signal: AbortSignal.timeout(2_000) });
    assert.ok(response.ok, 'CDP discovery request failed');
    return (await response.json()).find(target => target.type === 'page' && matches(target));
  }, 'WebView2 debugger target');
}

async function connect(target) {
  const address = new URL(target.webSocketDebuggerUrl);
  assert.equal(address.origin, 'ws://127.0.0.1:38942', 'CDP must stay on loopback');
  const socket = new WebSocket(address);
  const pending = new Map();
  const handlers = new Map();
  let sequence = 0;
  socket.addEventListener('message', event => {
    const message = JSON.parse(event.data);
    if (message.method) {
      handlers.get(message.method)?.(message.params);
      return;
    }
    const waiter = pending.get(message.id);
    if (message.error) {
      waiter?.reject(Error(message.error.message));
    } else {
      waiter?.resolve(message.result);
    }
  });
  socket.addEventListener('close', () => {
    for (const waiter of pending.values()) waiter.reject(Error('CDP connection closed'));
  });
  try {
    await once(socket, 'open', { signal: AbortSignal.timeout(5_000) });
  } catch (error) {
    socket.close();
    throw error;
  }

  async function send(method, params = {}) {
    const id = ++sequence;
    let timer;
    try {
      return await new Promise((resolve, reject) => {
        timer = setTimeout(() => reject(Error('CDP timed out: ' + method)), 8_000);
        pending.set(id, { resolve, reject });
        socket.send(JSON.stringify({ id, method, params }));
      });
    } finally {
      clearTimeout(timer);
      pending.delete(id);
    }
  }

  return {
    send,
    on: (method, callback) => handlers.set(method, callback),
    close: () => socket.close(),
    async evaluate(expression) {
      const reply = await send('Runtime.evaluate', { expression, awaitPromise: true, returnByValue: true });
      if (reply.exceptionDetails) {
        throw Error(reply.exceptionDetails.exception?.description ?? reply.exceptionDetails.text);
      }
      return reply.result.value;
    },
  };
}

async function click(client, selector) {
  const point = await until(() => client.evaluate(`(() => {
    const button = document.querySelector(${JSON.stringify(selector)});
    if (!button || button.disabled) return;
    button.scrollIntoView({ block: 'center' });
    const rect = button.getBoundingClientRect();
    const x = rect.left + rect.width / 2;
    const y = rect.top + rect.height / 2;
    if (button.contains(document.elementFromPoint(x, y))) return { x, y };
  })()`), 'clickable UI element ' + selector);
  for (const type of ['mousePressed', 'mouseReleased']) {
    await client.send('Input.dispatchMouseEvent', {
      type, ...point, button: 'left', buttons: type === 'mousePressed' ? 1 : 0, clickCount: 1,
    });
  }
}

function initFixture() {
  const player = document.querySelector('#movie_player');
  const video = document.querySelector('video');
  const canvas = document.querySelector('canvas');
  const context = canvas.getContext('2d');
  const controls = document.querySelector('#fixture-ad-controls');
  const slots = document.querySelector('#fixture-ad-slots');
  let frame = 0;
  const draw = () => {
    context.fillStyle = frame++ % 2 ? '#0b7399' : '#007a4c';
    context.fillRect(0, 0, canvas.width, canvas.height);
  };
  draw();
  video.srcObject = canvas.captureStream(25);
  setInterval(draw, 40);
  document.querySelector('#fixture-play').addEventListener('click', () => void video.play());

  const fixture = window.altroYoutubeFixture = {
    generation: 0,
    skipClicks: 0,
    disabledAttempts: 0,
    outsideClicks: 0,
    showAd(disabled = false) {
      fixture.generation++;
      player.classList.add('ad-showing');
      slots.innerHTML = '<ytd-ad-slot-renderer>Video ad slot</ytd-ad-slot-renderer>' +
        '<ytd-in-feed-ad-layout-renderer>In-feed ad slot</ytd-in-feed-ad-layout-renderer>';
      const button = document.createElement('button');
      button.className = 'ytp-skip-ad-button';
      button.textContent = 'Skip ad';
      button.disabled = disabled;
      if (disabled) {
        button.click = () => {
          fixture.disabledAttempts++;
          HTMLButtonElement.prototype.click.call(button);
        };
      }
      button.addEventListener('click', () => {
        fixture.skipClicks++;
        player.classList.remove('ad-showing');
      });
      controls.replaceChildren(button);
    },
  };
  document.querySelector('#outside-skip').addEventListener('click', () => fixture.outsideClicks++);
  fixture.showAd();
}

function fixtureDocument(serial) {
  return `<!doctype html>
    <html lang="en" data-fixture-document="${serial}">
    <meta charset="utf-8">
    <title>Altro YouTube Shield QA</title>
    <link rel="icon" href="data:,">
    <style>
      ytd-ad-slot-renderer, ytd-in-feed-ad-layout-renderer, ytd-video-renderer {
        display: block;
        margin: 4px;
      }
      #fixture-ad-controls button { display: none; }
      #movie_player.ad-showing #fixture-ad-controls button { display: inline-block; }
    </style>
    <div id="movie_player">
      <video width="240" height="135" muted autoplay playsinline></video>
      <div id="fixture-ad-controls"></div>
    </div>
    <canvas width="96" height="54" hidden></canvas>
    <button id="fixture-play">Play test video</button>
    <button class="ytp-skip-ad-button" id="outside-skip">Ordinary button</button>
    <ytd-video-renderer>Ordinary recommended video</ytd-video-renderer>
    <div id="fixture-ad-slots"></div>
    <script>(${initFixture.toString()})()</script>
    </html>`;
}

async function intercept(page) {
  let serial = 0;
  let failure;
  const answered = { document: 0, player: 0, ads: 0 };
  const rejected = new Set();
  page.on('Fetch.requestPaused', params => {
    respond(params).catch(error => { failure ??= error; });
  });

  async function respond({ requestId, request, resourceType }) {
    const { method, url } = request;
    let content;
    let contentType;
    let responseKind;
    if (method === 'GET' && resourceType === 'Document' && (url === watch || url === spa)) {
      content = fixtureDocument(++serial);
      contentType = 'text/html; charset=utf-8';
      responseKind = 'document';
    } else if (method === 'POST' && url === playerApi) {
      content = '{"playabilityStatus":{"status":"OK"},"fixture":"ordinary-player"}';
      contentType = 'application/json';
      responseKind = 'player';
    } else if (method === 'GET' && url === adsApi) {
      content = '{"fixture":"unblocked-ad-request"}';
      contentType = 'application/json';
      responseKind = 'ads';
    } else {
      rejected.add(url);
      await page.send('Fetch.failRequest', { requestId, errorReason: 'BlockedByClient' });
      return;
    }

    await page.send('Fetch.fulfillRequest', {
      requestId,
      responseCode: 200,
      responseHeaders: [
        { name: 'Content-Type', value: contentType },
        { name: 'Cache-Control', value: 'no-store' },
        {
          name: 'Content-Security-Policy',
          value: "default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; img-src data:; connect-src 'self'; media-src blob:",
        },
      ],
      body: Buffer.from(content).toString('base64'),
    });
    answered[responseKind]++;
  }

  await page.send('Network.enable');
  await page.send('Network.setCacheDisabled', { cacheDisabled: true });
  await page.send('Network.setBypassServiceWorker', { bypass: true });
  await page.send('Fetch.enable', { patterns: [{ urlPattern: '*', requestStage: 'Request' }] });
  return {
    answered,
    rejected,
    verify() {
      if (failure) throw failure;
    },
  };
}

const c = await connect(await targetFor(target => /^https?:\/\/tauri\.localhost\//.test(target.url)));
let page;
let tab;
async function testShield() {
  const invoke = (name, args = {}) =>
    c.evaluate(`window.__TAURI_INTERNALS__.invoke(${JSON.stringify(name)}, ${JSON.stringify(args)})`);
  const identifier = await until(() =>
    c.evaluate("window.__TAURI_INTERNALS__?.invoke('plugin:app|identifier')"), 'Altro identifier');
  assert.equal(identifier, 'com.altro.altro-qa-' + profile, 'Refusing to run against a different profile');
  const start = await fetch(bootstrap, { redirect: 'error', signal: AbortSignal.timeout(2_000) });
  assert.ok(start.ok, 'Start the local HTTP fixture server on port 38943');
  await start.text();

  if ((await invoke('import_sources', { first: true })) !== null) {
    await until(() => c.evaluate("!!document.querySelector('dialog.welcome[open]')"), 'QA welcome dialog');
    await c.evaluate("document.querySelector('dialog.welcome').dispatchEvent(new Event('cancel', { cancelable: true }))");
    await until(() => c.evaluate("!document.querySelector('dialog.welcome')"), 'dismissed QA welcome dialog');
  }

  const fresh = await invoke('tab_new', { private: true, input: bootstrap });
  tab = fresh.activeTabId;
  assert.ok(fresh.tabs.some(item => item.id === tab && item.private), 'Expected a private fixture tab');
  page = await connect(await targetFor(target => target.url === bootstrap));
  await until(() => page.evaluate(`location.href === ${JSON.stringify(bootstrap)} &&
    document.readyState === 'complete' && document.title === 'Altro QA'`), 'loopback fixture document');
  await page.evaluate(`(() => {
    const node = document.createElement('div');
    node.id = 'movie_player';
    node.className = 'ad-showing';
    node.innerHTML = '<button class="ytp-skip-ad-button">Ordinary button</button>';
    node.firstChild.onclick = () => window.unexpectedClick = true;
    document.body.append(node);
    document.dispatchEvent(new Event('yt-navigate-finish'));
  })()`);
  await delay(350);
  assert.equal(await page.evaluate('!!window.unexpectedClick'), false);
  console.log('PASS matching player controls on an unrelated origin were untouched');
  const fixture = await intercept(page);

  const read = () => page.evaluate(`(() => {
    const fixture = window.altroYoutubeFixture;
    if (!fixture) return null;
    const visible = selector => {
      const node = document.querySelector(selector);
      return !!node?.getClientRects().length && getComputedStyle(node).visibility === 'visible';
    };
    const video = document.querySelector('video');
    return {
      url: location.href,
      document: Number(document.documentElement.dataset.fixtureDocument),
      generation: fixture.generation,
      skipClicks: fixture.skipClicks,
      disabledAttempts: fixture.disabledAttempts,
      outsideClicks: fixture.outsideClicks,
      adShowing: document.querySelector('#movie_player').classList.contains('ad-showing'),
      playerSkip: visible('#movie_player .ytp-skip-ad-button'),
      slot: visible('ytd-ad-slot-renderer'),
      feed: visible('ytd-in-feed-ad-layout-renderer'),
      ordinary: visible('ytd-video-renderer'),
      outside: visible('#outside-skip'),
      time: video.currentTime,
      videoWidth: video.videoWidth,
      paused: video.paused,
    };
  })()`);
  async function expectState(predicate, description) {
    let latest;
    try {
      return await until(async () => {
        fixture.verify();
        latest = await read();
        return latest && predicate(latest) && latest;
      }, description);
    } catch (error) {
      fixture.verify();
      throw Error(`${error.message}; last fixture state: ${JSON.stringify(latest)}`, { cause: error });
    }
  }

  const assertControls = state => {
    assert.ok(state.ordinary && state.outside, 'Ordinary controls and recommendations must stay visible');
    assert.equal(state.outsideClicks, 0, 'Shield clicked an ordinary button outside the player');
    assert.equal(state.disabledAttempts, 0, 'Shield tried to click the disabled skip control');
  };
  const hiddenAndSkipped = (state, generation, url) =>
    state.url === url && state.generation === generation && state.skipClicks === generation &&
    !state.slot && !state.feed && !state.adShowing && !state.playerSkip;
  async function playbackAfter(time) {
    const state = await expectState(state =>
      state.time > time + 0.25 && !state.paused && state.videoWidth > 0, 'advancing video frames');
    assertControls(state);
    return state;
  }
  async function probeNetwork() {
    return page.evaluate(`Promise.all([
      fetch('/youtubei/v1/player', {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ videoId: new URL(location.href).searchParams.get('v') }),
      }),
      fetch('/api/stats/ads?x=1'),
    ]).then(responses => Promise.all(responses.map(async response => ({
      status: response.status, text: await response.text(),
    }))))`);
  }
  function assertOrdinaryResponse(response) {
    assert.equal(response.status, 200);
    assert.equal(JSON.parse(response.text).fixture, 'ordinary-player');
  }

  // Keep the only network-mediated document isolated in this private target.
  await page.evaluate(`void setTimeout(() => location.href = ${JSON.stringify(watch)}, 0)`);
  const initial = await expectState(state => hiddenAndSkipped(state, 1, watch), 'initial ad removal and skip');
  assertControls(initial);
  await click(page, '#fixture-play');
  const playing = await playbackAfter(initial.time);

  // Use only in an isolated runtime where this host cannot reach the real site.
  if (process.argv.includes('--native-network')) {
    assert.ok(process.env.WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS?.includes('MAP www.youtube.com ~NOTFOUND'));
    await page.send('Fetch.disable');
    const status = await page.evaluate("fetch('/api/stats/ads?x=1').then(r=>r.status)");
    assert.equal(status, 204);
    assert.ok((await invoke('shield_status', { id: tab })).counts.ads > 0);
    console.log('PASS WebView2 intercepted and counted the ad request without CDP fulfillment');
    return;
  }

  const [enabledPlayer, enabledAds] = await probeNetwork();
  assertOrdinaryResponse(enabledPlayer);
  if (enabledAds.status === 204) {
    assert.equal(enabledAds.text, '');
    assert.ok((await invoke('shield_status', { id: tab })).counts.ads > 0);
    console.log('PASS Shield returned 204 for the ad request and allowed the ordinary player request');
  } else {
    assert.equal(enabledAds.status, 200);
    assert.equal(JSON.parse(enabledAds.text).fixture, 'unblocked-ad-request');
    console.log('INCONCLUSIVE network blocking: CDP fulfilled the enabled ad request; run the native network check separately');
  }

  await page.evaluate(`(() => {
    history.pushState({}, '', ${JSON.stringify(spa)});
    document.dispatchEvent(new Event('yt-navigate-finish', { bubbles: true }));
    window.altroYoutubeFixture.showAd();
  })()`);
  const afterSpa = await expectState(state => hiddenAndSkipped(state, 2, spa), 'SPA ad removal and skip');
  assert.equal(afterSpa.document, initial.document, 'SPA unexpectedly replaced the document');
  assertControls(afterSpa);
  await playbackAfter(Math.max(playing.time, afterSpa.time));

  await page.evaluate('window.altroYoutubeFixture.showAd(true)');
  const disabled = await expectState(state => state.generation === 3 && !state.slot && !state.feed &&
    state.adShowing && state.playerSkip, 'disabled skip control with hidden ad slots');
  await playbackAfter(disabled.time);
  const untouched = await read();
  assertControls(untouched);
  assert.equal(untouched.skipClicks, 2);
  assert.ok(untouched.adShowing && untouched.playerSkip);
  console.log('PASS DOM ad slots and skip on initial load and SPA, disabled control untouched, video advancing');

  await click(c, '.shield-button[aria-expanded="false"]');
  await until(() => c.evaluate(`document.querySelector(${JSON.stringify(siteSwitch)})?.getAttribute('aria-checked') === 'true'`),
    'enabled Shield site switch');
  await click(c, siteSwitch);
  await until(() => c.evaluate(`document.querySelector(${JSON.stringify(siteSwitch)})?.getAttribute('aria-checked') === 'false'`),
    'disabled Shield site switch');
  await click(c, '.shield-reload');

  const reloaded = await expectState(state => state.url === spa && state.document > initial.document &&
    state.generation === 1 && state.slot && state.feed && state.adShowing && state.playerSkip,
    'reloaded ad fixture with Shield disabled');
  await click(page, '#fixture-play');
  await playbackAfter(reloaded.time);
  const [disabledPlayer, disabledAds] = await probeNetwork();
  assertOrdinaryResponse(disabledPlayer);
  assert.equal(disabledAds.status, 200);
  assert.equal(JSON.parse(disabledAds.text).fixture, 'unblocked-ad-request');
  const visible = await read();
  assertControls(visible);
  assert.ok(visible.slot && visible.feed && visible.adShowing && visible.playerSkip);
  assert.equal(visible.skipClicks, 0);
  assert.equal((await invoke('shield_status', { id: tab })).enabled, false);
  assert.equal(fixture.answered.document, 2);
  fixture.verify();
  console.log('PASS Shield site switch and reload restored fixture ads and left the skip button untouched');
  console.log('Local CDP responses', fixture.answered, 'rejected other requests', [...fixture.rejected]);
}

try {
  await testShield();
} finally {
  // Close the private tab before detaching its request interception.
  try {
    if (tab) await c.evaluate(`window.__TAURI_INTERNALS__.invoke('tab_close', { id: ${JSON.stringify(tab)} })`);
  } finally {
    page?.close();
    c.close();
  }
}
