export const FPS = 30;
export const WIDTH = 1080;
export const HEIGHT = 1920;

/** Единый источник таймингов для всех сцен ролика. */
export const SCENES = {
  iconToWindow: {from: 0, to: 76},
  bookmark: {from: 76, to: 300},
  manyTabs: {from: 300, to: 420},
  pinTab: {from: 420, to: 510},
  palette: {from: 510, to: 600},
  lightTheme: {from: 600, to: 660},
  outro: {from: 660, to: 720},
} as const;

export const durationOf = (scene: keyof typeof SCENES) =>
  SCENES[scene].to - SCENES[scene].from;

export const TOTAL_FRAMES = SCENES.outro.to;

/** Пока собираем и проверяем только первые 10 секунд. */
export const PREVIEW_FRAMES = SCENES.bookmark.to;

/** Кадры внутри сцены 0 (локальные). */
export const S1 = {
  headlineIn: 0,
  headlineHold: 20,
  headlineOut: 26,
  iconIn: 26,
  iconMoveFrom: 26,
  iconMoveTo: 58,
  brandTextFrom: 58,
  brandTextTo: 74,
} as const;

/** Кадры внутри сцены 1 (локальные). */
export const S2 = {
  titleIn: 0,
  titleHold: 20,
  titleOut: 26,
  uiFrom: 24,
  uiTo: 36,
  cursorToAddFrom: 36,
  clickAdd: 48,
  dialogOpenFrom: 48,
  dialogOpenTo: 58,
  cursorToTitleFrom: 58,
  clickTitle: 64,
  typeTitleFrom: 64,
  typeTitleTo: 92,
  cursorToUrlFrom: 92,
  clickUrl: 98,
  typeUrlFrom: 98,
  typeUrlTo: 142,
  cursorToSaveFrom: 142,
  clickSave: 150,
  saveResponseTo: 153,
  cursorExitFrom: 152,
  cursorExitTo: 162,
  dialogCloseFrom: 153,
  dialogCloseTo: 162,
  tileFrom: 157,
  tileTo: 168,
  zoomFrom: 161,
  zoomTo: 177,
} as const;

/** Сцена 3 — много вкладок. */
export const S3 = {
  tabEntries: [14, 24, 34, 44, 54, 64],
  tabGrow: 8,
  titleIn: 0,
  titleHold: 26,
  titleOut: 38,
  cursorIn: 4,
  firstClick: 14,
  lastClick: 64,
  cameraFrom: 0,
  cameraTo: 110,
} as const;

/** Сцена 4 — закрепление вкладки. */
export const S4 = {
  titleIn: 0,
  titleHold: 30,
  titleOut: 42,
  cursorIn: 4,
  rightClick: 16,
  menuOpenFrom: 16,
  menuOpenTo: 24,
  cursorToPin: 26,
  clickPin: 36,
  pinFrom: 36,
  pinTo: 48,
  shimmerFrom: 38,
  shimmerTo: 62,
} as const;

/** Сцена 5 — командная палитра Ctrl+K. */
export const S5 = {
  keycapsIn: 0,
  ctrlPress: 9,
  kPress: 15,
  keycapsOut: 18,
  paletteOpenFrom: 18,
  paletteOpenTo: 28,
  typeFrom: 34,
  typeStep: 5,
  select: 58,
  enter: 70,
  paletteCloseFrom: 72,
  paletteCloseTo: 82,
} as const;

/** Сцена 6 — светлая тема. */
export const S6 = {
  revealFrom: 0,
  revealTo: 10,
  titleIn: 10,
  titleHold: 30,
  titleOut: 40,
  cameraFrom: 0,
  cameraTo: 44,
  fadeOutFrom: 50,
  fadeOutTo: 60,
} as const;

/** Сцена 7 — финальный логотип. */
export const S7 = {
  iconIn: 0,
  iconTo: 12,
  lettersFrom: 8,
  lettersTo: 26,
  taglineFrom: 18,
  taglineTo: 30,
  ruleFrom: 22,
  ruleTo: 38,
} as const;
