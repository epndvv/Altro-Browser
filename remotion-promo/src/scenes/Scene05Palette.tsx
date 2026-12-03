import React from 'react';
import {AbsoluteFill, staticFile, useCurrentFrame} from 'remotion';
import {BrowserWindow, type BookmarkData} from '../browser/BrowserUI';
import {CommandPalette, type PaletteResult} from '../browser/CommandPalette';
import {ProductChrome, type ProductTab} from '../browser/ProductChrome';
import {dark} from '../browser/tokens';
import {TAB_STRIP, tabWidthFor} from '../layout';
import {CinemaBackdrop} from '../cinematics';
import {CameraAt, focusCamera, morph, PROMPT, type CameraState} from '../motion';
import {montserrat} from '../fonts';
import {S5} from '../timing';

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

const ALL_RESULTS: PaletteResult[] = [
  {id: 'new', label: 'Новая вкладка', hint: 'Ctrl+T', icon: 'plus'},
  {id: 'close', label: 'Закрыть вкладку', hint: 'Ctrl+W', icon: 'close'},
  {id: 'history', label: 'Открыть историю', hint: 'Ctrl+H', icon: 'search'},
  {id: 'downloads', label: 'Открыть загрузки', hint: 'Ctrl+J', icon: 'download'},
  {id: 'settings', label: 'Открыть настройки', hint: 'страница', icon: 'command'},
  {id: 'focus', label: 'Перейти к адресной строке', hint: 'Ctrl+L', icon: 'search'},
  {id: 'reload', label: 'Обновить страницу', hint: 'Ctrl+R', icon: 'reload'},
  {id: 'bookmark', label: 'Добавить закладку', hint: 'Ctrl+D', icon: 'star'},
  {id: 'clear', label: 'Очистить историю', hint: 'история', icon: 'trash'},
  {id: 'theme', label: 'Переключить на светлую тему', hint: 'тема', icon: 'sun'},
];

const QUERY = 'тема';

const filterResults = (value: string): PaletteResult[] => {
  const needle = value.trim().toLowerCase();
  if (!needle) return ALL_RESULTS;
  return ALL_RESULTS.filter(
    (item) =>
      item.label.toLowerCase().includes(needle) ||
      item.hint.toLowerCase().includes(needle),
  );
};

const PALETTE_ROW = 33.6;
const paletteListHeight = (count: number) =>
  16 + Math.max(1, Math.min(8, count)) * PALETTE_ROW;

/** Плавно схлопывает список, когда запрос сужает выдачу. */
const paletteHeightAt = (frame: number): number => {
  const chars = Math.min(
    QUERY.length,
    Math.max(0, Math.floor((frame - S5.typeFrom) / S5.typeStep) + 1),
  );
  const heightFor = (n: number) =>
    paletteListHeight(filterResults(QUERY.slice(0, n)).length);
  if (frame < S5.typeFrom) return heightFor(0);
  const prev = heightFor(Math.max(0, chars - 1));
  const current = heightFor(chars);
  const stageStart = S5.typeFrom + (chars - 1) * S5.typeStep;
  return prev + (current - prev) * morph(frame, stageStart, stageStart + 5);
};

const camAt = (frame: number): CameraState => {
  const p = morph(frame, 0, 90);
  return focusCamera({x: 540, y: 470}, {x: 540, y: 620 - 14 * p}, 1.55 + 0.03 * p);
};

const Keycap: React.FC<{
  label: string;
  gold?: boolean;
  press: number;
  width?: number;
  left: number;
  top: number;
}> = ({label, gold = false, press, width = 170, left, top}) => (
  <div
    style={{
      position: 'absolute',
      left,
      top,
      width,
      height: 150,
      display: 'grid',
      placeItems: 'center',
      borderRadius: 26,
      border: '1px solid rgba(255,255,255,0.16)',
      background:
        'linear-gradient(180deg, #2c2738 0%, #1b1724 54%, #131019 100%)',
      boxShadow:
        '0 22px 46px rgba(0,0,0,0.55), inset 0 1px rgba(255,255,255,0.18), inset 0 -8px 18px rgba(0,0,0,0.5)',
      transform: `translateY(${press * 8}px) scale(${1 - press * 0.035})`,
      fontFamily: montserrat,
      fontWeight: 800,
      fontSize: 58,
      letterSpacing: '-0.02em',
      color: gold ? '#e6c77b' : '#f4f1fb',
      textShadow: gold ? '0 0 26px rgba(216,178,91,0.42)' : 'none',
    }}
  >
    {label}
  </div>
);

export const Scene05Palette: React.FC = () => {
  const frame = useCurrentFrame();
  const cam = camAt(frame);

  const width = tabWidthFor(8, 1);
  const layout: {x: number; width: number}[] = [];
  let x = TAB_STRIP.startX;
  for (let i = 0; i < 8; i++) {
    const itemWidth = i === 0 ? TAB_STRIP.pinnedWidth : width;
    layout.push({x, width: itemWidth});
    x += itemWidth + TAB_STRIP.gap;
  }
  const addX = x;

  const tabs: ProductTab[] = TABS.map((tab, i) => ({
    title: tab.title,
    mark: tab.mark,
    icon: tab.icon,
    pinned: tab.pinned,
    active: i === 1,
  }));

  const typed = Math.min(
    QUERY.length,
    Math.max(0, Math.floor((frame - S5.typeFrom) / S5.typeStep) + 1),
  );
  const query = frame >= S5.typeFrom ? QUERY.slice(0, typed) : '';
  const results = filterResults(query);

  const paletteProgress =
    morph(frame, S5.paletteOpenFrom, S5.paletteOpenTo) *
    (1 - morph(frame, S5.paletteCloseFrom, S5.paletteCloseTo));

  const keycapsOut = morph(frame, S5.keycapsOut, S5.keycapsOut + 10);
  const keycapsIn = morph(frame, 0, 8);
  const ctrlPress =
    Math.max(0, 1 - Math.abs(frame - S5.ctrlPress) / 2.5) * (1 - keycapsOut);
  const kPress =
    Math.max(0, 1 - Math.abs(frame - S5.kPress) / 2.5) * (1 - keycapsOut);

  const selectPulse =
    Math.max(0, 1 - Math.abs(frame - S5.select) / 3) +
    Math.max(0, 1 - Math.abs(frame - S5.enter) / 2);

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
        <ProductChrome t={dark} tabs={tabs} layout={layout} addX={addX} starFilled />
        <CommandPalette
          t={dark}
          progress={paletteProgress}
          query={query}
          selected={0}
          results={results}
          enterPulse={selectPulse}
          listHeight={paletteHeightAt(frame)}
        />
      </CameraAt>

      {frame < S5.paletteOpenTo + 6 && (
        <div
          style={{
            position: 'absolute',
            inset: 0,
            opacity: keycapsIn * (1 - keycapsOut),
            transform: `translateY(${-70 * keycapsOut}px)`,
            pointerEvents: 'none',
          }}
        >
          <Keycap
            label="Ctrl"
            width={230}
            left={303}
            top={690}
            press={ctrlPress}
          />
          <div
            style={{
              position: 'absolute',
              left: 559,
              top: 730,
              width: 42,
              textAlign: 'center',
              fontFamily: montserrat,
              fontWeight: 700,
              fontSize: 44,
              color: 'rgba(244,241,251,0.46)',
            }}
          >
            +
          </div>
          <Keycap
            label="K"
            gold
            width={150}
            left={627}
            top={690}
            press={kPress}
          />
        </div>
      )}
    </AbsoluteFill>
  );
};
