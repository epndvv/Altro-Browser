import { copyFileSync, existsSync, mkdirSync, readdirSync, rmSync, statSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { spawnSync } from 'node:child_process';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const tauriJs = join(root, 'node_modules', '@tauri-apps', 'cli', 'tauri.js');
const nsisDir = join(root, 'src-tauri', 'target', 'release', 'bundle', 'nsis');
const finalInstaller = join(nsisDir, 'AltroSetup.exe');

const command = existsSync(tauriJs) ? process.execPath : 'tauri';
const baseArgs = existsSync(tauriJs) ? [tauriJs] : [];
const cliArgs = process.argv.slice(2);

if (cliArgs[0] !== 'build') {
  const passthrough = spawnSync(command, [...baseArgs, ...cliArgs], {
    cwd: root,
    stdio: 'inherit',
    shell: false,
  });
  process.exit(passthrough.status ?? 1);
}

const result = spawnSync(command, [...baseArgs, ...cliArgs], {
  cwd: root,
  stdio: 'inherit',
  shell: false,
});

if (result.status !== 0) {
  process.exit(result.status ?? 1);
}

if (!existsSync(nsisDir)) {
  throw new Error(`NSIS output directory not found: ${nsisDir}`);
}

const setupFiles = readdirSync(nsisDir)
  .filter((file) => file.endsWith('-setup.exe'))
  .map((file) => join(nsisDir, file))
  .sort((left, right) => statSync(right).mtimeMs - statSync(left).mtimeMs);

if (setupFiles.length === 0) {
  throw new Error(`No Tauri NSIS setup exe found in ${nsisDir}`);
}

mkdirSync(nsisDir, { recursive: true });
if (existsSync(finalInstaller)) {
  rmSync(finalInstaller);
}
copyFileSync(setupFiles[0], finalInstaller);

console.log(`Created ${finalInstaller}`);
