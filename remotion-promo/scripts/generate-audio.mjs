/**
 * Generates the complete ALTRO sonic identity as real 48 kHz / 16-bit WAV files.
 * Everything is synthesised deterministically: no downloaded music, no silent stubs.
 */
import fs from 'node:fs/promises';
import path from 'node:path';

const SR = 48000;
const OUT = path.join(process.cwd(), 'public', 'audio');
await fs.mkdir(OUT, {recursive: true});

const TAU = Math.PI * 2;

function mulberry32(seed) {
  let a = seed >>> 0;
  return () => {
    a |= 0;
    a = (a + 0x6d2b79f5) | 0;
    let t = Math.imul(a ^ (a >>> 15), 1 | a);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

const clamp = (v, a, b) => Math.min(b, Math.max(a, v));
const lerp = (a, b, t) => a + (b - a) * t;
const smooth = (t) => t * t * (3 - 2 * t);

function make(duration) {
  const n = Math.ceil(duration * SR);
  return {
    duration,
    n,
    left: new Float32Array(n),
    right: new Float32Array(n),
  };
}

function add(buf, i, l, r = l) {
  if (i < 0 || i >= buf.n) return;
  buf.left[i] += l;
  buf.right[i] += r;
}

function normalize(buf, peak = 0.86) {
  let max = 0;
  for (let i = 0; i < buf.n; i++) {
    max = Math.max(max, Math.abs(buf.left[i]), Math.abs(buf.right[i]));
  }
  if (max < 1e-8) throw new Error('Silent asset');
  const g = peak / max;
  for (let i = 0; i < buf.n; i++) {
    buf.left[i] *= g;
    buf.right[i] *= g;
  }
}

function fadeEdges(buf, inSec = 0.004, outSec = 0.02) {
  const fi = Math.max(1, Math.floor(inSec * SR));
  const fo = Math.max(1, Math.floor(outSec * SR));
  for (let i = 0; i < fi; i++) {
    const g = i / fi;
    buf.left[i] *= g;
    buf.right[i] *= g;
  }
  for (let i = 0; i < fo; i++) {
    const g = i / fo;
    const k = buf.n - 1 - i;
    if (k >= 0) {
      buf.left[k] *= g;
      buf.right[k] *= g;
    }
  }
}

function writeWav(name, buf) {
  const bytes = 44 + buf.n * 4;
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
  out.writeUInt32LE(buf.n * 4, 40);
  let p = 44;
  for (let i = 0; i < buf.n; i++) {
    const l = clamp(buf.left[i], -1, 1);
    const r = clamp(buf.right[i], -1, 1);
    out.writeInt16LE(Math.round(l * 32767), p);
    out.writeInt16LE(Math.round(r * 32767), p + 2);
    p += 4;
  }
  return fs.writeFile(path.join(OUT, name), out);
}

/** One-pole low-pass state helper. */
function lowpassCoeff(fc) {
  return 1 - Math.exp((-TAU * Math.max(10, fc)) / SR);
}

/** Deep cinematic impact: sub drop + body + transient. */
function bassImpact(seed = 7, duration = 2.4, startFreq = 92, endFreq = 30) {
  const b = make(duration);
  const rnd = mulberry32(seed);
  let lp = 0;
  const a = lowpassCoeff(320);
  for (let i = 0; i < b.n; i++) {
    const t = i / SR;
    const p = clamp(t / 0.55, 0, 1);
    const f = lerp(startFreq, endFreq, smooth(p));
    const body = Math.sin(TAU * (endFreq * t + (startFreq - endFreq) * 0.55 * (1 - Math.pow(1 - p, 3))));
    const sub = Math.sin(TAU * f * t);
    const env = Math.exp(-t * 2.05) * (1 - Math.exp(-t * 180));
    const crack = (rnd() * 2 - 1) * Math.exp(-t * 85) * 0.55;
    lp += a * (crack - lp);
    const sat = Math.tanh((sub * 1.15 + body * 0.5) * 1.35) * 0.78;
    add(b, i, sat * env + lp, sat * env * 0.96 + lp * 0.9);
  }
  fadeEdges(b, 0.001, 0.12);
  normalize(b, 0.92);
  return b;
}

function noiseWhoosh(seed, duration, opts = {}) {
  const {
    startCut = 300,
    peakCut = 5200,
    endCut = 700,
    peakAt = 0.36,
    width = 1,
  } = opts;
  const b = make(duration);
  const rnd = mulberry32(seed);
  let lpL = 0;
  let lpR = 0;
  let hpL = 0;
  let hpR = 0;
  for (let i = 0; i < b.n; i++) {
    const t = i / SR;
    const p = t / duration;
    const bell = p < peakAt ? smooth(p / peakAt) : Math.pow(1 - (p - peakAt) / (1 - peakAt), 1.7);
    const cut =
      p < peakAt
        ? lerp(startCut, peakCut, smooth(p / peakAt))
        : lerp(peakCut, endCut, smooth((p - peakAt) / (1 - peakAt)));
    const a = lowpassCoeff(cut * 1.15);
    const ah = lowpassCoeff(cut * 0.18);
    const nl = rnd() * 2 - 1;
    const nr = rnd() * 2 - 1;
    lpL += a * (nl - lpL);
    lpR += a * (nr - lpR);
    hpL += ah * (lpL - hpL);
    hpR += ah * (lpR - hpR);
    // gentle mid band emphasis
    const bandL = lpL - hpL;
    const bandR = lpR - hpR;
    const pan = width * (0.35 + 0.5 * Math.sin(Math.PI * p));
    const gL = 1 - 0.45 * pan;
    const gR = 1 - 0.45 * (1 - pan);
    add(b, i, bandL * bell * 0.85 * gL, bandR * bell * 0.85 * gR);
  }
  // add air tail
  let lp = 0;
  const a = lowpassCoeff(9000);
  for (let i = 0; i < b.n; i++) {
    const t = i / SR;
    const g = Math.exp(-Math.max(0, t - duration * 0.6) * 4) * 0.06;
    const x = rnd() * 2 - 1;
    lp += a * (x - lp);
    add(b, i, lp * g, -lp * g * 0.85);
  }
  fadeEdges(b, 0.01, 0.05);
  normalize(b, 0.78);
  return b;
}

function transition(seed, duration = 2.0) {
  const b = make(duration);
  const rnd = mulberry32(seed);
  const rise = make(duration);
  let lp = 0;
  for (let i = 0; i < b.n; i++) {
    const t = i / SR;
    const p = t / duration;
    const env = Math.pow(p, 2.2) * (1 - Math.exp(-t * 40));
    const cut = lerp(220, 9000, Math.pow(p, 1.6));
    const a = lowpassCoeff(cut);
    const x = rnd() * 2 - 1;
    lp += a * (x - lp);
    const tone = Math.sin(TAU * lerp(90, 620, Math.pow(p, 2)) * t) * 0.25;
    add(rise, i, (lp * 0.75 + tone) * env, (lp * 0.7 - tone) * env);
  }
  fadeEdges(rise, 0.01, 0.02);
  // metallic strike at the transition point
  for (let i = 0; i < b.n; i++) {
    const t = i / SR;
    const local = t - duration * 0.72;
    if (local < 0) continue;
    const env = Math.exp(-local * 8) * (1 - Math.exp(-local * 220));
    const ping =
      Math.sin(TAU * 1480 * local) * 0.28 +
      Math.sin(TAU * 2220 * local) * 0.18 +
      Math.sin(TAU * 3130 * local) * 0.1;
    add(b, i, ping * env, ping * env * 0.92);
  }
  const mix = 0.85;
  for (let i = 0; i < b.n; i++) {
    add(b, i, rise.left[i] * mix, rise.right[i] * mix);
  }
  fadeEdges(b, 0.01, 0.05);
  normalize(b, 0.76);
  return b;
}

function click(seed, duration = 0.26) {
  const b = make(duration);
  const rnd = mulberry32(seed);
  for (let i = 0; i < b.n; i++) {
    const t = i / SR;
    const n = (rnd() * 2 - 1) * Math.exp(-t * 190) * 0.35;
    const hi = Math.sin(TAU * 2260 * t) * Math.exp(-t * 62) * 0.34;
    const mid = Math.sin(TAU * 940 * t) * Math.exp(-t * 38) * 0.22;
    const thump = Math.sin(TAU * 175 * t) * Math.exp(-t * 32) * 0.3;
    add(b, i, n + hi + mid + thump, n * 0.94 + hi * 0.9 + mid + thump);
  }
  fadeEdges(b, 0.0005, 0.03);
  normalize(b, 0.72);
  return b;
}

function key(seed, duration = 0.13) {
  const b = make(duration);
  const rnd = mulberry32(seed);
  const f = 2100 + (seed % 5) * 260;
  for (let i = 0; i < b.n; i++) {
    const t = i / SR;
    const n = (rnd() * 2 - 1) * Math.exp(-t * 260) * 0.4;
    const tick = Math.sin(TAU * f * t) * Math.exp(-t * 105) * 0.28;
    const body = Math.sin(TAU * 620 * t) * Math.exp(-t * 70) * 0.24;
    add(b, i, n + tick + body, n * 0.9 + tick * 0.94 + body);
  }
  fadeEdges(b, 0.0003, 0.02);
  normalize(b, 0.6);
  return b;
}

function shimmer(seed, duration = 2.8) {
  const b = make(duration);
  const rnd = mulberry32(seed);
  const partials = [1720, 2410, 3180, 4070, 5210, 6720, 7930];
  const phases = partials.map(() => rnd() * TAU);
  for (let i = 0; i < b.n; i++) {
    const t = i / SR;
    const env = (1 - Math.exp(-t * 18)) * Math.exp(-t * 1.5);
    let l = 0;
    let r = 0;
    for (let k = 0; k < partials.length; k++) {
      const f = partials[k] * (1 + 0.0008 * Math.sin(t * 2.1 + k));
      const amp = 0.12 / (1 + k * 0.4);
      const s = Math.sin(TAU * f * t + phases[k]);
      l += s * amp * (0.6 + 0.4 * Math.sin(t * (3 + k) + k));
      r += s * amp * (0.6 + 0.4 * Math.cos(t * (2.7 + k) + k));
    }
    // granular sparkle
    if (rnd() < 0.0025) {
      const gl = Math.exp(-((i % 400) / SR) * 80) * 0.3;
      l += gl;
      r -= gl * 0.8;
    }
    const air = (rnd() * 2 - 1) * 0.035;
    add(b, i, l * env + air, r * env - air);
  }
  fadeEdges(b, 0.004, 0.2);
  normalize(b, 0.62);
  return b;
}

function riser(seed, duration = 3.2) {
  const b = make(duration);
  const rnd = mulberry32(seed);
  let lp = 0;
  let hp = 0;
  for (let i = 0; i < b.n; i++) {
    const t = i / SR;
    const p = t / duration;
    const env = Math.pow(p, 1.8);
    const cut = lerp(160, 11500, Math.pow(p, 1.9));
    const a = lowpassCoeff(cut);
    const ah = lowpassCoeff(cut * 0.12);
    const x = rnd() * 2 - 1;
    lp += a * (x - lp);
    hp += ah * (lp - hp);
    const band = lp - hp;
    const tone =
      Math.sin(TAU * (110 * Math.pow(1 + p * 7, 2.6)) * t) * 0.18 * (0.5 + 0.5 * Math.sin(t * 9));
    const trem = 0.7 + 0.3 * Math.sin(TAU * (2.2 + p * 7) * t);
    add(b, i, (band * 0.9 + tone) * env * trem, (band * 0.86 - tone) * env * trem);
  }
  fadeEdges(b, 0.02, 0.04);
  normalize(b, 0.7);
  return b;
}

function goldHit(seed, duration = 1.6) {
  const b = make(duration);
  const rnd = mulberry32(seed);
  for (let i = 0; i < b.n; i++) {
    const t = i / SR;
    const env = Math.exp(-t * 3.2) * (1 - Math.exp(-t * 120));
    const p1 = Math.sin(TAU * 880 * t) * 0.22;
    const p2 = Math.sin(TAU * 1320 * t + 0.4) * 0.16;
    const p3 = Math.sin(TAU * 1760 * t + 0.9) * 0.11;
    const sub = Math.sin(TAU * 58 * t) * 0.4;
    const n = (rnd() * 2 - 1) * Math.exp(-t * 30) * 0.08;
    add(b, i, (p1 + p2 + p3 + sub) * env + n, (p1 + p2 * 1.02 + p3 * 0.95 + sub) * env - n);
  }
  fadeEdges(b, 0.003, 0.08);
  normalize(b, 0.82);
  return b;
}

function openSound(seed, duration = 0.85) {
  const b = make(duration);
  const rnd = mulberry32(seed);
  let lp = 0;
  let hp = 0;
  for (let i = 0; i < b.n; i++) {
    const t = i / SR;
    const p = t / duration;
    const env = Math.sin(Math.PI * Math.pow(p, 0.6)) * (1 - p * 0.2);
    const cut = lerp(500, 4800, Math.pow(p, 1.4));
    const a = lowpassCoeff(cut);
    const ah = lowpassCoeff(cut * 0.2);
    const x = rnd() * 2 - 1;
    lp += a * (x - lp);
    hp += ah * (lp - hp);
    const band = lp - hp;
    const tone = Math.sin(TAU * lerp(320, 780, p) * t) * 0.18;
    add(b, i, (band * 0.55 + tone) * env, (band * 0.5 - tone) * env);
  }
  // click at start
  for (let i = 0; i < Math.min(b.n, SR * 0.12); i++) {
    const t = i / SR;
    const g = Math.exp(-t * 70);
    add(b, i, Math.sin(TAU * 1500 * t) * 0.22 * g, Math.sin(TAU * 1200 * t) * 0.18 * g);
  }
  fadeEdges(b, 0.004, 0.06);
  normalize(b, 0.64);
  return b;
}

function pinSnap(seed, duration = 1.1) {
  const b = make(duration);
  const rnd = mulberry32(seed);
  for (let i = 0; i < b.n; i++) {
    const t = i / SR;
    const env = Math.exp(-t * 5.5) * (1 - Math.exp(-t * 180));
    const ping =
      Math.sin(TAU * 1180 * t) * 0.32 +
      Math.sin(TAU * 2360 * t + 0.2) * 0.18 +
      Math.sin(TAU * 3540 * t + 0.5) * 0.09;
    const low = Math.sin(TAU * 165 * t) * 0.26;
    const n = (rnd() * 2 - 1) * Math.exp(-t * 20) * 0.05;
    add(b, i, (ping + low) * env + n, (ping * 0.95 + low) * env - n);
  }
  fadeEdges(b, 0.002, 0.07);
  normalize(b, 0.78);
  return b;
}

function themeSwitch(seed, duration = 1.4) {
  const b = make(duration);
  const rnd = mulberry32(seed);
  let lp = 0;
  for (let i = 0; i < b.n; i++) {
    const t = i / SR;
    const p = t / duration;
    const sweep = Math.sin(TAU * lerp(240, 1600, Math.pow(p, 0.7)) * t) * 0.16;
    const env = Math.sin(Math.PI * Math.pow(p, 0.55));
    const x = rnd() * 2 - 1;
    const a = lowpassCoeff(lerp(1200, 9000, p));
    lp += a * (x - lp);
    const air = lp * 0.7;
    const bell = Math.sin(TAU * 1046.5 * t) * Math.exp(-t * 2.2) * 0.14;
    add(b, i, (sweep + air + bell) * env, (sweep * 0.8 + air * 0.9 - bell * 0.5) * env);
  }
  fadeEdges(b, 0.004, 0.08);
  normalize(b, 0.66);
  return b;
}

function sonicLogo(seed) {
  const duration = 1.8;
  const b = make(duration);
  const notes = [
    {t: 0.02, f: 440, a: 0.3},
    {t: 0.16, f: 659.25, a: 0.28},
    {t: 0.32, f: 880, a: 0.3},
    {t: 0.5, f: 1318.5, a: 0.18},
  ];
  const bellPartials = [1, 2.01, 3.02, 4.18, 5.43];
  for (const note of notes) {
    const start = Math.floor(note.t * SR);
    for (let j = 0; j < b.n - start; j++) {
      const t = j / SR;
      const env = Math.exp(-t * (2.2 + note.f / 900)) * (1 - Math.exp(-t * 220));
      let s = 0;
      for (let k = 0; k < bellPartials.length; k++) {
        s +=
          Math.sin(TAU * note.f * bellPartials[k] * t + k * 0.35) *
          (0.5 / (1 + k * 0.65)) *
          Math.exp(-t * k * 0.7);
      }
      add(b, start + j, s * note.a * env, s * note.a * env * 0.96);
    }
  }
  // sub foundation
  for (let i = 0; i < b.n; i++) {
    const t = i / SR;
    const env = Math.exp(-t * 1.25) * (1 - Math.exp(-t * 90));
    const sub = Math.sin(TAU * 55 * t) * 0.5 + Math.sin(TAU * 110 * t) * 0.18;
    add(b, i, sub * env, sub * env);
  }
  // final wide shimmer
  const rnd = mulberry32(seed);
  let lp = 0;
  for (let i = 0; i < b.n; i++) {
    const t = i / SR;
    const env = Math.exp(-Math.max(0, t - 1.0) * 1.7) * (1 - Math.exp(-t * 30)) * 0.09;
    const x = rnd() * 2 - 1;
    const a = lowpassCoeff(9400);
    lp += a * (x - lp);
    add(b, i, lp * env, -lp * env);
  }
  fadeEdges(b, 0.004, 0.35);
  normalize(b, 0.9);
  return b;
}

function bed(duration = 24) {
  const b = make(duration);
  const rnd = mulberry32(20261130);
  const chord = [55, 82.4069, 110, 130.8128, 164.8138];
  let lp = 0;
  let hp = 0;
  for (let i = 0; i < b.n; i++) {
    const t = i / SR;
    const fadeIn = smooth(clamp(t / 2.4, 0, 1));
    const fadeOut = smooth(clamp((duration - t) / 3.4, 0, 1));
    const env = fadeIn * fadeOut;
    let pad = 0;
    for (let k = 0; k < chord.length; k++) {
      const detune = 0.0015 * Math.sin(t * 0.11 + k * 1.7);
      const lfo = 0.66 + 0.34 * Math.sin(TAU * (0.035 + k * 0.009) * t + k * 1.9);
      pad += Math.sin(TAU * chord[k] * (1 + detune) * t + k) * (0.15 / (1 + k * 0.42)) * lfo;
    }
    // slow atmospheric pulse every 2 s
    const beat = t % 2;
    const pulse = Math.exp(-beat * 2.2) * Math.sin(TAU * 48 * beat) * 0.1;
    const x = rnd() * 2 - 1;
    const a = lowpassCoeff(520);
    const ah = lowpassCoeff(70);
    lp += a * (x - lp);
    hp += ah * (lp - hp);
    const air = (lp - hp) * 0.08;
    add(b, i, (pad + pulse + air) * env, (pad * 0.97 + pulse + air * 0.8) * env);
  }
  fadeEdges(b, 0.02, 0.4);
  normalize(b, 0.42);
  return b;
}

const assets = {
  'bass-impact.wav': bassImpact(11, 2.4, 96, 28),
  'bass-deep.wav': bassImpact(29, 3.0, 74, 24),
  'whoosh.wav': noiseWhoosh(13, 1.35, {startCut: 260, peakCut: 4800, endCut: 620, peakAt: 0.38}),
  'whoosh-wide.wav': noiseWhoosh(17, 1.6, {startCut: 180, peakCut: 6200, endCut: 520, peakAt: 0.32, width: 1.6}),
  'transition.wav': transition(19, 2.0),
  'click.wav': click(23),
  'key-1.wav': key(31),
  'key-2.wav': key(37),
  'key-3.wav': key(41),
  'shimmer.wav': shimmer(43, 2.8),
  'riser.wav': riser(47, 3.2),
  'gold-hit.wav': goldHit(53, 1.6),
  'open.wav': openSound(59, 0.85),
  'pin.wav': pinSnap(61, 1.1),
  'theme.wav': themeSwitch(67, 1.4),
  'sonic-logo.wav': sonicLogo(71),
  'bed.wav': bed(24),
};

for (const [name, buf] of Object.entries(assets)) {
  await writeWav(name, buf);
  console.log(`${name.padEnd(18)} ${buf.duration.toFixed(2)}s  ${(buf.n * 4 + 44) / 1024 / 1024} MB`);
}
console.log(`\nGenerated ${Object.keys(assets).length} assets in ${OUT}`);
