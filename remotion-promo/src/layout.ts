/**
 * Все позиции интерфейса и курсора в координатах кадра 1080×1920.
 * Курсор использует те же константы, что и элементы UI.
 */
export const FRAME = {width: 1080, height: 1920} as const;

export const SAFE = {left: 90, right: 90, top: 220, bottom: 350} as const;

export const CHROME = {
  x: 0,
  y: 0,
  width: FRAME.width,
  tabbarHeight: 40,
  toolbarHeight: 44,
  height: 84,
} as const;

export const BRAND = {
  iconSize: 52,
  rowY: 700,
  rowWidth: 202,
  rowX: (FRAME.width - 202) / 2,
  textFontSize: 28,
  letterSpacing: 0.22,
} as const;

export const BRAND_ICON_CENTER = {
  x: BRAND.rowX + BRAND.iconSize / 2,
  y: BRAND.rowY + BRAND.iconSize / 2,
} as const;

export const SEARCH = {
  x: 60,
  y: 820,
  width: 960,
  height: 92,
  radius: 24,
  fontSize: 26,
} as const;

export const BOOKMARKS_TITLE = {
  x: 60,
  y: 1000,
  width: 960,
  height: 30,
  fontSize: 22,
} as const;

export const GRID = {
  x: 60,
  y: 1060,
  width: 960,
  tileWidth: 208,
  tileHeight: 260,
  gap: 20,
} as const;

const TWO_TILE_START_X = (FRAME.width - (GRID.tileWidth * 2 + GRID.gap)) / 2;

/** Центр плитки «+ Добавить», когда закладок ещё нет. */
export const ADD_TILE_CENTER_SINGLE = {
  x: FRAME.width / 2,
  y: GRID.y + GRID.tileHeight / 2,
} as const;

/** Центр плитки YouTube после сохранения закладки. */
export const YOUTUBE_TILE_CENTER = {
  x: TWO_TILE_START_X + GRID.tileWidth / 2,
  y: GRID.y + GRID.tileHeight / 2,
} as const;

export const DIALOG = {
  x: 70,
  y: 700,
  width: 940,
  height: 476,
  radius: 28,
  padding: 36,
} as const;

export const DIALOG_CENTER = {
  x: DIALOG.x + DIALOG.width / 2,
  y: DIALOG.y + DIALOG.height / 2,
} as const;

export const TITLE_FIELD = {
  x: DIALOG.x + DIALOG.padding,
  y: 838,
  width: DIALOG.width - DIALOG.padding * 2,
  height: 72,
  fontSize: 25,
} as const;

export const TITLE_FIELD_CENTER = {
  x: TITLE_FIELD.x + TITLE_FIELD.width / 2,
  y: TITLE_FIELD.y + TITLE_FIELD.height / 2,
} as const;

export const URL_FIELD = {
  x: DIALOG.x + DIALOG.padding,
  y: 972,
  width: DIALOG.width - DIALOG.padding * 2,
  height: 72,
  fontSize: 25,
} as const;

export const URL_FIELD_CENTER = {
  x: URL_FIELD.x + URL_FIELD.width / 2,
  y: URL_FIELD.y + URL_FIELD.height / 2,
} as const;

export const BUTTONS_Y = 1076;
export const BUTTON_HEIGHT = 64;

export const SAVE_BUTTON = {
  x: DIALOG.x + DIALOG.width - DIALOG.padding - 132 - 16 - 172,
  y: BUTTONS_Y,
  width: 172,
  height: BUTTON_HEIGHT,
  fontSize: 24,
} as const;

export const SAVE_BUTTON_CENTER = {
  x: SAVE_BUTTON.x + SAVE_BUTTON.width / 2,
  y: SAVE_BUTTON.y + SAVE_BUTTON.height / 2,
} as const;

export const CANCEL_BUTTON = {
  x: DIALOG.x + DIALOG.width - DIALOG.padding - 132,
  y: BUTTONS_Y,
  width: 132,
  height: BUTTON_HEIGHT,
  fontSize: 24,
} as const;

export const ICON_START = {x: FRAME.width / 2, y: 960} as const;
export const ICON_START_SIZE = 360;

/** Геометрия полосы вкладок: те же пропорции, что в app.css браузера. */
export const TAB_STRIP = {
  startX: 8,
  gap: 4,
  addWidth: 28,
  addGap: 4,
  windowControlsWidth: 126,
  dragMin: 8,
  pinnedWidth: 30,
  minWidth: 48,
  maxWidth: 200,
  height: 40,
  tabHeight: 32,
  toolbarHeight: 44,
} as const;

export const TAB_STRIP_AVAILABLE =
  FRAME.width -
  TAB_STRIP.startX -
  TAB_STRIP.addWidth -
  TAB_STRIP.addGap -
  TAB_STRIP.windowControlsWidth -
  TAB_STRIP.dragMin;

const clampNumber = (value: number, min: number, max: number) =>
  Math.min(max, Math.max(min, value));

/** Ширина вкладки при текущем количестве вкладок и закреплённых. */
export const tabWidthFor = (count: number, pinnedCount = 0): number => {
  if (count <= 0) return 0;
  const unpinned = Math.max(0.001, count - pinnedCount);
  const usable =
    TAB_STRIP_AVAILABLE -
    pinnedCount * TAB_STRIP.pinnedWidth -
    TAB_STRIP.gap * Math.max(0, count - 1);
  return clampNumber(usable / unpinned, TAB_STRIP.minWidth, TAB_STRIP.maxWidth);
};

/** Позиции и ширины вкладок при равномерном заполнении полосы. */
export const tabPositionsFor = (
  count: number,
  pinnedCount = 0,
): {x: number; width: number}[] => {
  const width = tabWidthFor(count, pinnedCount);
  const result: {x: number; width: number}[] = [];
  let x = TAB_STRIP.startX;
  for (let i = 0; i < count; i++) {
    const itemWidth = i < pinnedCount ? TAB_STRIP.pinnedWidth : width;
    result.push({x, width: itemWidth});
    x += itemWidth + TAB_STRIP.gap;
  }
  return result;
};
