// Node 22+. Run against an already-running isolated Altro build with
// ALTRO_QA_PROFILE=<32 lowercase hex> and --remote-debugging-port=38942.
import assert from 'node:assert/strict';
import { createHash, randomBytes } from 'node:crypto';
import { once } from 'node:events';
import { lstat, readFile, realpath, unlink } from 'node:fs/promises';
import { createServer } from 'node:http';
import { basename, isAbsolute, normalize } from 'node:path';
import { setTimeout as delay } from 'node:timers/promises';

const profile = process.env.ALTRO_QA_PROFILE;
assert.match(profile ?? '', /^[0-9a-f]{32}$/, 'Set ALTRO_QA_PROFILE to the running QA profile ID');
const expectedIdentifier = 'com.altro.altro-qa-' + profile;
const debuggerOrigin = 'http://127.0.0.1:38942';
const runId = randomBytes(16).toString('hex');
const transferSize = 4 * 1024 * 1024;
const chunkSize = 16 * 1024;
const terminal = new Set(['completed', 'failed', 'cancelled']);
const hash = data => createHash('sha256').update(data).digest('hex');

async function until(read, description, timeout = 20_000) {
  const deadline = performance.now() + timeout;
  do {
    const result = await read();
    if (result) return result;
    await delay(50);
  } while (performance.now() < deadline);
  throw Error('Timed out waiting for ' + description);
}

async function targetFor(matches) {
  return until(async () => {
    const response = await fetch(debuggerOrigin + '/json/list', {
      redirect: 'error',
      signal: AbortSignal.timeout(2_000),
    }).catch(() => null);
    if (!response?.ok) return null;
    return (await response.json()).find(matches);
  }, 'WebView2 debugger target');
}

