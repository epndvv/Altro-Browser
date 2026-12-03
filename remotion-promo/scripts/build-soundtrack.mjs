/**
 * Mixes all generated sound-design assets into one 24 s master soundtrack.
 * Sample-accurate placement = every visual beat has a synchronised sound.
 */
import fs from 'node:fs/promises';
import path from 'node:path';

const SR = 48000;
const FRAMES = 720;
const FPS = 30;
const DURATION = FRAMES / FPS;
const ROOT = process.cwd();
const AUDIO = path.join(ROOT, 'public', 'audio');

const parseWav = async (name) => {
  const buffer = await fs.readFile(path.join(AUDIO, name));
  if (buffer.toString('ascii', 0, 4) !== 'RIFF' || buffer.toString('ascii', 8, 12) !== 'WAVE') {
    throw new Error(`${name} is not a WAV file`);
  }
  let offset = 12;
  let fmt = null;
  let data = null;
  while (offset + 8 <= buffer.length) {
    const id = buffer.toString('ascii', offset, offset + 4);
    const size = buffer.readUInt32LE(offset + 4);
    const body = offset + 8;
    if (id === 'fmt ') {
      fmt = {
        channels: buffer.readUInt16LE(body + 2),
        sampleRate: buffer.readUInt32LE(body + 4),
        bits: buffer.readUInt16LE(body + 14),
      };
    } else if (id === 'data') {
      data = buffer.subarray(body, body + size);
    }
    offset = body + size + (size % 2);
  }
  if (!fmt || !data) throw new Error(`${name}: missing fmt/data`);
  if (fmt.sampleRate !== SR || fmt.channels !== 2 || fmt.bits !== 16) {
    throw new Error(`${name}: expected 48k stereo 16-bit`);
  }
  const n = data.length / 4;
  const left = new Float32Array(n);
  const right = new Float32Array(n);
  for (let i = 0; i < n; i++) {
    left[i] = data.readInt16LE(i * 4) / 32768;
    right[i] = data.readInt16LE(i * 4 + 2) / 32768;
  }
  return {left, right, n};
};

