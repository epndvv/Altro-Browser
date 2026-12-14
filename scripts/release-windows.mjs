import { spawnSync } from 'node:child_process';
import { copyFileSync, existsSync, mkdirSync, mkdtempSync, readFileSync, renameSync, rmdirSync, writeFileSync } from 'node:fs';
import { homedir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = fileURLToPath(new URL('../', import.meta.url));
const readJson = file => JSON.parse(readFileSync(join(root, file), 'utf8'));
const config = readJson('src-tauri/tauri.conf.json');
const { version, productName } = config;
const baseTag = `v${version}`;
const tag = process.env.ALTRO_RELEASE_TAG || (process.env.GITHUB_REF_TYPE === 'tag' && process.env.GITHUB_REF_NAME) || baseTag;
if (tag !== baseTag && !(tag.startsWith(baseTag) && /^-r[1-9]\d*$/.test(tag.slice(baseTag.length))))
  throw Error('Expected the version tag or a numbered rebuild of that version.');
const target = 'x86_64-pc-windows-msvc';
const bundles = join(root, 'src-tauri', 'target', target, 'release', 'bundle');
const releases = join(root, 'src-tauri', 'target', 'updates');
const output = join(releases, tag);
const cli = join(root, 'node_modules', '@tauri-apps', 'cli', 'tauri.js');
const mode = process.argv[2] ?? 'all';
const endpoint = config.plugins.updater.endpoints[0];
const repo = /^https:\/\/github\.com\/([\w.-]+\/[\w.-]+)\/releases\/latest\/download\/latest\.json$/.exec(endpoint)?.[1];
if (!repo || (process.env.GITHUB_REPOSITORY && process.env.GITHUB_REPOSITORY.toLowerCase() !== repo.toLowerCase()))
  throw Error('Updater endpoint does not match the release repository.');
if (!/^\d+\.\d+\.\d+$/.test(version) || readJson('package.json').version !== version ||
    (process.env.GITHUB_REF_TYPE === 'tag' && process.env.GITHUB_REF_NAME !== tag))
  throw Error('Browser, npm and tag versions must match.');
if (!['all', 'build', 'sign', 'verify', 'verify-live'].includes(mode)) throw Error('Expected build, sign, verify or verify-live.');

// Only the two signer processes need access to the private key.
const env = { ...process.env };
for (const name of Object.keys(env)) {
  if (/^TAURI_SIGNING_PRIVATE_KEY/i.test(name)) delete env[name];
}
function run(command, args, extra = {}, signing = false) {
  const result = spawnSync(command, args, {
    cwd: root, env: { ...env, ...extra }, windowsHide: true,
    stdio: signing ? 'pipe' : 'inherit',
  });
  if (result.error) throw result.error;
  if (result.status !== 0) throw Error(signing
    ? 'Signing failed. Check the Tauri private key and its password.'
    : `${command} exited with ${result.status}`);
}

function verify(directory) {
  run('cargo', ['test', '--locked', '--manifest-path', 'src-tauri/Cargo.toml',
    '--test', 'signed_updates', '--', '--ignored', '--nocapture'],
    { ALTRO_UPDATE_DIR: directory, ALTRO_RELEASE_TAG: tag, ALTRO_VERIFY_LIVE: mode === 'verify-live' ? '1' : '0' });
}

function sign() {
  const key = process.env.TAURI_SIGNING_PRIVATE_KEY?.trim();
  const path = process.env.TAURI_SIGNING_PRIVATE_KEY_PATH || join(homedir(), '.tauri', 'altro.key');
  if (!key && !existsSync(path)) throw Error('Missing Tauri signing key.');
  const credentials = {
    ...(key ? { TAURI_SIGNING_PRIVATE_KEY: key } : { TAURI_SIGNING_PRIVATE_KEY_PATH: path }),
    TAURI_SIGNING_PRIVATE_KEY_PASSWORD: process.env.TAURI_SIGNING_PRIVATE_KEY_PASSWORD ?? '',
  };
  const packages = [
    ['nsis', `${productName}_${version}_x64-setup.exe`, `AltroBrowser_${version}_x64-setup.exe`],
    ['wizard', 'AltroSetup.exe', 'AltroSetup.exe'],
  ];
  mkdirSync(releases, { recursive: true });
  const staging = mkdtempSync(join(releases, '.staging-'));
  const platforms = {};
  const files = [];
  for (const [channel, original, name] of packages) {
    const file = join(staging, name);
    copyFileSync(join(bundles, channel, original), file);
    // The wizard has a fourth (zero) Windows version component.
    run('powershell.exe', ['-NoProfile', '-NonInteractive', '-Command',
      'if ((Get-Item -LiteralPath $env:ASSET).VersionInfo.ProductVersion -ne $env:EXPECTED_VERSION) { throw "Wrong installer version" }'],
    { ASSET: file, EXPECTED_VERSION: channel === 'wizard' ? `${version}.0` : version });
    run(process.execPath, [cli, 'signer', 'sign', '--app-version', version, file], credentials, true);
    platforms[`windows-x86_64-${channel}`] = {
      url: `https://github.com/${repo}/releases/download/${tag}/${name}`,
      signature: readFileSync(`${file}.sig`, 'utf8').trim(),
    };
    files.push(name, `${name}.sig`);
  }
  const manifest = { version, pub_date: new Date().toISOString(), platforms };
  writeFileSync(join(staging, 'latest.json'), JSON.stringify(manifest, null, 2) + '\n');
  verify(staging);
  mkdirSync(output, { recursive: true });
  for (const name of [...files, 'latest.json']) renameSync(join(staging, name), join(output, name));
  rmdirSync(staging);
  console.log(`Verified Windows release: ${output}`);
}

if (mode === 'all' || mode === 'build') {
  run(process.execPath, [cli, 'build', '--bundles', 'nsis', '--target', target, '--ci'],
    { VITE_ALTRO_INSTALLER: 'nsis' });
  run('powershell.exe', ['-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', 'installer/windows/build.ps1']);
}
if (mode === 'all' || mode === 'sign') sign();
if (mode === 'verify' || mode === 'verify-live') verify(output);
