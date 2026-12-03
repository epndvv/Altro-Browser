import React from 'react';
import {staticFile} from 'remotion';
import {Icon} from './icons';
import {BROWSER_FONT, type Tokens} from './tokens';
import {
  BOOKMARKS_TITLE,
  BRAND,
  BRAND_ICON_CENTER,
  BUTTON_HEIGHT,
  CANCEL_BUTTON,
  CHROME,
  DIALOG,
  DIALOG_CENTER,
  FRAME,
  GRID,
  SAVE_BUTTON,
  SEARCH,
  TITLE_FIELD,
  URL_FIELD,
} from '../layout';

export interface TabData {
  title: string;
  url: string;
  pinned?: boolean;
}

export interface BookmarkData {
  title: string;
  url: string;
  initial: string;
  icon?: string;
  progress?: number;
}

const iconBtn: React.CSSProperties = {
  width: 32,
  height: 32,
  display: 'flex',
  alignItems: 'center',
  justifyContent: 'center',
  border: 0,
  borderRadius: '50%',
  background: 'transparent',
};

export const Chrome: React.FC<{t: Tokens; opacity?: number}> = ({t, opacity = 1}) => (
  <div
    style={{
      position: 'absolute',
      left: CHROME.x,
      top: CHROME.y,
      width: CHROME.width,
      height: CHROME.height,
      display: 'flex',
      flexDirection: 'column',
      background: t.surface,
      fontFamily: BROWSER_FONT,
      opacity,
    }}
  >
    <div
      style={{
        height: CHROME.tabbarHeight,
        display: 'flex',
        alignItems: 'flex-end',
        gap: 4,
        paddingLeft: 8,
        background: t.surface2,
      }}
    >
      <div
        style={{
          width: 180,
          height: 32,
          display: 'flex',
          alignItems: 'center',
          gap: 8,
          padding: '0 7px 0 10px',
          borderRadius: '8px 8px 0 0',
          background: t.surface,
          color: t.text,
          fontSize: 12.5,
        }}
      >
        <span
          style={{
            width: 14,
            height: 14,
            display: 'grid',
            placeItems: 'center',
            borderRadius: 4,
            background: t.accentSoft,
            color: t.muted,
            fontSize: 9,
          }}
        >
          L
        </span>
        <span style={{flex: 1}}>Новая вкладка</span>
        <Icon name="close" size={12} color={t.faint} />
      </div>
      <span
        style={{
          width: 28,
          height: 32,
          display: 'grid',
          placeItems: 'center',
          color: t.muted,
        }}
      >
        <Icon name="plus" size={15} color={t.muted} />
      </span>
      <span style={{flex: 1}} />
      {(['minimize', 'maximize', 'close'] as const).map((name) => (
        <span
          key={name}
          style={{
            width: 42,
            height: CHROME.tabbarHeight,
            display: 'grid',
            placeItems: 'center',
            color: t.muted,
          }}
        >
          <Icon name={name} size={name === 'close' ? 13 : 12} color={t.muted} />
        </span>
      ))}
    </div>

    <div
      style={{
        height: CHROME.toolbarHeight,
        display: 'flex',
        alignItems: 'center',
        gap: 10,
        padding: '0 10px',
        background: t.surface,
        borderBottom: `1px solid ${t.border}`,
      }}
    >
      <div style={{display: 'flex', alignItems: 'center', gap: 2}}>
        {(['arrowLeft', 'arrowRight', 'reload'] as const).map((name) => (
          <span key={name} style={iconBtn}>
            <Icon name={name} size={16} color={name === 'arrowLeft' ? t.faint : t.muted} />
          </span>
        ))}
      </div>
      <span style={{flex: 1}} />
      <span style={iconBtn}>
        <Icon name="star" size={15} color={t.muted} />
      </span>
      <span style={iconBtn}>
        <Icon name="download" size={15} color={t.muted} />
      </span>
      <span style={iconBtn}>
        <Icon name="command" size={15} color={t.muted} />
      </span>
      <span style={iconBtn}>
        <Icon name="more" size={16} color={t.muted} />
      </span>
    </div>
  </div>
);