async function connect(target) {
  const url = new URL(target.webSocketDebuggerUrl);
  assert.equal(url.origin, 'ws://127.0.0.1:38942', 'CDP must stay on the loopback debugger');
  const socket = new WebSocket(url);
  const pending = new Map();
  let nextId = 0;
  socket.addEventListener('message', event => {
    const reply = JSON.parse(event.data);
    const waiter = pending.get(reply.id);
    if (!waiter) return;
    if (reply.error) waiter.reject(Error(reply.error.message));
    else waiter.resolve(reply.result);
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
  async function send(method, params) {
    const id = ++nextId;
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
    async evaluate(expression) {
      const result = await send('Runtime.evaluate', {
        expression, awaitPromise: true, returnByValue: true,
      });
      if (result.exceptionDetails) {
        throw Error(result.exceptionDetails.exception?.description ?? result.exceptionDetails.text);
      }
      return result.result.value;
    },
    close: () => socket.close(),
  };
}

async function clickFixture(page, pageUrl, name) {
  const { x, y } = await until(() => page.evaluate(`(() => {
    if (location.href !== ${JSON.stringify(pageUrl)} || document.readyState !== 'complete') return null;
    const element = document.getElementById(${JSON.stringify(name)});
    if (!element) return null;
    element.scrollIntoView({ block: 'center' });
    const rect = element.getBoundingClientRect();
    const x = rect.left + rect.width / 2;
    const y = rect.top + rect.height / 2;
    if (document.elementFromPoint(x, y) !== element) return null;
    return { x, y };
  })()`), 'clickable QA fixture ' + name);
  for (const type of ['mousePressed', 'mouseReleased']) {
    await page.send('Input.dispatchMouseEvent', {
      type, x, y, button: 'left', buttons: type === 'mousePressed' ? 1 : 0, clickCount: 1,
    });
  }
}

function fixture(name, { ranges = true, held = false, method = 'GET', onceOnly = false } = {}) {
  return {
    name, ranges, held, method, onceOnly,
    fileName: `altro-qa-${runId}-${name}.bin`,
    route: `/qa/${runId}/${name}`,
    data: randomBytes(transferSize),
    requests: [],
    active: 0,
    activeRanges: 0,
    peakRanges: 0,
    peakBodies: 0,
  };
}

function respond(test, req, res) {
  const size = test.data.length;
  const etag = `"${runId}-${test.name}"`;
  const previousGet = test.requests.some(request => request.method === 'GET');
  const request = {
    method: req.method, range: req.headers.range, status: 200,
    hasCookie: Boolean(req.headers.cookie), hasReferrer: Boolean(req.headers.referer),
  };
  test.requests.push(request);
  const reject = status => { request.status = status; res.writeHead(status).end(); };
  if (req.method !== test.method && !(test.method === 'GET' && req.method === 'HEAD')) {
    reject(405);
    return;
  }
  if (test.name === 'session' && !req.headers.cookie?.includes('qa_session=' + runId)) {
    reject(401);
    return;
  }
  if (test.onceOnly && req.method === 'GET' && previousGet) {
    reject(403);
    return;
  }

  let start = 0;
  let end = size - 1;
  const headers = {
    'Cache-Control': 'no-store',
    'Content-Type': 'application/octet-stream',
    'Content-Disposition': `attachment; filename="${test.fileName}"`,
    ...(test.name === 'unversioned' ? {} : { ETag: etag }),
    ...(test.ranges ? { 'Accept-Ranges': 'bytes' } : {}),
  };
  if (test.ranges && request.range && (!req.headers['if-range'] || req.headers['if-range'] === etag)) {
    const bounds = /^bytes=(\d+)-(\d*)$/.exec(request.range);
    if (!bounds || +bounds[1] >= size || (bounds[2] && +bounds[2] < +bounds[1])) {
      request.status = 416;
      res.writeHead(416, { 'Content-Range': `bytes */${size}` }).end();
      return;
    }
    start = +bounds[1];
    end = bounds[2] ? Math.min(+bounds[2], end) : end;
    request.status = 206;
    headers['Content-Range'] = `bytes ${start}-${end}/${size}`;
  }
  const length = end - start + 1;
  res.writeHead(request.status, { ...headers, 'Content-Length': length });
  if (req.method === 'HEAD') { res.end(); return; }
  if (length === 1) { res.end(test.data.subarray(start, end + 1)); return; }
  res.flushHeaders();
  test.active++;
  test.peakBodies = Math.max(test.peakBodies, test.active);
  if (request.status === 206) {
    test.activeRanges++;
    test.peakRanges = Math.max(test.peakRanges, test.activeRanges);
  }
  let cursor = start;
  const tick = setInterval(() => {
    if ((test.held && cursor - start >= 2 * chunkSize) || res.writableNeedDrain) return;
    const next = Math.min(cursor + chunkSize, end + 1);
    const data = test.data.subarray(cursor, next);
    cursor = next;
    if (cursor === end + 1) { clearInterval(tick); res.end(data); }
    else res.write(data);
  }, 9);
  res.once('close', () => {
    clearInterval(tick);
    test.active--;
    if (request.status === 206) test.activeRanges--;
  });
}

const tests = [
  fixture('parallel'),
  fixture('pause', { held: true }),
  fixture('cancel', { held: true }),
  fixture('single', { ranges: false }),
  fixture('post', { method: 'POST' }),
  fixture('once', { onceOnly: true }),
  fixture('session'),
  fixture('unversioned'),
  fixture('private'),
];
const routes = new Map(tests.map(test => [test.route, test]));
const server = createServer((req, res) => {
  if (req.url === `/qa/${runId}`) {
    const links = tests.map(test => test.method === 'POST'
      ? `<form action="${test.route}" method="post"><input type="hidden" name="fixture" value="export"><button id="${test.name}">Export</button></form>`
      : `<p><a id="${test.name}" href="${test.route}">${test.name}</a></p>`);
    res.writeHead(200, {
      'Content-Type': 'text/html; charset=utf-8', 'Cache-Control': 'no-store',
      'Set-Cookie': 'qa_session=' + runId + '; HttpOnly; SameSite=Lax; Path=/qa/' + runId,
    });
    res.end('<!doctype html><title>Altro download QA</title>' + links.join(''));
    return;
  }
  const test = routes.get(req.url);
  if (!test) { res.writeHead(404).end(); return; }
  if (req.method === 'POST') {
    let body = '';
    req.setEncoding('utf8');
    req.on('data', chunk => {
      if (body.length < 128) body += chunk.slice(0, 128 - body.length);
    });
    req.on('end', () => { test.postData = body; respond(test, req, res); });
    return;
  }
  respond(test, req, res);
});

function safePath(test, entry) {
  assert.equal(entry.url, test.url);
  assert.equal(entry.fileName, test.fileName);
  const path = normalize(entry.path ?? '');
  assert.ok(isAbsolute(path) && !path.startsWith('\\\\'), 'Expected a local absolute download path');
  assert.equal(basename(path), test.fileName);
  return path;
}

async function regularFile(path) {
  const info = await lstat(path).catch(error => {
    if (error.code !== 'ENOENT') throw error;
  });
  if (info) {
    assert.ok(info.isFile() && !info.isSymbolicLink(), 'Expected a regular QA download file');
    const resolved = await realpath(path);
    assert.ok(!resolved.startsWith('\\\\'), 'QA file resolved to a network path');
    assert.equal(basename(resolved), basename(path), 'QA file resolved to a different name');
  }
  return info;
}

async function cleanup(test, find, invoke) {
  const entry = await find(test);
  if (!entry) { test.held = false; return; }
  try {
    if (!terminal.has(entry.state) || (entry.state === 'failed' && entry.canResume)) {
      await invoke('download_cancel', { id: entry.id });
    }
  } finally {
    test.held = false;
  }
  await until(() => test.active === 0, 'QA HTTP responses to close', 5_000);
  const path = safePath(test, await find(test) ?? entry);
  for (const candidate of [path, path + '.part', path + '.crdownload']) {
    if (await regularFile(candidate)) await unlink(candidate);
  }
  await invoke('downloads_remove', { id: entry.id });
}

const chrome = await connect(await targetFor(t => /^https?:\/\/tauri\.localhost\//.test(t.url)));
const invoke = (command, args = {}) => chrome.evaluate(
  `window.__TAURI_INTERNALS__?.invoke(${JSON.stringify(command)}, ${JSON.stringify(args)})`,
);
const find = async test => (await invoke('snapshot')).downloads.find(entry => entry.url === test.url);

async function waitFor(test, condition, description) {
  return until(async () => {
    const entry = await find(test);
    if (!entry) return false;
    if (condition(entry)) return entry;
    assert.ok(!terminal.has(entry.state),
      `${test.name}: ${entry.state} (${entry.failureReason ?? 'no failure reason'}) while waiting for ${description}`);
    return false;
  }, `${test.name} ${description}`);
}

async function waitForStablePause(test) {
  // The command sets "paused" before the workers publish their final byte count.
  let bytes;
  let stableSince;
  return waitFor(test, entry => {
    if (test.active || entry.state !== 'paused' || !entry.canResume) {
      stableSince = undefined;
      return false;
    }
    if (stableSince === undefined || bytes !== entry.receivedBytes) {
      bytes = entry.receivedBytes;
      stableSince = performance.now();
    }
    return performance.now() - stableSince >= 500;
  }, 'idle workers and stable paused progress');
}

let page;
let tabId;
let failures = 0;
try {
  assert.equal(await until(() => invoke('plugin:app|identifier'), 'Altro identifier'), expectedIdentifier);
  server.listen(0, '127.0.0.1');
  await once(server, 'listening');
  const origin = 'http://127.0.0.1:' + server.address().port;
  const pageUrl = origin + '/qa/' + runId;
  const tab = await invoke('tab_new', { input: pageUrl });
  tabId = tab.tabs.find(entry => entry.url === pageUrl)?.id;
  assert.ok(tabId, 'Altro must open the QA site in a new tab');
  const normalTarget = await targetFor(target => target.url === pageUrl);
  page = await connect(normalTarget);
  for (const test of tests) {
    test.url = origin + test.route;
    const started = performance.now();
    let error;
    let verifiedSpeed;
    try {
      assert.equal(await find(test), undefined, 'Test URL must be new to the QA profile');
      if (test.name === 'private') {
        page.close();
        await invoke('tab_close', { id: tabId });
        const privateTab = await invoke('tab_new', { input: pageUrl, private: true });
        tabId = privateTab.tabs.find(entry => entry.url === pageUrl && entry.private)?.id;
        assert.ok(tabId, 'Expected a separate private tab');
        page = await connect(await targetFor(target => target.url === pageUrl && target.id !== normalTarget.id));
      }
      await clickFixture(page, pageUrl, test.name);
      if (test.held) {
        const active = await waitFor(test, entry => entry.state === 'active' && entry.receivedBytes > 0
          && test.peakRanges >= 2, 'active progress on concurrent ranges');
        if (test.name === 'pause') {
          await invoke('download_pause', { id: active.id });
          test.held = false;
          const paused = await waitForStablePause(test);
          assert.ok(paused.receivedBytes >= active.receivedBytes && paused.receivedBytes < test.data.length);
          await delay(250);
          const stillPaused = await find(test);
          assert.equal(stillPaused.state, 'paused');
          assert.equal(stillPaused.receivedBytes, paused.receivedBytes);
          assert.equal(test.active, 0);
          const requestsBeforeResume = test.requests.length;
          await invoke('download_resume', { id: active.id });
          await until(() => test.requests.length > requestsBeforeResume, 'resume requests');
        } else {
          await invoke('download_cancel', { id: active.id });
          test.held = false;
          const cancelled = await waitFor(test, entry => entry.state === 'cancelled', 'cancelled state');
          await until(() => test.active === 0, 'workers to stop after cancellation');
          const path = safePath(test, cancelled);
          await until(async () => !(await regularFile(path + '.part')) &&
            !(await regularFile(path + '.crdownload')), 'temporary download to be removed');
          assert.equal(await regularFile(path), undefined, 'Cancel must leave no final file');
        }
      }
      if (test.name !== 'cancel') {
        const entry = await waitFor(test, item => item.state === 'completed', 'completion');
        const seconds = (performance.now() - started) / 1_000;
        const path = safePath(test, entry);
        assert.ok(await regularFile(path), 'Completed file does not exist');
        assert.equal(entry.receivedBytes, test.data.length);
        assert.equal(entry.totalBytes, test.data.length);
        assert.equal(entry.progress, 100);
        assert.equal(hash(await readFile(path)), hash(test.data), 'Downloaded SHA-256 differs');
        verifiedSpeed = (test.data.length / seconds / 1024 / 1024).toFixed(2) + ' MiB/s verified';
      }
      if (test.name === 'parallel') {
        assert.ok(test.peakRanges >= 2, 'Expected concurrent 206 responses');
        assert.ok(test.requests[0].hasCookie, 'Native request must carry the test HttpOnly cookie');
        assert.ok(test.requests.filter(r => r.range).every(r => !r.hasCookie && !r.hasReferrer),
          'The probing client and workers must not copy session cookies or the referring page');
      }
      if (test.name === 'session') {
        assert.deepEqual(test.requests.map(r => [r.status, r.hasCookie]), [[200, true], [401, false]]);
      }
      if (test.name === 'unversioned' || test.name === 'private') {
        assert.deepEqual(test.requests.map(r => r.status), [200], 'Expected native-only download');
      }
      if (test.name === 'single') {
        assert.equal(test.peakRanges, 0);
        assert.equal(test.peakBodies, 1, 'Expected one active response without Range support');
      }
      if (test.name === 'post') {
        assert.equal(test.postData, 'fixture=export');
        assert.deepEqual(test.requests.map(request => request.method), ['POST']);
      }
      if (test.name === 'once') {
        assert.equal(test.requests.filter(request => request.method === 'GET' && request.status === 200).length, 1);
      }
    } catch (failure) {
      error = failure;
    }
    try { await cleanup(test, find, invoke); }
    catch (failure) { error = error ? Error(error.message + '; cleanup: ' + failure.message) : failure; }
    const counts = Object.create(null);
    for (const request of test.requests) {
      const key = request.method + '/' + request.status;
      counts[key] = (counts[key] ?? 0) + 1;
    }
    const metrics = `${test.requests.length} requests ${JSON.stringify(counts)}, peak 206=${test.peakRanges}`
      + (verifiedSpeed ? ', ' + verifiedSpeed : '');
    if (error) {
      failures++;
      console.error(`FAIL ${test.name}: ${error.message} (${metrics})`);
    } else {
      console.log(`PASS ${test.name}: ${metrics}`);
    }
  }
  console.log(`${tests.length - failures}/${tests.length} download scenarios passed`);
  if (failures) process.exitCode = 1;
} finally {
  page?.close();
  try {
    if (tabId) await invoke('tab_close', { id: tabId });
  } finally {
    chrome.close();
    if (server.listening) {
      server.close();
      server.closeAllConnections();
      await once(server, 'close');
    }
  }
}
