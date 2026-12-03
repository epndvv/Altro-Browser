import React from 'react';
import {fitText} from '@remotion/layout-utils';
import {
  continueRender,
  delayRender,
  Easing,
  interpolate,
  spring,
  useCurrentFrame,
} from 'remotion';
import {fontReady, montserrat} from './fonts';

export const PROMPT = {
  bg: '#0b0713',
  bgDeep: '#07040d',
  purple: '#7c4dff',
  purpleSoft: '#a78bfa',
  gold: '#d8b25b',
  white: '#ffffff',
} as const;

export const EASE_OUT = Easing.bezier(0.22, 1, 0.36, 1);
export const EASE_IN_OUT = Easing.bezier(0.7, 0, 0.3, 1);

const SPRING = {damping: 30, mass: 0.7, stiffness: 120};

/** Появление элемента: 10–12 кадров, без отскока. */
export const appear = (frame: number, delay: number): number =>
  spring({frame: frame - delay, fps: 30, config: SPRING});

export const morph = (
  frame: number,
  from: number,
  to: number,
  easing = EASE_OUT,
): number =>
  interpolate(frame, [from, to], [0, 1], {
    extrapolateLeft: 'clamp',
    extrapolateRight: 'clamp',
    easing,
  });

/** Реальное измерение через layout-utils после загрузки Montserrat. */
const fitSize = (word: string): number => {
  const measured = fitText({
    text: word,
    withinWidth: 860,
    fontFamily: montserrat,
    fontWeight: 900,
    letterSpacing: '-0.03em',
    validateFontIsLoaded: true,
  }).fontSize;
  return Math.max(96, Math.min(180, Math.floor(measured)));
};

export interface HeadlineWord {
  text: string;
  gold?: boolean;
}

/** Слова выезжают из-под маски снизу, затем весь блок полностью уходит вверх. */
export const Headline: React.FC<{
  words: HeadlineWord[];
  start: number;
  holdUntil: number;
  exitUntil?: number;
  exitTravel?: number;
  fadeOut?: boolean;
  top?: number;
  baseColor?: string;
  goldColor?: string;
}> = ({
  words,
  start,
  holdUntil,
  exitUntil,
  exitTravel = -1800,
  fadeOut = false,
  top = 720,
  baseColor = PROMPT.white,
  goldColor = PROMPT.gold,
}) => {
  const frame = useCurrentFrame();
  const [handle] = React.useState(() => delayRender('fitText: Montserrat'));
  const [sizes, setSizes] = React.useState<number[] | null>(null);
  const done = React.useRef(false);
  const fontKey = words.map((word) => word.text).join('|');

  React.useEffect(() => {
    void fontReady.then(() => {
      if (done.current) return;
      done.current = true;
      setSizes(words.map((word) => fitSize(word.text)));
      continueRender(handle);
    });
  }, [handle, fontKey]);

  const exitFrom = holdUntil;
  const exitTo = exitUntil ?? holdUntil + 18;
  const exit = morph(frame, exitFrom, exitTo, EASE_IN_OUT);
  const exitY = exitTravel * exit;

  if (!sizes) return null;

  return (
    <div
      style={{
        position: 'absolute',
        left: 90,
        top,
        width: 900,
        zIndex: 80,
        textAlign: 'center',
        transform: `translateY(${exitY}px)`,
        opacity: fadeOut ? 1 - exit : 1,
        pointerEvents: 'none',
      }}
    >
      {words.map((word, i) => {
        const size = sizes[i];
        const reveal = morph(frame, start + i * 3, start + i * 3 + 12);
        return (
          <div
            key={`${word.text}-${i}`}
            style={{
              height: Math.round(size * 1.2),
              display: 'flex',
              alignItems: 'center',
              justifyContent: 'center',
              overflow: 'hidden',
            }}
          >
            <div
              style={{
                fontFamily: montserrat,
                fontWeight: 900,
                fontSize: size,
                lineHeight: 0.95,
                letterSpacing: '-0.03em',
                whiteSpace: 'nowrap',
                textAlign: 'center',
                color: word.gold ? goldColor : baseColor,
                transform: `translateY(${(1 - reveal) * 120}%)`,
              }}
            >
              {word.text}
            </div>
          </div>
        );
      })}
    </div>
  );
};

export interface CameraState {
  scale: number;
  x: number;
  y: number;
}

/** Одно плавное приближение и одно отдаление вокруг заданной точки. */
export const zoomCamera = (
  zoom: number,
  origin: {x: number; y: number},
  maxScale = 1.04,
): CameraState => {
  const scale = 1 + (maxScale - 1) * zoom;
  return {
    scale,
    x: origin.x - scale * origin.x,
    y: origin.y - scale * origin.y,
  };
};

export const STATIC_CAMERA: CameraState = {scale: 1, x: 0, y: 0};

/** Камера, которая держит точку контента в заданной точке экрана. */
export const focusCamera = (
  content: {x: number; y: number},
  screen: {x: number; y: number},
  scale: number,
): CameraState => ({
  scale,
  x: screen.x - content.x * scale,
  y: screen.y - content.y * scale,
});

