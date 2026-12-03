import React from 'react';
import {AbsoluteFill, Easing, interpolate, useCurrentFrame} from 'remotion';
import {morph, PROMPT} from './motion';
import {SCENES} from './timing';

const EASE_SOFT = Easing.bezier(0.4, 0, 0.2, 1);

/** Animated cinematic environment behind the product UI. */
export const CinemaBackdrop: React.FC<{
  light?: number;
  intensity?: number;
}> = ({light = 0, intensity = 1}) => {
  const frame = useCurrentFrame();
  const driftX = 50 + Math.sin(frame * 0.008) * 7;
  const driftY = 38 + Math.cos(frame * 0.0065) * 6;
  const goldX = 78 + Math.sin(frame * 0.005 + 1.4) * 8;
  const goldY = 88 + Math.cos(frame * 0.004 + 0.6) * 5;

  const darkBg = `radial-gradient(circle at ${driftX}% ${driftY}%, #221541 0%, #120a22 42%, ${PROMPT.bg} 66%, ${PROMPT.bgDeep} 100%)`;
  const lightBg = `radial-gradient(circle at ${driftX}% ${driftY}%, #ffffff 0%, #f6f4fb 46%, #eceaf2 100%)`;

  return (
    <AbsoluteFill style={{overflow: 'hidden'}}>
      <AbsoluteFill style={{background: darkBg, opacity: 1 - light}} />
      <AbsoluteFill style={{background: lightBg, opacity: light}} />
      <AbsoluteFill
        style={{
          opacity: (1 - light) * intensity,
          background: `radial-gradient(58% 46% at ${driftX}% ${driftY}%, rgba(124,77,255,0.30), transparent 68%)`,
        }}
      />
      <AbsoluteFill
        style={{
          opacity: (1 - light) * 0.62 * intensity,
          background: `radial-gradient(46% 32% at ${goldX}% ${goldY}%, rgba(216,178,91,0.20), transparent 72%)`,
        }}
      />
      <AbsoluteFill
        style={{
          opacity: (1 - light) * 0.5 * intensity,
          background: `radial-gradient(50% 40% at 50% 108%, rgba(89,45,180,0.30), transparent 70%)`,
        }}
      />
      <AbsoluteFill
        style={{
          opacity: 1 - light,
          background: `radial-gradient(120% 90% at 50% 46%, transparent 48%, rgba(0,0,0,0.42) 100%)`,
        }}
      />
      <AbsoluteFill
        style={{
          opacity: (1 - light) * 0.35,
          background:
            'linear-gradient(180deg, rgba(255,255,255,0.045) 0%, transparent 18%, transparent 78%, rgba(0,0,0,0.42) 100%)',
        }}
      />
    </AbsoluteFill>
  );
};

/** Screen-space atmosphere that unifies every scene. */
export const Atmosphere: React.FC<{light?: number}> = ({light = 0}) => {
  const frame = useCurrentFrame();
  const x = 50 + Math.sin(frame * 0.007) * 10;
  const y = 44 + Math.cos(frame * 0.0055) * 7;
  const gold = 0.5 + 0.5 * Math.sin(frame * 0.011);

  return (
    <AbsoluteFill style={{pointerEvents: 'none', opacity: 1 - light}}>
      <AbsoluteFill
        style={{
          opacity: 0.16,
          background: `radial-gradient(42% 30% at ${x}% ${y}%, rgba(167,139,250,0.55), transparent 70%)`,
          filter: 'blur(18px)',
        }}
      />
      <AbsoluteFill
        style={{
          opacity: 0.10 + gold * 0.06,
          background: `radial-gradient(34% 24% at 82% 84%, rgba(216,178,91,0.45), transparent 72%)`,
          filter: 'blur(24px)',
        }}
      />
      <AbsoluteFill
        style={{
          background:
            'linear-gradient(180deg, rgba(7,4,13,0.5) 0%, transparent 12%, transparent 86%, rgba(7,4,13,0.55) 100%)',
        }}
      />
    </AbsoluteFill>
  );
};

