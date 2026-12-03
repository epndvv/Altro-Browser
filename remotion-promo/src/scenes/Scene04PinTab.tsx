import React from 'react';
import {AbsoluteFill, staticFile, useCurrentFrame} from 'remotion';
import {BrowserWindow, type BookmarkData} from '../browser/BrowserUI';
import {ProductChrome, type ProductTab} from '../browser/ProductChrome';
import {dark} from '../browser/tokens';
import {TAB_STRIP, tabPositionsFor, tabWidthFor} from '../layout';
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
import {S4} from '../timing';

const TABS: {title: string; mark: string; icon?: string}[] = [
  {title: 'Новая вкладка', mark: 'L'},
  {title: 'YouTube', mark: 'Y', icon: staticFile('youtube-favicon-144.png')},
  {title: 'Документы', mark: 'D'},
  {title: 'Почта', mark: 'P'},
  {title: 'Календарь', mark: 'K'},
  {title: 'Заметки', mark: 'Z'},
  {title: 'Музыка', mark: 'M'},
  {title: 'Настройки', mark: 'N'},
];

const cursorStart: CursorPoint = {x: 920, y: 1480};

const camAt = (frame: number): CameraState => {
  const p = morph(frame, 0, 90);
  const scale = 1.44 + 0.09 * p;
  return focusCamera({x: 540 / scale, y: 205}, {x: 540, y: 205 * scale - 4}, scale);
};

export const Scene04PinTab: React.FC = () => {
  const frame = useCurrentFrame();
  const cam = camAt(frame);

  const original = tabPositionsFor(8, 0);
  const pinnedWidth = tabWidthFor(8, 1);
  const finalOrder = [1, 0, 2, 3, 4, 5, 6, 7];
  const finalPositions = new Map<number, {x: number; width: number}>();
  let fx = TAB_STRIP.startX;
  for (const index of finalOrder) {
    const width = index === 1 ? TAB_STRIP.pinnedWidth : pinnedWidth;
    finalPositions.set(index, {x: fx, width});
    fx += width + TAB_STRIP.gap;
  }

  const pin = morph(frame, S4.pinFrom, S4.pinTo);
  const layout = TABS.map((_, i) => {
    const from = original[i];
    const to = finalPositions.get(i) ?? from;
    return {
      x: from.x + (to.x - from.x) * pin,
      width: from.width + (to.width - from.width) * pin,
    };
  });

  const originalAddX =
    original[original.length - 1].x + original[original.length - 1].width + TAB_STRIP.gap;
  const finalAddX = fx;
  const addX = originalAddX + (finalAddX - originalAddX) * pin;

  const tabs: ProductTab[] = TABS.map((tab, i) => ({
    title: tab.title,
    mark: tab.mark,
    icon: tab.icon,
    pinned: i === 1 && pin > 0.5,
    active: i === 0,
    opacity: 1,
  }));

  const tabOneCenter = {
    x: original[1].x + original[1].width / 2,
    y: 24,
  };
  const menuX = Math.min(original[1].x + 34, 1080 - 228);
  const pinRow = {x: menuX + 112, y: 42 + 6 + 3 * 32 + 16};

  const rightClick = toScreen(tabOneCenter, camAt(S4.rightClick));
  const pinClick = toScreen(pinRow, camAt(S4.clickPin));

  const cursorToTab = toScreen(tabOneCenter, camAt(S4.rightClick));
  const cursorToPin = toScreen(pinRow, camAt(S4.clickPin));

  const menuProgress =
    morph(frame, S4.menuOpenFrom, S4.menuOpenTo) *
    (1 - morph(frame, S4.clickPin, S4.clickPin + 8));

  const glow = morph(frame, S4.shimmerFrom, S4.shimmerTo);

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
          starFilled
          menu={{
            x: menuX,
            y: 42,
            progress: menuProgress,
            highlight: 'pin',
          }}
        />

        <div
          style={{
            position: 'absolute',
            left: layout[1].x - 5,
            top: 2,
            width: layout[1].width + 10,
            height: 36,
            borderRadius: 9,
            border: '2px solid rgba(216,178,91,0.95)',
            boxShadow: `0 0 ${28 + 24 * glow}px rgba(216,178,91,${0.5 * glow + 0.12})`,
            opacity: glow,
            zIndex: 40,
          }}
        />
        <div
          style={{
            position: 'absolute',
            left: layout[1].x - 10,
            top: -3,
            width: layout[1].width + 20,
            height: 46,
            borderRadius: 12,
            background:
              'radial-gradient(circle, rgba(216,178,91,0.40), transparent 68%)',
            opacity: glow * 0.9,
            filter: 'blur(5px)',
            zIndex: 40,
          }}
        />
      </CameraAt>

      <Headline
        words={[{text: 'ЗАКРЕПИ', gold: true}]}
        start={S4.titleIn}
        holdUntil={S4.titleHold}
        exitUntil={S4.titleOut}
        exitTravel={-40}
        fadeOut
        top={640}
      />

      {frame >= S4.cursorIn && frame <= 66 && (
        <Cursor
          segments={[
            {
              fromFrame: S4.cursorIn,
              toFrame: S4.rightClick,
              from: cursorStart,
              control: {x: 760, y: 980},
              to: cursorToTab,
            },
            {
              fromFrame: S4.rightClick + 4,
              toFrame: S4.clickPin,
              from: cursorToTab,
              control: {x: (cursorToTab.x + cursorToPin.x) / 2 + 30, y: cursorToTab.y + 130},
              to: cursorToPin,
            },
            {
              fromFrame: S4.clickPin + 8,
              toFrame: S4.clickPin + 22,
              from: cursorToPin,
              control: {x: 760, y: 1100},
              to: {x: 1220, y: 1500},
            },
          ]}
          clicks={[
            {frame: S4.rightClick, point: rightClick},
            {frame: S4.clickPin, point: pinClick},
          ]}
          opacity={1 - morph(frame, S4.clickPin + 14, S4.clickPin + 24)}
        />
      )}
    </AbsoluteFill>
  );
};
