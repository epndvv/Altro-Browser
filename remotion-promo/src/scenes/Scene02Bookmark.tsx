import React from 'react';
import {AbsoluteFill, staticFile, useCurrentFrame} from 'remotion';
import {BrowserWindow, type BookmarkData} from '../browser/BrowserUI';
import {dark} from '../browser/tokens';
import {
  ADD_TILE_CENTER_SINGLE,
  SAVE_BUTTON_CENTER,
  TITLE_FIELD_CENTER,
  URL_FIELD_CENTER,
  YOUTUBE_TILE_CENTER,
} from '../layout';
import {
  CameraAt,
  Cursor,
  Headline,
  morph,
  PROMPT,
  toScreen,
  zoomCamera,
  type CursorPoint,
} from '../motion';
import {S2} from '../timing';

const TITLE_TEXT = 'YouTube';
const URL_TEXT = 'youtube.com';
const cursorStart: CursorPoint = {x: 820, y: 1580};

export const Scene02Bookmark: React.FC = () => {
  const frame = useCurrentFrame();

  const contentProgress = morph(frame, S2.uiFrom, S2.uiTo);
  const pageChromeOpacity = 1 - morph(frame, S2.zoomFrom, S2.zoomFrom + 10);

  const zoom = morph(frame, S2.zoomFrom, S2.zoomTo);
  const cam = zoomCamera(zoom, YOUTUBE_TILE_CENTER, 1.45);
  const camAt = (f: number) =>
    zoomCamera(morph(f, S2.zoomFrom, S2.zoomTo), YOUTUBE_TILE_CENTER, 1.45);

  const dialogProgress =
    morph(frame, S2.dialogOpenFrom, S2.dialogOpenTo) *
    (1 - morph(frame, S2.dialogCloseFrom, S2.dialogCloseTo));

  const titleTyped = TITLE_TEXT.slice(
    0,
    Math.min(
      TITLE_TEXT.length,
      Math.max(0, Math.floor((frame - S2.typeTitleFrom) / 4)),
    ),
  );
  const urlTyped = URL_TEXT.slice(
    0,
    Math.min(
      URL_TEXT.length,
      Math.max(0, Math.floor((frame - S2.typeUrlFrom) / 4)),
    ),
  );

  const caret: 'title' | 'url' | null =
    frame >= S2.typeTitleFrom && frame < S2.clickUrl
      ? 'title'
      : frame >= S2.typeUrlFrom && frame <= S2.clickSave
        ? 'url'
        : null;

  const savePressed = frame >= S2.clickSave && frame <= S2.saveResponseTo;
  const tileProgress = morph(frame, S2.tileFrom, S2.tileTo);
  const bookmarks: BookmarkData[] =
    frame >= S2.tileFrom
      ? [
          {
            title: TITLE_TEXT,
            url: URL_TEXT,
            initial: 'Y',
            icon: staticFile('youtube-favicon-144.png'),
            progress: tileProgress,
          },
        ]
      : [];

  const addAtClick = toScreen(ADD_TILE_CENTER_SINGLE, camAt(S2.clickAdd));
  const titleAtClick = toScreen(TITLE_FIELD_CENTER, camAt(S2.clickTitle));
  const urlAtClick = toScreen(URL_FIELD_CENTER, camAt(S2.clickUrl));
  const saveAtClick = toScreen(SAVE_BUTTON_CENTER, camAt(S2.clickSave));

  return (
    <AbsoluteFill
      style={{
        background: `radial-gradient(circle at 50% 46%, #1a1030 0%, ${PROMPT.bg} 58%, ${PROMPT.bgDeep} 100%)`,
        overflow: 'hidden',
      }}
    >
      <CameraAt cam={cam}>
        <BrowserWindow
          t={dark}
          bookmarks={bookmarks}
          showChrome={false}
          brandTextProgress={1}
          chromeOpacity={0}
          contentProgress={contentProgress}
          addTileProgress={morph(frame, S2.clickAdd, S2.clickAdd + 4)}
          pageChromeOpacity={pageChromeOpacity}
          dialog={
            dialogProgress > 0
              ? {
                  progress: dialogProgress,
                  title: titleTyped,
                  url: urlTyped,
                  caret,
                  savePressed,
                  from: ADD_TILE_CENTER_SINGLE,
                }
              : undefined
          }
        />
      </CameraAt>

      <Headline
        words={[{text: 'ЗАКЛАДКИ', gold: true}]}
        start={S2.titleIn}
        holdUntil={S2.titleHold}
        exitUntil={S2.titleOut}
        top={300}
      />

      {frame >= S2.cursorToAddFrom && (
        <Cursor
          segments={[
            {
              fromFrame: S2.cursorToAddFrom,
              toFrame: S2.clickAdd,
              from: cursorStart,
              control: {x: 700, y: 1420},
              to: addAtClick,
            },
            {
              fromFrame: S2.dialogOpenTo,
              toFrame: S2.clickTitle,
              from: toScreen(ADD_TILE_CENTER_SINGLE, camAt(S2.dialogOpenTo)),
              control: {x: addAtClick.x + 110, y: titleAtClick.y + 120},
              to: titleAtClick,
            },
            {
              fromFrame: S2.typeTitleTo,
              toFrame: S2.clickUrl,
              from: toScreen(TITLE_FIELD_CENTER, camAt(S2.typeTitleTo)),
              control: {x: titleAtClick.x + 120, y: urlAtClick.y - 60},
              to: urlAtClick,
            },
            {
              fromFrame: S2.typeUrlTo,
              toFrame: S2.clickSave,
              from: toScreen(URL_FIELD_CENTER, camAt(S2.typeUrlTo)),
              control: {x: saveAtClick.x - 130, y: urlAtClick.y + 60},
              to: saveAtClick,
            },
            {
              fromFrame: S2.cursorExitFrom,
              toFrame: S2.cursorExitTo,
              from: saveAtClick,
              control: {x: 960, y: 1320},
              to: {x: 1160, y: 1480},
            },
          ]}
          clicks={[
            {frame: S2.clickAdd, point: addAtClick},
            {frame: S2.clickTitle, point: titleAtClick},
            {frame: S2.clickUrl, point: urlAtClick},
            {frame: S2.clickSave, point: saveAtClick},
          ]}
        />
      )}
    </AbsoluteFill>
  );
};