const Caret: React.FC<{color: string}> = ({color}) => (
  <span style={{width: 2, height: 30, marginLeft: 4, background: color}} />
);

export const NewTabPage: React.FC<{
  t: Tokens;
  bookmarks: BookmarkData[];
  brandTextProgress?: number;
  contentProgress?: number;
  searchValue?: string;
  searchCaret?: boolean;
  addTileProgress?: number;
  pageChromeOpacity?: number;
  pageBackground?: number;
}> = ({
  t,
  bookmarks,
  brandTextProgress = 1,
  contentProgress = 1,
  searchValue = '',
  searchCaret = false,
  addTileProgress = 1,
  pageChromeOpacity = 1,
  pageBackground = 1,
}) => {
  const textX = BRAND.rowX + BRAND.iconSize + 20;

  return (
    <div
      style={{
        position: 'absolute',
        left: 0,
        top: 0,
        width: FRAME.width,
        height: FRAME.height,
        fontFamily: BROWSER_FONT,
      }}
    >
      <div
        style={{
          position: 'absolute',
          left: 0,
          top: 0,
          width: FRAME.width,
          height: FRAME.height,
          background: t.bg,
          opacity: contentProgress * pageBackground,
        }}
      />

      <img
        src={staticFile('app-icon.png')}
        alt=""
        style={{
          position: 'absolute',
          left: BRAND_ICON_CENTER.x - BRAND.iconSize / 2,
          top: BRAND_ICON_CENTER.y - BRAND.iconSize / 2,
          width: BRAND.iconSize,
          height: BRAND.iconSize,
          objectFit: 'contain',
          opacity: pageChromeOpacity,
        }}
      />
      <div
        style={{
          position: 'absolute',
          left: textX,
          top: BRAND.rowY + 6,
          color: t.text,
          fontSize: BRAND.textFontSize,
          fontWeight: 600,
          letterSpacing: `${BRAND.letterSpacing}em`,
          opacity: brandTextProgress * pageChromeOpacity,
          transform: `translateY(${(1 - brandTextProgress) * 8}px)`,
        }}
      >
        LUPIN
      </div>

      <div
        style={{
          position: 'absolute',
          inset: 0,
          opacity: contentProgress,
          transform: `translateY(${(1 - contentProgress) * 28}px)`,
        }}
      >
        <div
          style={{
            position: 'absolute',
            left: SEARCH.x,
            top: SEARCH.y,
            width: SEARCH.width,
            height: SEARCH.height,
            display: 'flex',
            alignItems: 'center',
            gap: 24,
            padding: '0 32px',
            border: `2px solid ${t.border}`,
            borderRadius: SEARCH.radius,
            background: t.surface,
            boxShadow: '0 2px 8px rgba(0, 0, 0, 0.35)',
            opacity: pageChromeOpacity,
          }}
        >
          <Icon name="search" size={36} color={t.muted} />
          <span
            style={{
              flex: 1,
              color: searchValue ? t.text : t.faint,
              fontSize: SEARCH.fontSize,
            }}
          >
            {searchValue || 'Введите адрес или запрос'}
            {searchCaret && <Caret color={t.text} />}
          </span>
          <span
            style={{
              fontSize: 20,
              lineHeight: 1.4,
              color: t.muted,
              background: t.elevated,
              border: `1px solid ${t.border}`,
              borderRadius: 10,
              padding: '2px 10px',
            }}
          >
            /
          </span>
        </div>

        <div
          style={{
            position: 'absolute',
            left: BOOKMARKS_TITLE.x,
            top: BOOKMARKS_TITLE.y,
            width: BOOKMARKS_TITLE.width,
            height: BOOKMARKS_TITLE.height,
            color: t.faint,
            fontSize: BOOKMARKS_TITLE.fontSize,
            fontWeight: 500,
            letterSpacing: '0.08em',
            textTransform: 'uppercase',
            opacity: pageChromeOpacity,
          }}
        >
          Закладки
        </div>

        <div
          style={{
            position: 'absolute',
            left: GRID.x,
            top: GRID.y,
            width: GRID.width,
            height: GRID.tileHeight,
            display: 'flex',
            justifyContent: 'center',
            gap: GRID.gap,
          }}
        >
          {bookmarks.map((item, i) => (
            <div
              key={`${item.url}-${i}`}
              style={{
                width: GRID.tileWidth,
                height: GRID.tileHeight,
                border: `1px solid ${t.border}`,
                borderRadius: 24,
                background: t.surface,
                transform: `scale(${0.72 + 0.28 * (item.progress ?? 1)})`,
                opacity: item.progress ?? 1,
                display: 'flex',
                flexDirection: 'column',
                alignItems: 'center',
                justifyContent: 'center',
                gap: 16,
              }}
            >
              {item.icon ? (
                <img
                  src={item.icon}
                  alt=""
                  style={{
                    width: 144,
                    height: 144,
                    objectFit: 'contain',
                    imageRendering: 'auto',
                  }}
                />
              ) : (
                <span
                  style={{
                    width: 64,
                    height: 64,
                    display: 'grid',
                    placeItems: 'center',
                    borderRadius: 18,
                    background: t.accentSoft,
                    color: t.muted,
                    fontSize: 28,
                    fontWeight: 600,
                  }}
                >
                  {item.initial}
                </span>
              )}
              <span
                style={{
                  width: '90%',
                  overflow: 'hidden',
                  textOverflow: 'ellipsis',
                  whiteSpace: 'nowrap',
                  color: t.text,
                  fontSize: 22,
                  textAlign: 'center',
                }}
              >
                {item.title}
              </span>
            </div>
          ))}
          <div
            style={{
              width: GRID.tileWidth,
              height: GRID.tileHeight,
              display: 'flex',
              alignItems: 'center',
              justifyContent: 'center',
              border: `1px solid ${t.border}`,
              borderRadius: 24,
              background: t.surface,
              color: t.muted,
              fontSize: 22,
              whiteSpace: 'nowrap',
              transform: `scale(${0.9 + 0.1 * addTileProgress})`,
            }}
          >
            + Добавить
          </div>
        </div>
      </div>
    </div>
  );
};

