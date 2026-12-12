import React from 'react';
import {AbsoluteFill, interpolate, staticFile, useCurrentFrame} from 'remotion';
import {BROWSER_FONT} from '../browser/tokens';
import {
  BRAND,
  BRAND_ICON_CENTER,
  ICON_START,
  ICON_START_SIZE,
} from '../layout';
import {EASE_IN_OUT, Headline, morph, PROMPT} from '../motion';
import {S1} from '../timing';

export const Scene01IconToWindow: React.FC = () => {
  const frame = useCurrentFrame();
  const appIcon = staticFile('app-icon.png');

  const iconOpacity = morph(frame, S1.iconIn, S1.iconIn + 6);
  const iconMove = morph(frame, S1.iconMoveFrom, S1.iconMoveTo, EASE_IN_OUT);
  const iconX = ICON_START.x + (BRAND_ICON_CENTER.x - ICON_START.x) * iconMove;
  const iconY = ICON_START.y + (BRAND_ICON_CENTER.y - ICON_START.y) * iconMove;
  const iconSize = ICON_START_SIZE + (BRAND.iconSize - ICON_START_SIZE) * iconMove;
  const brandText = morph(frame, S1.brandTextFrom, S1.brandTextTo);

  return (
    <AbsoluteFill
      style={{
        background: `radial-gradient(circle at 50% 46%, #1a1030 0%, ${PROMPT.bg} 58%, ${PROMPT.bgDeep} 100%)`,
      }}
    >
      {iconOpacity > 0 && (
        <>
          <img
            src={appIcon}
            alt=""
            style={{
              position: 'absolute',
              left: iconX - iconSize / 2,
              top: iconY - iconSize / 2,
              width: iconSize,
              height: iconSize,
              objectFit: 'contain',
              opacity: iconOpacity,
              zIndex: 20,
            }}
          />
          <div
            style={{
              position: 'absolute',
              left: BRAND.rowX + BRAND.iconSize + 20,
              top: BRAND.rowY + 6,
              fontFamily: BROWSER_FONT,
              fontSize: BRAND.textFontSize,
              fontWeight: 600,
              letterSpacing: `${BRAND.letterSpacing}em`,
              color: PROMPT.white,
              opacity: brandText,
              transform: `translateY(${(1 - brandText) * 8}px)`,
              zIndex: 20,
            }}
          >
            ALTRO
          </div>
        </>
      )}

      <Headline
        words={[{text: 'Altro'}, {text: 'Browser', gold: true}]}
        start={S1.headlineIn}
        holdUntil={S1.headlineHold}
        exitUntil={S1.headlineOut}
        top={620}
      />
    </AbsoluteFill>
  );
};

/** Для проверки размеров иконки вне рендера. */
export const iconSizeAt = (frame: number): number =>
  interpolate(
    frame,
    [S1.iconMoveFrom, S1.iconMoveTo],
    [ICON_START_SIZE, BRAND.iconSize],
    {extrapolateLeft: 'clamp', extrapolateRight: 'clamp', easing: EASE_IN_OUT},
  );
