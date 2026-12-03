import React from 'react';
import {Composition} from 'remotion';
import {
  Promo,
  promoDurationInFrames,
  promoFps,
  promoHeight,
  promoWidth,
} from './Promo';

export const RemotionRoot: React.FC = () => {
  return (
    <Composition
      id="Promo"
      component={Promo}
      durationInFrames={promoDurationInFrames}
      fps={promoFps}
      width={promoWidth}
      height={promoHeight}
    />
  );
};