const cues = [
  {frame: 0, file: 'bass-impact.wav', gain: 0.8},
  {frame: 0, file: 'whoosh-wide.wav', gain: 0.5},
  {frame: 0, file: 'riser.wav', gain: 0.42},
  {frame: 24, file: 'shimmer.wav', gain: 0.5},

  {frame: 70, file: 'whoosh.wav', gain: 0.55},
  {frame: 76, file: 'bass-impact.wav', gain: 0.7},
  {frame: 96, file: 'whoosh.wav', gain: 0.45},

  {frame: 124, file: 'click.wav', gain: 0.55},
  {frame: 124, file: 'open.wav', gain: 0.55},
  {frame: 140, file: 'click.wav', gain: 0.5},
  {frame: 144, file: 'key-1.wav', gain: 0.45},
  {frame: 148, file: 'key-2.wav', gain: 0.45},
  {frame: 152, file: 'key-3.wav', gain: 0.45},
  {frame: 156, file: 'key-1.wav', gain: 0.42},
  {frame: 160, file: 'key-2.wav', gain: 0.42},
  {frame: 164, file: 'key-3.wav', gain: 0.42},
  {frame: 168, file: 'key-1.wav', gain: 0.42},

  {frame: 174, file: 'click.wav', gain: 0.5},
  {frame: 178, file: 'key-2.wav', gain: 0.42},
  {frame: 182, file: 'key-3.wav', gain: 0.42},
  {frame: 186, file: 'key-1.wav', gain: 0.42},
  {frame: 190, file: 'key-2.wav', gain: 0.42},
  {frame: 194, file: 'key-3.wav', gain: 0.42},
  {frame: 198, file: 'key-1.wav', gain: 0.42},
  {frame: 202, file: 'key-2.wav', gain: 0.42},
  {frame: 206, file: 'key-3.wav', gain: 0.42},
  {frame: 210, file: 'key-1.wav', gain: 0.42},
  {frame: 214, file: 'key-2.wav', gain: 0.42},
  {frame: 218, file: 'key-3.wav', gain: 0.42},

  {frame: 226, file: 'click.wav', gain: 0.62},
  {frame: 226, file: 'bass-impact.wav', gain: 0.5},
  {frame: 230, file: 'open.wav', gain: 0.45},
  {frame: 236, file: 'shimmer.wav', gain: 0.5},
  {frame: 240, file: 'whoosh-wide.wav', gain: 0.5},
  {frame: 268, file: 'gold-hit.wav', gain: 0.4},
  {frame: 282, file: 'whoosh.wav', gain: 0.35},

  {frame: 294, file: 'transition.wav', gain: 0.5},
  {frame: 300, file: 'bass-impact.wav', gain: 0.7},
  {frame: 300, file: 'whoosh.wav', gain: 0.4},
  {frame: 314, file: 'click.wav', gain: 0.42},
  {frame: 324, file: 'click.wav', gain: 0.42},
  {frame: 334, file: 'click.wav', gain: 0.42},
  {frame: 344, file: 'click.wav', gain: 0.42},
  {frame: 354, file: 'click.wav', gain: 0.42},
  {frame: 364, file: 'click.wav', gain: 0.42},
  {frame: 390, file: 'riser.wav', gain: 0.32},

  {frame: 414, file: 'transition.wav', gain: 0.5},
  {frame: 420, file: 'bass-impact.wav', gain: 0.7},
  {frame: 420, file: 'whoosh.wav', gain: 0.42},
  {frame: 436, file: 'click.wav', gain: 0.5},
  {frame: 436, file: 'open.wav', gain: 0.5},
  {frame: 456, file: 'click.wav', gain: 0.6},
  {frame: 456, file: 'pin.wav', gain: 0.6},
  {frame: 458, file: 'gold-hit.wav', gain: 0.48},
  {frame: 470, file: 'shimmer.wav', gain: 0.4},

  {frame: 504, file: 'transition.wav', gain: 0.5},
  {frame: 510, file: 'bass-impact.wav', gain: 0.68},
  {frame: 510, file: 'whoosh.wav', gain: 0.42},
  {frame: 519, file: 'click.wav', gain: 0.5},
  {frame: 525, file: 'click.wav', gain: 0.55},
  {frame: 528, file: 'open.wav', gain: 0.55},
  {frame: 544, file: 'key-1.wav', gain: 0.45},
  {frame: 549, file: 'key-2.wav', gain: 0.45},
  {frame: 554, file: 'key-3.wav', gain: 0.45},
  {frame: 559, file: 'key-1.wav', gain: 0.45},
  {frame: 568, file: 'click.wav', gain: 0.45},
  {frame: 580, file: 'click.wav', gain: 0.6},
  {frame: 586, file: 'theme.wav', gain: 0.5},
  {frame: 592, file: 'whoosh.wav', gain: 0.35},

  {frame: 600, file: 'bass-impact.wav', gain: 0.7},
  {frame: 600, file: 'whoosh-wide.wav', gain: 0.5},
  {frame: 602, file: 'shimmer.wav', gain: 0.55},
  {frame: 608, file: 'gold-hit.wav', gain: 0.4},
  {frame: 630, file: 'riser.wav', gain: 0.3},
  {frame: 648, file: 'transition.wav', gain: 0.55},

  {frame: 660, file: 'bass-deep.wav', gain: 0.8},
  {frame: 660, file: 'whoosh.wav', gain: 0.4},
  {frame: 664, file: 'gold-hit.wav', gain: 0.5},
  {frame: 660, file: 'sonic-logo.wav', gain: 0.9},
  {frame: 688, file: 'shimmer.wav', gain: 0.45},
  {frame: 700, file: 'bass-impact.wav', gain: 0.45},
];

const cache = new Map();
for (const cue of cues) {
  if (!cache.has(cue.file)) cache.set(cue.file, await parseWav(cue.file));
}

const N = Math.round(DURATION * SR);
const left = new Float32Array(N);
const right = new Float32Array(N);

