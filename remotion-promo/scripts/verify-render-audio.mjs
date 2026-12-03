import fs from 'node:fs';

const buffer = fs.readFileSync('out/verify/render-audio.wav');
if (buffer.toString('ascii', 0, 4) !== 'RIFF') throw new Error('Not a WAV');
const channels = buffer.readUInt16LE(22);
const rate = buffer.readUInt32LE(24);
let offset = 12;
let data;
while (offset + 8 <= buffer.length) {
  const id = buffer.toString('ascii', offset, offset + 4);
  const size = buffer.readUInt32LE(offset + 4);
  if (id === 'data') data = buffer.subarray(offset + 8, offset + 8 + size);
  offset += 8 + size + (size % 2);
}
if (!data) throw new Error('No data chunk');
const frames = data.length / (2 * 2);
console.log(`channels=${channels} rate=${rate} frames=${frames} seconds=${(frames / rate).toFixed(3)}`);

let peak = 0;
const perSecond = [];
const bucket = rate * channels;
for (let i = 0; i < frames * channels; i++) {
  const v = data.readInt16LE(i * 2) / 32768;
  if (Math.abs(v) > peak) peak = Math.abs(v);
  const s = Math.floor(i / bucket);
  perSecond[s] = (perSecond[s] ?? 0) + v * v;
}
const rms = perSecond.map((sum, s) => {
  const samples = Math.min(bucket, (frames - s * rate) * channels);
  return Math.sqrt(sum / samples);
});
console.log(`peak=${peak.toFixed(3)} (${(20 * Math.log10(peak)).toFixed(1)} dBFS)`);
console.log(
  `per-second RMS dBFS: ${rms
    .map((value, s) => `${s}s ${(20 * Math.log10(Math.max(1e-6, value))).toFixed(1)}`)
    .join(' | ')}`,
);
const quiet = rms
  .map((value, s) => ({s, db: 20 * Math.log10(Math.max(1e-6, value))}))
  .filter((item) => item.db < -40);
console.log(`seconds below -40 dBFS: ${quiet.length ? quiet.map((q) => q.s).join(',') : 'none'}`);