const BOUNDARIES = [
  SCENES.bookmark.from,
  SCENES.manyTabs.from,
  SCENES.pinTab.from,
  SCENES.palette.from,
  SCENES.lightTheme.from,
  SCENES.outro.from,
];

/** A single premium light streak placed exactly on every scene change. */
export const TransitionSweep: React.FC = () => {
  const frame = useCurrentFrame();

  const nearest = BOUNDARIES.reduce((best, value) =>
    Math.abs(value - frame) < Math.abs(best - frame) ? value : best,
  );
  const distance = frame - nearest;
  if (Math.abs(distance) > 11) return null;

  const p = morph(frame, nearest - 11, nearest + 11, EASE_SOFT);
  const opacity = Math.sin(Math.PI * p);
  const y = interpolate(p, [0, 1], [-900, 2900]);

  return (
    <AbsoluteFill style={{pointerEvents: 'none', overflow: 'hidden'}}>
      <div
        style={{
          position: 'absolute',
          left: -300,
          top: y,
          width: 1700,
          height: 240,
          transform: 'rotate(-16deg)',
          background:
            'linear-gradient(90deg, transparent 0%, rgba(167,139,250,0.05) 18%, rgba(196,181,253,0.46) 48%, rgba(216,178,91,0.34) 62%, transparent 92%)',
          filter: 'blur(26px)',
          opacity: opacity * 0.9,
        }}
      />
      <div
        style={{
          position: 'absolute',
          left: -160,
          top: y + 90,
          width: 1360,
          height: 42,
          transform: 'rotate(-16deg)',
          background:
            'linear-gradient(90deg, transparent, rgba(255,255,255,0.75), rgba(216,178,91,0.65), transparent)',
          filter: 'blur(12px)',
          opacity: opacity * 0.55,
        }}
      />
    </AbsoluteFill>
  );
};

/** Gold hairline that draws itself. */
export const GoldRule: React.FC<{
  progress: number;
  width?: number;
  top: number;
  centerX?: number;
  opacity?: number;
}> = ({progress, width = 360, top, centerX = 540, opacity = 1}) => (
  <div
    style={{
      position: 'absolute',
      left: centerX - (width * progress) / 2,
      top,
      width: width * progress,
      height: 2,
      borderRadius: 2,
      background:
        'linear-gradient(90deg, transparent, rgba(216,178,91,0.45), #f0d79b, rgba(216,178,91,0.45), transparent)',
      boxShadow: '0 0 18px rgba(216,178,91,0.55)',
      opacity,
    }}
  />
);

/** Cinematic cut: a brief veil plus the light streak, always on the beat. */
export const CutTransition: React.FC = () => {
  const frame = useCurrentFrame();
  const nearest = BOUNDARIES.reduce((best, value) =>
    Math.abs(value - frame) < Math.abs(best - frame) ? value : best,
  );
  const distance = Math.abs(frame - nearest);
  if (distance > 7) return <TransitionSweep />;
  const veil = Math.max(0, 1 - distance / 7);

  return (
    <>
      <AbsoluteFill
        style={{
          background:
            'radial-gradient(120% 90% at 50% 50%, rgba(7,4,13,0.42), rgba(7,4,13,0.92))',
          opacity: veil * 0.8,
          pointerEvents: 'none',
        }}
      />
      <TransitionSweep />
    </>
  );
};

/** Soft white flash used by the theme reveal. */
export const Flash: React.FC<{progress: number; color?: string}> = ({
  progress,
  color = '#ffffff',
}) => (
  <AbsoluteFill
    style={{
      background: color,
      opacity: Math.max(0, Math.sin(Math.PI * progress)) * 0.9,
      pointerEvents: 'none',
    }}
  />
);
