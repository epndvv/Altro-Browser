import path from 'node:path';
import fs from 'node:fs/promises';
import {bundle} from '@remotion/bundler';
import {getCompositions, renderFrames} from '@remotion/renderer';

const root = process.cwd();
const outDir = path.join(root, 'out', 'check');
await fs.rm(outDir, {recursive: true, force: true});
await fs.mkdir(outDir, {recursive: true});

const serveUrl = await bundle({
  entryPoint: path.join(root, 'src', 'index.ts'),
  outDir: path.join(root, 'out', '.bundle-check'),
});

const compositions = await getCompositions(serveUrl, {browserExecutable: null});
const composition = compositions.find((item) => item.id === 'Promo');
if (!composition) throw new Error('Composition Promo not found');

const labels = new Map([
  [8, '01-altro-browser-rise'],
  [18, '02-altro-browser-hold'],
  [23, '03-headline-exit-mid'],
  [42, '04-icon-move-mid'],
  [66, '05-icon-landed-altro'],
  [82, '06-zakladki-rise'],
  [92, '07-zakladki-hold'],
  [99, '08-zakladki-exit-mid'],
  [100, '09-ui-in-start'],
  [106, '10-ui-in-mid'],
  [112, '11-ui-full'],
  [124, '12-click-add'],
  [129, '13-dialog-open-mid'],
  [134, '14-dialog-full'],
  [140, '15-click-title'],
  [154, '16-title-typing-mid'],
  [168, '17-title-typed'],
  [174, '18-click-url'],
  [196, '19-url-typing-mid'],
  [218, '20-url-typed'],
  [222, '21-cursor-to-save-mid'],
  [226, '22-click-save'],
  [229, '23-save-response'],
  [233, '24-dialog-close-mid'],
  [239, '25-tile-appear-mid'],
  [242, '26-fade-mid'],
  [245, '27-zoom-mid'],
  [276, '28-final-tile'],
  [299, '29-final-hold'],
  [304, '30-tabs-title'],
  [312, '31-tab-add-1'],
  [338, '32-tab-add-3'],
  [372, '33-tab-add-6'],
  [410, '34-tabs-grow'],
  [424, '35-pin-title'],
  [438, '36-pin-menu'],
  [458, '37-pin-done'],
  [486, '38-pin-shimmer'],
  [514, '39-palette-keycaps'],
  [524, '40-palette-keypress'],
  [540, '41-palette-open'],
  [562, '42-palette-typed'],
  [582, '43-palette-enter'],
  [596, '44-palette-closing'],
  [604, '45-light-reveal'],
  [620, '46-light-hold'],
  [648, '47-light-fade'],
  [664, '48-outro-icon'],
  [676, '49-outro-letters'],
  [690, '50-outro-full'],
  [719, '51-outro-final'],
]);

await renderFrames({
  serveUrl,
  composition,
  frames: [...labels.keys()],
  outputDir: null,
  imageFormat: 'png',
  inputProps: {},
  onStart: () => {},
  onFrameBuffer: (buffer, frame) =>
    fs.writeFile(
      path.join(outDir, `${labels.get(frame)}-${String(frame).padStart(3, '0')}.png`),
      buffer,
    ),
});

console.log(`Saved ${labels.size} frames to ${outDir}`);