export const BookmarkDialog: React.FC<{
  t: Tokens;
  progress: number;
  title: string;
  url: string;
  caret: 'title' | 'url' | null;
  savePressed?: boolean;
  from: {x: number; y: number};
}> = ({t, progress, title, url, caret, savePressed = false, from}) => {
  const dx = (from.x - DIALOG_CENTER.x) * (1 - progress);
  const dy = (from.y - DIALOG_CENTER.y) * (1 - progress);
  const scale = 0.22 + 0.78 * progress;

  const field = (
    rect: {
      x: number;
      y: number;
      width: number;
      height: number;
      fontSize?: number;
    },
    value: string,
    isCaret: boolean,
    placeholder: string,
  ) => (
    <div
      style={{
        position: 'absolute',
        left: rect.x - DIALOG.x,
        top: rect.y - DIALOG.y,
        width: rect.width,
        height: rect.height,
        display: 'flex',
        alignItems: 'center',
        padding: '0 20px',
        border: `2px solid ${isCaret ? t.borderStrong : t.border}`,
        borderRadius: 16,
        background: t.elevated,
        color: t.text,
        fontSize: rect.fontSize ?? URL_FIELD.fontSize,
        boxSizing: 'border-box',
      }}
    >
      {value || <span style={{color: t.faint}}>{placeholder}</span>}
      {isCaret && <Caret color={t.text} />}
    </div>
  );

  const label = (
    rect: {x: number; y: number},
    text: string,
  ) => (
    <div
      style={{
        position: 'absolute',
        left: rect.x - DIALOG.x,
        top: rect.y - DIALOG.y - 36,
        color: t.muted,
        fontSize: 22,
        lineHeight: '26px',
      }}
    >
      {text}
    </div>
  );

  return (
    <div
      style={{
        position: 'absolute',
        inset: 0,
        zIndex: 60,
        background: t.backdrop,
        opacity: progress,
      }}
    >
      <div
        style={{
          position: 'absolute',
          left: DIALOG.x,
          top: DIALOG.y,
          width: DIALOG.width,
          height: DIALOG.height,
          padding: DIALOG.padding,
          border: `2px solid ${t.borderStrong}`,
          borderRadius: DIALOG.radius,
          background: t.surface,
          boxShadow: t.shadowLg,
          fontFamily: BROWSER_FONT,
          boxSizing: 'border-box',
          transform: `translate(${dx}px, ${dy}px) scale(${scale})`,
          transformOrigin: 'center center',
        }}
      >
        <div
          style={{
            color: t.text,
            fontSize: 30,
            fontWeight: 600,
            marginBottom: 28,
          }}
        >
          Новая закладка
        </div>
        {label(TITLE_FIELD, 'Название')}
        {field(TITLE_FIELD, title, caret === 'title', 'Необязательно')}
        {label(URL_FIELD, 'Адрес (URL)')}
        {field(URL_FIELD, url, caret === 'url', 'https://example.com')}

        <div
          style={{
            position: 'absolute',
            left: SAVE_BUTTON.x - DIALOG.x,
            top: SAVE_BUTTON.y - DIALOG.y,
            width: SAVE_BUTTON.width,
            height: BUTTON_HEIGHT,
            display: 'grid',
            placeItems: 'center',
            border: `2px solid ${t.borderStrong}`,
            borderRadius: 16,
            background: t.accentSoft,
            color: t.text,
            fontSize: SAVE_BUTTON.fontSize,
            transform: savePressed ? 'scale(0.94)' : 'scale(1)',
          }}
        >
          Сохранить
        </div>
        <div
          style={{
            position: 'absolute',
            left: CANCEL_BUTTON.x - DIALOG.x,
            top: CANCEL_BUTTON.y - DIALOG.y,
            width: CANCEL_BUTTON.width,
            height: BUTTON_HEIGHT,
            display: 'grid',
            placeItems: 'center',
            border: `2px solid ${t.border}`,
            borderRadius: 16,
            background: t.surface2,
            color: t.text,
            fontSize: CANCEL_BUTTON.fontSize,
          }}
        >
          Отмена
        </div>
      </div>
    </div>
  );
};