/** Перевод точки интерфейса в координаты кадра с учётом камеры. */
export const toScreen = (
  point: {x: number; y: number},
  cam: CameraState,
): {x: number; y: number} => ({
  x: cam.x + point.x * cam.scale,
  y: cam.y + point.y * cam.scale,
});

export const CameraAt: React.FC<{
  cam: CameraState;
  children: React.ReactNode;
}> = ({cam, children}) => (
  <div style={{position: 'absolute', inset: 0, overflow: 'hidden'}}>
    <div
      style={{
        position: 'absolute',
        left: 0,
        top: 0,
        transform: `translate(${cam.x}px, ${cam.y}px) scale(${cam.scale})`,
        transformOrigin: '0 0',
        willChange: 'transform',
      }}
    >
      {children}
    </div>
  </div>
);

export interface CameraKeyframe {
  frame: number;
  scale: number;
  x: number;
  y: number;
}

export const cameraAt = (keyframes: CameraKeyframe[], frame: number) => {
  if (keyframes.length === 0) throw new Error('Camera needs keyframes');
  if (frame <= keyframes[0].frame) return keyframes[0];
  const last = keyframes[keyframes.length - 1];
  if (frame >= last.frame) return last;
  for (let i = 0; i < keyframes.length - 1; i++) {
    const a = keyframes[i];
    const b = keyframes[i + 1];
    if (frame >= a.frame && frame <= b.frame) {
      const p = morph(frame, a.frame, b.frame);
      return {
        frame,
        scale: a.scale + (b.scale - a.scale) * p,
        x: a.x + (b.x - a.x) * p,
        y: a.y + (b.y - a.y) * p,
      };
    }
  }
  return last;
};

/** Виртуальная камера по ключевым кадрам (для следующих сцен). */
export const Camera: React.FC<{
  keyframes: CameraKeyframe[];
  children: React.ReactNode;
}> = ({keyframes, children}) => {
  const frame = useCurrentFrame();
  const cam = cameraAt(keyframes, frame);
  return <CameraAt cam={cam}>{children}</CameraAt>;
};

export const WipeIn: React.FC<{
  progress: number;
  children: React.ReactNode;
}> = ({progress, children}) => (
  <div
    style={{
      position: 'absolute',
      inset: 0,
      clipPath: `inset(${(1 - progress) * 100}% 0 0 0)`,
    }}
  >
    {children}
  </div>
);

export interface CursorPoint {
  x: number;
  y: number;
}

export interface CursorSegment {
  fromFrame: number;
  toFrame: number;
  from: CursorPoint;
  control: CursorPoint;
  to: CursorPoint;
}

const bezier = (
  from: CursorPoint,
  control: CursorPoint,
  to: CursorPoint,
  t: number,
): CursorPoint => {
  const u = 1 - t;
  return {
    x: u * u * from.x + 2 * u * t * control.x + t * t * to.x,
    y: u * u * from.y + 2 * u * t * control.y + t * t * to.y,
  };
};

/** Курсор в два раза крупнее; круг клика виден только в кадре самого клика. */
export const Cursor: React.FC<{
  segments: CursorSegment[];
  clicks: {frame: number; point: CursorPoint}[];
  opacity?: number;
}> = ({segments, clicks, opacity = 1}) => {
  const frame = useCurrentFrame();
  let point: CursorPoint = segments[0]?.from ?? {x: 540, y: 900};

  for (const segment of segments) {
    if (frame < segment.fromFrame) break;
    if (frame <= segment.toFrame) {
      const t = morph(frame, segment.fromFrame, segment.toFrame, EASE_IN_OUT);
      point = bezier(segment.from, segment.control, segment.to, t);
      break;
    }
    point = segment.to;
  }

  const clickFrame = clicks.find((item) => item.frame === frame);
  const pressed = clicks.some((item) => frame >= item.frame && frame <= item.frame + 1);

  return (
    <div
      style={{
        position: 'absolute',
        left: point.x,
        top: point.y,
        zIndex: 100,
        pointerEvents: 'none',
        opacity,
      }}
    >
      <svg width="68" height="84" viewBox="0 0 34 42" aria-hidden="true">
        <path
          d="M2 1 L2 33 L10 25 L16 39 L22 36 L16 23 L28 23 Z"
          fill={PROMPT.white}
          stroke={PROMPT.purple}
          strokeWidth={2}
          strokeLinejoin="round"
          transform={pressed ? 'scale(0.9)' : undefined}
          style={{transformOrigin: '2px 1px'}}
        />
      </svg>
      {clickFrame && (
        <div
          style={{
            position: 'absolute',
            left: -48,
            top: -48,
            width: 96,
            height: 96,
            borderRadius: '50%',
            border: `6px solid ${PROMPT.purpleSoft}`,
            opacity: 0.9,
          }}
        />
      )}
    </div>
  );
};
