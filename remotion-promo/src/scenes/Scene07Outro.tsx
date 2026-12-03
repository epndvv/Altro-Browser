import React from 'react';
import {AbsoluteFill, Easing, staticFile, useCurrentFrame} from 'remotion';
import {GoldRule} from '../cinematics';
import {montserrat} from '../fonts';
import {morph, PROMPT} from '../motion';
import {S7} from '../timing';

const EASE = Easing.bezier(0.16, 1, 0.3, 1);
const LETTERS = ['L', 'U', 'P', 'I', 'N'];

export const Scene07Outro: React.FC = () => {
  const frame = useCurrentFrame();

  const iconIn = morph(frame, S7.iconIn, S7.iconTo, EASE);
  const iconScale = 0.82 + 0.18 * iconIn;
  const iconOpacity = morph(frame, S7.iconIn, S7.iconIn + 6);

  const halo = morph(frame, 0, 20);

  return (
    <AbsoluteFill
      style={{
        overflow: 'hidden',
        background: `radial-gradient(circle at 50% 42%, #1e1236 0%, ${PROMPT.bg} 54%, ${PROMPT.bgDeep} 100%)`,
      }}
    >
      <div
        style={{
          position: 'absolute',
          left: 540 - 420,
          top: 640 - 420,
          width: 840,
          height: 840,
          borderRadius: '50%',
          background:
            'radial-gradient(circle, rgba(124,77,255,0.34) 0%, rgba(124,77,255,0.09) 42%, transparent 70%)',
          opacity: halo,
          filter: 'blur(12px)',
        }}
      />
      <div
        style={{
          position: 'absolute',
          left: 540 - 260,
          top: 780 - 260,
          width: 520,
          height: 520,
          borderRadius: '50%',
          background:
            'radial-gradient(circle, rgba(216,178,91,0.18) 0%, transparent 66%)',
          opacity: halo * 0.85,
          filter: 'blur(16px)',
        }}
      />

      <div
        style={{
          position: 'absolute',
          left: 540 - 122 * iconScale,
          top: 700 - 122 * iconScale,
          width: 244 * iconScale,
          height: 244 * iconScale,
          opacity: iconOpacity,
          filter: 'drop-shadow(0 34px 64px rgba(0,0,0,0.62))',
        }}
      >
        <img
          src={staticFile('app-icon.png')}
          alt=""
          style={{width: '100%', height: '100%', objectFit: 'contain'}}
        />
      </div>

      <div
        style={{
          position: 'absolute',
          left: 0,
          top: 846,
          width: 1080,
          display: 'flex',
          justifyContent: 'center',
          alignItems: 'center',
          fontFamily: montserrat,
          fontWeight: 900,
          fontSize: 168,
          lineHeight: 0.95,
          letterSpacing: '0.16em',
          color: PROMPT.white,
          whiteSpace: 'nowrap',
        }}
      >
        {LETTERS.map((letter, i) => {
          const start = S7.lettersFrom + i * 2;
          const reveal = morph(frame, start, start + 10, EASE);
          return (
            <div
              key={`${letter}-${i}`}
              style={{
                height: 178,
                display: 'flex',
                alignItems: 'center',
                overflow: 'hidden',
              }}
            >
              <span
                style={{
                  display: 'block',
                  transform: `translateY(${(1 - reveal) * 112}%)`,
                }}
              >
                {letter}
              </span>
            </div>
          );
        })}
      </div>

      <div
        style={{
          position: 'absolute',
          left: 0,
          top: 1088,
          width: 1080,
          textAlign: 'center',
          fontFamily: montserrat,
          fontWeight: 700,
          fontSize: 25,
          letterSpacing: '0.28em',
          color: 'rgba(244,241,251,0.62)',
          opacity: morph(frame, S7.taglineFrom, S7.taglineTo),
          transform: `translateY(${(1 - morph(frame, S7.taglineFrom, S7.taglineTo)) * 12}px)`,
        }}
      >
        БРАУЗЕР С ХАРАКТЕРОМ
      </div>

      <GoldRule
        progress={morph(frame, S7.ruleFrom, S7.ruleTo)}
        top={1052}
        width={420}
        opacity={morph(frame, S7.ruleFrom, S7.ruleFrom + 6)}
      />

      <div
        style={{
          position: 'absolute',
          left: -260 + morph(frame, 26, 48) * 1600,
          top: 830,
          width: 220,
          height: 206,
          transform: 'skewX(-18deg)',
          background:
            'linear-gradient(90deg, transparent, rgba(255,255,255,0.34), rgba(216,178,91,0.50), transparent)',
          filter: 'blur(18px)',
          opacity:
            Math.sin(Math.PI * morph(frame, 26, 48)) *
            morph(frame, 26, 30) *
            0.8,
          mixBlendMode: 'screen',
        }}
      />
    </AbsoluteFill>
  );
};
