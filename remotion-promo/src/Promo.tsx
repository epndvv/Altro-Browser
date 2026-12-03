import React from 'react';
import {AbsoluteFill, Audio, Sequence, staticFile} from 'remotion';
import {PROMPT} from './motion';
import {Scene01IconToWindow} from './scenes/Scene01IconToWindow';
import {Scene02Bookmark} from './scenes/Scene02Bookmark';
import {Scene03ManyTabs} from './scenes/Scene03ManyTabs';
import {Scene04PinTab} from './scenes/Scene04PinTab';
import {Scene05Palette} from './scenes/Scene05Palette';
import {Scene06LightTheme} from './scenes/Scene06LightTheme';
import {Scene07Outro} from './scenes/Scene07Outro';
import {CutTransition} from './cinematics';
import {
  durationOf,
  HEIGHT,
  SCENES,
  TOTAL_FRAMES,
  WIDTH,
} from './timing';

export const promoWidth = WIDTH;
export const promoHeight = HEIGHT;
export const promoFps = 30;
export const promoDurationInFrames = TOTAL_FRAMES;

const ORDER = [
  ['iconToWindow', Scene01IconToWindow],
  ['bookmark', Scene02Bookmark],
  ['manyTabs', Scene03ManyTabs],
  ['pinTab', Scene04PinTab],
  ['palette', Scene05Palette],
  ['lightTheme', Scene06LightTheme],
  ['outro', Scene07Outro],
] as const;

export const Promo: React.FC = () => {
  return (
    <AbsoluteFill
      style={{
        width: WIDTH,
        height: HEIGHT,
        backgroundColor: PROMPT.bgDeep,
        overflow: 'hidden',
      }}
    >
      {ORDER.map(([name, Component]) => (
        <Sequence
          key={name}
          from={SCENES[name].from}
          durationInFrames={durationOf(name)}
        >
          <Component />
        </Sequence>
      ))}

      <CutTransition />
      <Audio src={staticFile('audio/soundtrack.wav')} />
    </AbsoluteFill>
  );
};