// Continuous atmospheric bed.
const bed = await parseWav('bed.wav');
for (let i = 0; i < bed.n && i < N; i++) {
  left[i] += bed.left[i] * 0.62;
  right[i] += bed.right[i] * 0.62;
}

for (const cue of cues) {
  const asset = cache.get(cue.file);
  const start = Math.round((cue.frame / FPS) * SR);
  for (let i = 0; i < asset.n; i++) {
    const j = start + i;
    if (j < 0 || j >= N) break;
    left[j] += asset.left[i] * cue.gain;
    right[j] += asset.right[i] * cue.gain;
  }
}

// 24 Hz high-pass removes DC/rumble below the audible sub range.
const hp = 1 - Math.exp((-2 * Math.PI * 24) / SR);
let lpL = 0;
let lpR = 0;
for (let i = 0; i < N; i++) {
  lpL += hp * (left[i] - lpL);
  lpR += hp * (right[i] - lpR);
  left[i] -= lpL;
  right[i] -= lpR;
}

// Gentle bus saturation + peak safety, then a musical master level.
const drive = 1.55;
const norm = Math.tanh(drive);
let peak = 0;
let sumSq = 0;
const seconds = new Float64Array(Math.ceil(DURATION));
for (let i = 0; i < N; i++) {
  left[i] = Math.tanh(left[i] * drive) / norm;
  right[i] = Math.tanh(right[i] * drive) / norm;
  const m = Math.max(Math.abs(left[i]), Math.abs(right[i]));
  if (m > peak) peak = m;
  sumSq += left[i] * left[i] + right[i] * right[i];
  seconds[Math.min(seconds.length - 1, Math.floor(i / SR))] +=
    left[i] * left[i] + right[i] * right[i];
}

const targetPeak = 0.94;
const gain = targetPeak / peak;
for (let i = 0; i < N; i++) {
  left[i] *= gain;
  right[i] *= gain;
}

// Final fade in/out only at the extreme edges.
for (let i = 0; i < SR * 0.08; i++) {
  const g = i / (SR * 0.08);
  left[i] *= g;
  right[i] *= g;
}
for (let i = 0; i < SR * 0.5; i++) {
  const g = i / (SR * 0.5);
  const j = N - 1 - i;
  left[j] *= g;
  right[j] *= g;
}

const bytes = 44 + N * 4;
const out = Buffer.alloc(bytes);
out.write('RIFF', 0);
out.writeUInt32LE(bytes - 8, 4);
out.write('WAVE', 8);
out.write('fmt ', 12);
out.writeUInt32LE(16, 16);
out.writeUInt16LE(1, 20);
out.writeUInt16LE(2, 22);
out.writeUInt32LE(SR, 24);
out.writeUInt32LE(SR * 4, 28);
out.writeUInt16LE(4, 32);
out.writeUInt16LE(16, 34);
out.write('data', 36);
out.writeUInt32LE(N * 4, 40);
let p = 44;
for (let i = 0; i < N; i++) {
  out.writeInt16LE(Math.round(Math.max(-1, Math.min(1, left[i])) * 32767), p);
  out.writeInt16LE(Math.round(Math.max(-1, Math.min(1, right[i])) * 32767), p + 2);
  p += 4;
}
await fs.writeFile(path.join(AUDIO, 'soundtrack.wav'), out);

const rms = Math.sqrt(sumSq / (N * 2)) * gain;
const quiet = [];
for (let s = 0; s < seconds.length; s++) {
  const r = Math.sqrt(seconds[s] / (SR * 2)) * gain;
  if (r < 0.01) quiet.push(`${s}s:${r.toFixed(3)}`);
}
console.log(`soundtrack.wav  ${DURATION.toFixed(2)}s  ${(bytes / 1024 / 1024).toFixed(2)} MB`);
console.log(`peak=${targetPeak.toFixed(2)} rms=${rms.toFixed(3)} cues=${cues.length}`);
console.log(`quiet seconds: ${quiet.length ? quiet.join(', ') : 'none'}`);
