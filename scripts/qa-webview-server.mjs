// Local test fixtures only; neither listener is part of the browser binary.
import http from 'node:http';
import https from 'node:https';
import fs from 'node:fs';
import path from 'node:path';
const root = process.argv[2];
if (!root || !/^altro-qa-/.test(path.basename(root))) throw Error('Expected isolated QA directory');
const httpPort = Number(process.argv.slice(3).find(arg => arg.startsWith('--http-port='))?.split('=')[1] ?? 38943);
if (!Number.isInteger(httpPort) || httpPort < 1 || httpPort > 65535) throw Error('Invalid QA HTTP port');
if (!process.argv.includes('--http-only')) https.createServer({cert:fs.readFileSync(path.join(root,'tls.pem')),key:fs.readFileSync(path.join(root,'tls.key'))}, (req,res) => {
  if (req.url === '/interrupted') {
    res.writeHead(200, {'Content-Length':65536});
    res.write('QA partial package', () => res.destroy());
    return;
  }
  if (req.url === '/changed') {
    const bytes=fs.readFileSync(path.join(root,'next.exe'));
    bytes[bytes.length-1]^=1;
    res.writeHead(200, {'Content-Length':bytes.length}).end(bytes);
    return;
  }
  if (!['/next.exe','/latest.json'].includes(req.url)) { res.writeHead(404).end(); return; }
  const file = path.join(root,req.url.slice(1));
  if (!fs.existsSync(file)) { res.writeHead(404).end(); return; }
  res.writeHead(200, {'Content-Length':fs.statSync(file).size});
  fs.createReadStream(file).pipe(res);
}).listen(38941,'127.0.0.1');
let slowStatus = 'idle';
let shieldHits = {};
let cacheHits = 0;
const hotkeyTests = new Map(['primary', 'secondary', 'other'].map(name => [
  name, {marker:'A', documents:0, resources:[]},
]));
http.createServer((req,res) => {
  const hotkeyPath = /^\/hotkeys\/(primary|secondary|other)(?:\/(marker|log)|([.]js))?$/.exec(req.url);
  if (hotkeyPath) {
    const [, name, action, script] = hotkeyPath;
    const test = hotkeyTests.get(name);
    if (action === 'marker' && req.method === 'POST') {
      test.marker = 'B';
      res.writeHead(204).end();
    } else if (action === 'log' && req.method === 'GET') {
      res.writeHead(200, {'Content-Type':'application/json', 'Cache-Control':'no-store'});
      res.end(JSON.stringify(test));
    } else if (script && req.method === 'GET') {
      test.resources.push({marker:test.marker, cacheControl:req.headers['cache-control'] ?? null});
      res.writeHead(200, {'Content-Type':'text/javascript', 'Cache-Control':'public, max-age=3600'});
      res.end(`window.marker = ${JSON.stringify(test.marker)};`);
    } else if (!action && req.method === 'GET') {
      test.documents++;
      res.writeHead(200, {'Content-Type':'text/html; charset=utf-8', 'Cache-Control':'no-store'});
      res.end(`<!doctype html><title>Altro keyboard QA ${name}</title>
        <input id="typing" aria-label="Test input" style="width:95%;height:130px">
        <p>Click this page to test shortcuts.</p><script src="/hotkeys/${name}.js"></script>`);
    } else {
      res.writeHead(405).end();
    }
    return;
  }
  if (req.url === '/cached.css') {
    res.writeHead(200, {'Content-Type':'text/css', 'Cache-Control':'public, max-age=3600'});
    res.end('/* request ' + (++cacheHits) + ' */');
    return;
  }
  if (req.url === '/shield-hits') {
    res.writeHead(200, {'Content-Type':'application/json', 'Cache-Control':'no-store'});
    res.end(JSON.stringify(shieldHits));
    return;
  }
  if (req.url === '/shield') {
    shieldHits = {};
    res.writeHead(200, {'Content-Type':'text/html', 'Cache-Control':'no-store'});
    res.end(`<title>Altro Shield QA</title><div id="article">Story</div>
      <script src="/normal.js"></script><script src="/ads.bundle.js"></script>
      <script src="/fixture.beacon.min.js"></script>
      <script>
        if (!window.adLoaded) window.open('/unwanted');
        setTimeout(() => document.body.insertAdjacentHTML('beforeend',
          '<div id="banner" class="ad-banner-250x600">Banner</div>'), 300);
      </script>`);
    return;
  }
  const flag = new Map([['/normal.js','normalLoaded'], ['/ads.bundle.js','adLoaded'],
    ['/fixture.beacon.min.js','trackerLoaded']]).get(req.url);
  if (flag) {
    shieldHits[flag] = (shieldHits[flag] || 0) + 1;
    res.writeHead(200, {'Content-Type':'text/javascript', 'Cache-Control':'no-store'});
    res.end('window.' + flag + '=true');
    return;
  }
  if (req.url === '/slow-status') { res.end(slowStatus); return; }
  if (req.url === '/slow-page') {
    slowStatus = 'loading';
    const timer = setTimeout(() => {
      slowStatus = 'finished';
      res.end('<title>Unexpected finish</title>');
    }, 20000);
    res.on('close', () => {
      clearTimeout(timer);
      if (!res.writableEnded) slowStatus = 'cancelled';
    });
    return;
  }
  if (req.url === '/icon-page') {
    res.writeHead(200, {'Content-Type':'text/html; charset=utf-8'});
    res.end('<title>Altro · Тест иконки</title><link rel="icon" href="/mark.svg"><a href="/slow-page">Wait</a>');
    return;
  }
  if (req.url === '/mark.svg') {
    res.writeHead(200, {'Content-Type':'image/svg+xml'});
    res.end('<svg xmlns="http://www.w3.org/2000/svg" width="32" height="32"><circle cx="16" cy="16" r="13" fill="black"/></svg>');
    return;
  }
  if (req.url === '/start') { res.writeHead(302,{Location:'/page'}).end(); return; }
  if (req.url === '/missing') { res.writeHead(404).end('QA missing'); return; }
  if (req.url === '/authorize') {
    let data = '';
    req.on('data', chunk => { if (data.length < 1024) data += chunk; });
    req.on('end', () => {
      const valid = req.method === 'POST' && data === 'fixture=1' && /(?:^|; )qa=1(?:;|$)/.test(req.headers.cookie || '');
      res.writeHead(valid ? 200 : 403, {'Content-Type':'text/html'}).end(valid ? '<title>QA authorized</title>' : '<title>QA denied</title>');
    });
    return;
  }
  if (req.url === '/download') { res.writeHead(200,{'Content-Disposition':'attachment; filename="altro-qa.txt"'}).end('Altro QA'); return; }
  res.writeHead(200,{'Content-Type':'text/html; charset=utf-8','Set-Cookie':'qa=1; SameSite=Lax'});
  res.end(`<title>Altro QA</title><script>localStorage.setItem('qa','1')</script><a id="link" href="/other">Background link</a> <a id="popup" target="_blank" href="/popup">Foreground link</a><img src="/missing">`);
}).listen(httpPort,'127.0.0.1');
