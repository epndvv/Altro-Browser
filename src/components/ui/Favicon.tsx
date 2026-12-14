import { useState } from "preact/hooks";
import type { ComponentChildren } from "preact";

// Sample each local image once on load. The CSS selects the matching
// correction on theme changes without fetching or decoding a second icon.
let sample: CanvasRenderingContext2D | null | undefined;

function measureTone(image: HTMLImageElement) {
  if (sample === undefined) {
    const canvas = document.createElement("canvas");
    canvas.width = canvas.height = 16;
    sample = canvas.getContext("2d", { willReadFrequently: true });
  }
  if (!sample) return;
  sample.clearRect(0, 0, 16, 16);
  sample.drawImage(image, 0, 0, 16, 16);
  const { data } = sample.getImageData(0, 0, 16, 16);
  let weight = 0, lightness = 0, colored = 0;
  for (let i = 0; i < data.length; i += 4) {
    const alpha = data[i + 3];
    const r = data[i], g = data[i + 1], b = data[i + 2];
    if (Math.max(r, g, b) - Math.min(r, g, b) > 24) colored += alpha;
    weight += alpha;
    lightness += alpha * (0.213 * r + 0.715 * g + 0.072 * b);
  }
  sample.clearRect(0, 0, 16, 16);
  // Saturated reds and blues can be dark by luminance alone. Preserve
  // the entire logo (including white details) when it contains color.
  if (!weight || colored >= weight * 0.02) return "neutral";
  const level = lightness / weight;
  return level < 105 ? "dark" : level > 155 ? "light" : "neutral";
}

export function Favicon({ src, fallback }: { src?: string | null; fallback: ComponentChildren }) {
  const [failed, setFailed] = useState<string>();
  if (!src || failed === src) return <>{fallback}</>;
  return (
    <img
      key={src}
      class="site-favicon"
      src={src}
      alt=""
      draggable={false}
      onError={() => setFailed(src)}
      onLoad={({ currentTarget: image }) => {
        try {
          const tone = measureTone(image);
          if (tone) image.dataset.tone = tone;
        } catch {
          // A non-readable image can still be displayed in its original colors.
          sample = undefined;
        }
      }}
    />
  );
}