export const BrowserWindow: React.FC<{
  t: Tokens;
  bookmarks: BookmarkData[];
  showChrome?: boolean;
  brandTextProgress?: number;
  chromeOpacity?: number;
  contentProgress?: number;
  searchValue?: string;
  searchCaret?: boolean;
  addTileProgress?: number;
  pageChromeOpacity?: number;
  pageBackground?: number;
  dialog?: {
    progress: number;
    title: string;
    url: string;
    caret: 'title' | 'url' | null;
    savePressed?: boolean;
    from: {x: number; y: number};
  };
}> = ({
  t,
  bookmarks,
  showChrome = true,
  brandTextProgress,
  chromeOpacity,
  contentProgress,
  searchValue,
  searchCaret,
  addTileProgress,
  pageChromeOpacity,
  pageBackground,
  dialog,
}) => {
  return (
    <div style={{position: 'absolute', inset: 0}}>
      <NewTabPage
        t={t}
        bookmarks={bookmarks}
        brandTextProgress={brandTextProgress}
        contentProgress={contentProgress}
        searchValue={searchValue}
        searchCaret={searchCaret}
        addTileProgress={addTileProgress}
        pageChromeOpacity={pageChromeOpacity}
        pageBackground={pageBackground}
      />
      {showChrome && <Chrome t={t} opacity={chromeOpacity} />}
      {dialog && dialog.progress > 0 && (
        <BookmarkDialog
          t={t}
          progress={dialog.progress}
          title={dialog.title}
          url={dialog.url}
          caret={dialog.caret}
          savePressed={dialog.savePressed}
          from={dialog.from}
        />
      )}
    </div>
  );
};
