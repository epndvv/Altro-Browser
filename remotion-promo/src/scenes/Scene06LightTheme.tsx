import React from 'react';
import {AbsoluteFill, staticFile, useCurrentFrame} from 'remotion';
import {BrowserWindow, type BookmarkData} from '../browser/BrowserUI';
import {ProductChrome, type ProductTab} from '../browser/ProductChrome';
import {dark, light} from '../browser/tokens';
import {TAB_STRIP, tabWidthFor} from '../layout';
import {CinemaBackdrop, Flash, GoldRule} from '../cinematics';
import {CameraAt, Headline, morph, PROMPT, type CameraState} from '../motion';
import {S6} from '../timing';

const TABS: {title: string; mark: string; icon?: string; pinned?: boolean}[] = [
  {title: 'YouTube', mark: 'Y', icon: staticFile('youtube-favicon-144.png'), pinned: true},
  {title: 'Новая вкладка', mark: 'L'},
  {title: 'Документы', mark: 'D'},
  {title: 'Почта', mark: 'P'},
  {title: 'Календарь', mark: 'K'},
  {title: 'Заметки', mark: 'Z'},
  {title: 'Музыка', mark: 'M'},
  {title: 'Настройки', mark: 'N'},
];

const width = tabWidthFor(8, 1);
const LAYOUT: {x: number; width: number}[] = [];
let cursorX = TAB_STRIP.startX;
for (let i = 0; i < 8; i++) {
  const itemWidth = i === 0 ? TAB_STRIP.pinnedWidth : width;
  LAYOUT.push({x: cursorX, width: itemWidth});
  cursorX += itemWidth + TAB_STRIP.gap;
}
const ADD_X = cursorX;

const bookmarks: BookmarkData[] = [
  {
    title: 'YouTube',
    url: 'youtube.com',
    initial: 'Y',
    icon: staticFile('youtube-favicon-144.png'),
    progress: 1,
  },
];

const tabs: ProductTab[] = TABS.map((tab, i) => ({
  title: tab.title,
  mark: tab.mark,
  icon: tab.icon,
  pinned: tab.pinned,
  active: i === 1,
}));

export const Scene06LightTheme: React.FC = () => {
  const frame = useCurrentFrame();
  const reveal = morph(frame, S6.revealFrom, S6.revealTo);
  const drift = morph(frame, S6.cameraFrom, S6.cameraTo);
  const cam: CameraState = {scale: 1, x: -7 * drift, y: -4 * drift};

  const fade = morph(frame, S6.fadeOutFrom, S6.fadeOutTo);

  return (
    <AbsoluteFill style={{overflow: 'hidden', background: PROMPT.bgDeep}}>
      <CinemaBackdrop light={reveal} />

      <CameraAt cam={cam}>
        <BrowserWindow
          t={dark}
          bookmarks={bookmarks}
          showChrome={false}
          pageBackground={0.44}
          addTileProgress={1}
        />
        <ProductChrome
          t={dark}
          tabs={tabs}
          layout={LAYOUT}
          addX={ADD_X}
          starFilled
        />
      </CameraAt>

      <div
        style={{
          position: 'absolute',
          inset: 0,
          clipPath: `circle(${reveal * 118}% at 50% 46%)`,
        }}
      >
        <CameraAt cam={cam}>
          <BrowserWindow
            t={light}
            bookmarks={bookmarks}
            showChrome={false}
            pageBackground={1}
            addTileProgress={1}
          />
          <ProductChrome
            t={light}
            tabs={tabs}
            layout={LAYOUT}
            addX={ADD_X}
            starFilled
          />
        </CameraAt>
      </div>

      <Flash progress={reveal} />

      <Headline
        words={[{text: 'ТЕМА'}]}
        start={S6.titleIn}
        holdUntil={S6.titleHold}
        exitUntil={S6.titleOut}
        exitTravel={-60}
        fadeOut
        top={300}
        baseColor="#191521"
        goldColor="#8a6920"
      />
      <GoldRule
        progress={morph(frame, 16, 32)}
        top={524}
        width={300}
        opacity={reveal * (1 - fade)}
      />

      <AbsoluteFill style={{background: '#07040d', opacity: fade}} />
    </AbsoluteFill>
  );
};
