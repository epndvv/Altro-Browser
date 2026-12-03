import React from 'react';
import {AbsoluteFill, staticFile, useCurrentFrame} from 'remotion';
import {BrowserWindow, type BookmarkData} from '../browser/BrowserUI';
import {ProductChrome, type ProductTab} from '../browser/ProductChrome';
import {dark} from '../browser/tokens';
import {TAB_STRIP, tabWidthFor} from '../layout';
import {CinemaBackdrop} from '../cinematics';
import {
  CameraAt,
  Cursor,
  focusCamera,
  Headline,
  morph,
  PROMPT,
  toScreen,
  type CameraState,
  type CursorPoint,
} from '../motion';
import {S3} from '../timing';

const TITLES: {title: string; mark: string; icon?: string}[] = [
  {title: 'Новая вкладка', mark: 'L'},
  {title: 'YouTube', mark: 'Y', icon: staticFile('youtube-favicon-144.png')},
  {title: 'Документы', mark: 'D'},
  {title: 'Почта', mark: 'P'},
  {title: 'Календарь', mark: 'K'},
  {title: 'Заметки', mark: 'Z'},
  {title: 'Музыка', mark: 'M'},
  {title: 'Настройки', mark: 'N'},
];

const cursorStart: CursorPoint = {x: 880, y: 1510};

const ADD_BREAKPOINTS: {frame: number; x: number}[] = [
  {frame: 0, x: 430},
  {frame: 14, x: 430},
  {frame: 24, x: 634},
  {frame: 34, x: 838},
  {frame: 44, x: 932},
  {frame: 120, x: 932},
];

const addXAt = (frame: number): number => {
  for (let i = 0; i < ADD_BREAKPOINTS.length - 1; i++) {
    const a = ADD_BREAKPOINTS[i];
    const b = ADD_BREAKPOINTS[i + 1];
    if (frame <= b.frame) {
      return a.x + (b.x - a.x) * morph(frame, a.frame, b.frame);
    }
  }
  return ADD_BREAKPOINTS[ADD_BREAKPOINTS.length - 1].x;
};

const camAt = (frame: number): CameraState => {
  const track = morph(frame, 0, 68);
  const pull = morph(frame, 68, 98);
  const scale = 1.36 + 0.22 * track + (1.06 - 1.58) * pull;
  const clampFocus = (value: number) =>
    Math.min(1080 - 540 / scale, Math.max(540 / scale, value));
  const tracked = clampFocus(addXAt(frame) - 120);
  const focusX = tracked * (1 - pull) + 540 * pull;
  return focusCamera(
    {x: focusX, y: 20},
    {x: 540, y: 20 * scale - 2},
    scale,
  );
};

export const Scene03ManyTabs: React.FC = () => {
  const frame = useCurrentFrame();
  const cam = camAt(frame);

  let completed = 0;
  let grow = 0;
  for (const entry of S3.tabEntries) {
    if (frame >= entry + S3.tabGrow) completed++;
    else if (frame >= entry) {
      grow = morph(frame, entry, entry + S3.tabGrow);
      break;
    }
  }

  const baseCount = 2 + completed;
  const nextCount = baseCount + 1;
  const baseWidth = tabWidthFor(baseCount);
  const nextWidth = tabWidthFor(nextCount);
  const widths: number[] = [];
  for (let i = 0; i < baseCount; i++) {
    widths.push(grow > 0 ? baseWidth + (nextWidth - baseWidth) * grow : baseWidth);
  }
  if (grow > 0) widths.push(nextWidth * grow);

  const layout: {x: number; width: number}[] = [];
  let x = TAB_STRIP.startX;
  for (const width of widths) {
    layout.push({x, width});
    x += width + TAB_STRIP.gap;
  }
  const addX = x;

  const tabs: ProductTab[] = widths.map((_, i) => {
    const base = TITLES[i];
    const isNew = i === baseCount && grow > 0;
    return {
      title: base.title,
      mark: base.mark,
      icon: base.icon,
      active: i === 0,
      loading: i === 2 && frame >= 34 && frame < 56,
      opacity: isNew ? grow : 1,
      scale: isNew ? 0.9 + 0.1 * grow : 1,
    };
  });

  const clickTargets = S3.tabEntries.map((entry) =>
    toScreen({x: addXAt(entry), y: 24}, camAt(entry)),
  );

  const segments = clickTargets.map((target, i) => ({
    fromFrame: i === 0 ? S3.cursorIn : S3.tabEntries[i - 1],
    toFrame: S3.tabEntries[i],
    from: i === 0 ? cursorStart : clickTargets[i - 1],
    control: {
      x: i === 0 ? 760 : (clickTargets[i - 1].x + target.x) / 2,
      y: i === 0 ? 900 : target.y + 90,
    },
    to: target,
  }));

  const addPulse = S3.tabEntries.reduce((best, entry) => {
    const value = Math.max(0, 1 - Math.abs(frame - entry) / 2.5);
    return Math.max(best, value);
  }, 0);

  const bookmarks: BookmarkData[] = [
    {
      title: 'YouTube',
      url: 'youtube.com',
      initial: 'Y',
      icon: staticFile('youtube-favicon-144.png'),
      progress: 1,
    },
  ];

  return (
    <AbsoluteFill style={{overflow: 'hidden', background: PROMPT.bgDeep}}>
      <CinemaBackdrop />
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
          layout={layout}
          addX={addX}
          addPulse={addPulse}
          starFilled
        />
      </CameraAt>

      <Headline
        words={[{text: 'ВКЛАДКИ'}]}
        start={S3.titleIn}
        holdUntil={S3.titleHold}
        exitUntil={S3.titleOut}
        exitTravel={-120}
        fadeOut
        top={430}
      />

      {frame >= S3.cursorIn && frame <= 86 && (
        <Cursor
          segments={segments}
          clicks={S3.tabEntries.map((entry, i) => ({
            frame: entry,
            point: clickTargets[i],
          }))}
          opacity={1 - morph(frame, 66, 74)}
        />
      )}
    </AbsoluteFill>
  );
};
