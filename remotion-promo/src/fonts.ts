import {loadFont} from '@remotion/google-fonts/Montserrat';

const {fontFamily, waitUntilDone} = loadFont('normal', {
  weights: ['800', '900'],
  subsets: ['cyrillic', 'latin'],
});

export const montserrat = fontFamily;

/** fitText можно вызывать только после resolve этого промиса. */
export const fontReady = waitUntilDone();
