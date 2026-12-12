import React from 'react';

export type IconName =
  | 'arrowLeft'
  | 'arrowRight'
  | 'reload'
  | 'plus'
  | 'close'
  | 'search'
  | 'command'
  | 'more'
  | 'home'
  | 'moon'
  | 'sun'
  | 'star'
  | 'download'
  | 'check'
  | 'folder'
  | 'trash'
  | 'copy'
  | 'link'
  | 'pin'
  | 'enter'
  | 'altro'
  | 'minimize'
  | 'maximize'
  | 'restore';

/** Paths скопированы 1:1 из src/components/ui/Icon.tsx браузера. */
const paths: Record<IconName, string> = {
  arrowLeft: 'M19 12H5M12 19l-7-7 7-7',
  arrowRight: 'M5 12h14M12 5l7 7-7 7',
  reload: 'M20.5 12a8.5 8.5 0 1 1-2.5-6M20.5 4v5h-5',
  plus: 'M12 5v14M5 12h14',
  close: 'M18 6 6 18M6 6l12 12',
  search: 'M10.8 18.6a7.8 7.8 0 1 0 0-15.6 7.8 7.8 0 0 0 0 15.6ZM21 21l-4.4-4.4',
  command:
    'M15 6v12a3 3 0 1 0 3-3H6a3 3 0 1 0 3 3V6a3 3 0 1 0-3 3h12a3 3 0 1 0-3-3Z',
  more: 'M5 12h.01M12 12h.01M19 12h.01',
  home: 'm3 10 9-7 9 7v10a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V10ZM9 22V12h6v10',
  moon: 'M20 14.5A8.5 8.5 0 0 1 9.5 4a8.5 8.5 0 1 0 10.5 10.5Z',
  sun: 'M12 17a5 5 0 1 0 0-10 5 5 0 0 0 0 10ZM12 2v2M12 20v2M4.9 4.9l1.4 1.4M17.7 17.7l1.4 1.4M2 12h2M20 12h2M4.9 19.1l1.4-1.4M17.7 6.3l1.4-1.4',
  star: 'm12 3.6 2.6 5.3 5.8.8-4.2 4.1 1 5.8-5.2-2.8-5.2 2.8 1-5.8-4.2-4.1 5.8-.8L12 3.6Z',
  download: 'M12 3v12M7.5 10.5 12 15l4.5-4.5M4 20h16',
  check: 'm5 12.5 4.5 4.5L19 7.5',
  folder: 'M3 7h6l2 2h10v10H3V7Z',
  trash: 'M4 7h16M9 7V4h6v3M6 7l1 13h10l1-13M10 11v6M14 11v6',
  copy: 'M9 9h11v11H9ZM5 15H4V4h11v1',
  link: 'M10 13a5 5 0 0 0 7.5.5l2-2a5 5 0 0 0-7-7l-1 1M14 11a5 5 0 0 0-7.5-.5l-2 2a5 5 0 0 0 7 7l1-1',
  pin: 'M9 4h6l-1 6 3 3v2H7v-2l3-3-1-6ZM12 15v5',
  enter: 'M9 10 4 15l5 5M4 15h9a7 7 0 0 0 7-7V4',
  altro:
    'M8 9h8l1 6H7l1-6ZM6 15h12M9.5 15c-1 1.3-1.5 3-1.5 4.7 0 2.3 1.8 4 4 4s4-1.7 4-4c0-1.7-.5-3.4-1.5-4.7M14.2 17.6a2.2 2.2 0 1 0 0 4.4 2.2 2.2 0 0 0 0-4.4ZM16.3 21c.4 1.3 0 2.1-1 2.6',
  minimize: 'M5 12h14',
  maximize: 'M5 5h14v14H5Z',
  restore: 'M9 5h10v10H9ZM5 9h10v10H5Z',
};

export const Icon: React.FC<{
  name: IconName;
  size?: number;
  color?: string;
  filled?: boolean;
}> = ({name, size = 16, color = 'currentColor', filled = false}) => (
  <svg
    width={size}
    height={size}
    viewBox="0 0 24 24"
    fill={filled ? color : 'none'}
    stroke={color}
    strokeWidth={1.7}
    strokeLinecap="round"
    strokeLinejoin="round"
    aria-hidden="true"
  >
    <path d={paths[name]} />
  </svg>
);
