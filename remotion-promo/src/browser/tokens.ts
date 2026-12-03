/** Значения скопированы из src/styles/tokens.css браузера. */
export const dark = {
  bg: '#0f0f0f',
  surface: '#202124',
  surface2: '#292a2d',
  elevated: '#303134',
  hover: 'rgba(255, 255, 255, 0.06)',
  active: 'rgba(255, 255, 255, 0.1)',
  border: 'rgba(255, 255, 255, 0.08)',
  borderStrong: 'rgba(255, 255, 255, 0.16)',
  text: '#e8eaed',
  muted: '#9aa0a6',
  faint: '#6f7378',
  accent: '#e8eaed',
  accentSoft: 'rgba(255, 255, 255, 0.1)',
  shadowLg: '0 20px 48px rgba(0, 0, 0, 0.55)',
  backdrop: 'rgba(0, 0, 0, 0.42)',
} as const;

export const light = {
  bg: '#ffffff',
  surface: '#f1f3f4',
  surface2: '#dee1e6',
  elevated: '#ffffff',
  hover: 'rgba(0, 0, 0, 0.05)',
  active: 'rgba(0, 0, 0, 0.08)',
  border: 'rgba(0, 0, 0, 0.1)',
  borderStrong: 'rgba(0, 0, 0, 0.18)',
  text: '#202124',
  muted: '#5f6368',
  faint: '#80868b',
  accent: '#202124',
  accentSoft: 'rgba(0, 0, 0, 0.08)',
  shadowLg: '0 20px 48px rgba(0, 0, 0, 0.18)',
  backdrop: 'rgba(0, 0, 0, 0.28)',
} as const;

export type Tokens = typeof dark | typeof light;

/** Логический размер окна браузера; камера показывает его крупными фрагментами. */
export const BROWSER_W = 1600;
export const BROWSER_H = 1000;
export const CHROME_H = 84;
export const TABBAR_H = 40;
export const TOOLBAR_H = 44;
export const BROWSER_FONT = '"Segoe UI", system-ui, -apple-system, sans-serif';
