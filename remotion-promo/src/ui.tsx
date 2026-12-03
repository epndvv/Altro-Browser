import React from 'react';
import {interpolate, useCurrentFrame} from 'remotion';

export const palette = {
  bg: '#0d0f14',
  panel: '#181c24',
  panelDark: '#10131a',
  line: '#2b3240',
  text: '#f5f7fa',
  muted: '#9aa5b5',
  accent: '#d8b25b',
};

export const reveal = (
  frame: number,
  delay: number,
  duration = 22,
): number =>
  interpolate(frame, [delay, delay + duration], [0, 1], {
    extrapolateLeft: 'clamp',
    extrapolateRight: 'clamp',
  });

export const Fade: React.FC<{
  delay?: number;
  y?: number;
  children: React.ReactNode;
}> = ({delay = 0, y = 26, children}) => {
  const frame = useCurrentFrame();
  const opacity = reveal(frame, delay);
  const shift = interpolate(frame, [delay, delay + 26], [y, 0], {
    extrapolateLeft: 'clamp',
    extrapolateRight: 'clamp',
  });

  return (
    <div style={{opacity, transform: `translateY(${shift}px)`}}>{children}</div>
  );
};

export const Chip: React.FC<{children: React.ReactNode}> = ({children}) => (
  <span
    style={{
      display: 'inline-flex',
      alignItems: 'center',
      padding: '10px 20px',
      borderRadius: 999,
      border: `1px solid ${palette.line}`,
      background: 'rgba(255,255,255,0.03)',
      color: palette.text,
      fontSize: 24,
      whiteSpace: 'nowrap',
    }}
  >
    {children}
  </span>
);

export const SceneShell: React.FC<{
  index: string;
  title: string;
  description: string;
  children: React.ReactNode;
}> = ({index, title, description, children}) => {
  return (
    <div
      style={{
        display: 'flex',
        alignItems: 'center',
        gap: 76,
        width: '100%',
        height: '100%',
        padding: '80px 110px',
      }}
    >
      <div style={{width: 520, flexShrink: 0}}>
        <Fade>
          <div
            style={{
              color: palette.accent,
              fontSize: 20,
              fontWeight: 700,
              letterSpacing: 4,
              textTransform: 'uppercase',
            }}
          >
            {index}
          </div>
        </Fade>
        <Fade delay={6}>
          <div
            style={{
              marginTop: 18,
              fontSize: 70,
              fontWeight: 800,
              letterSpacing: -2,
              color: palette.text,
            }}
          >
            {title}
          </div>
        </Fade>
        <Fade delay={13}>
          <div
            style={{
              marginTop: 24,
              fontSize: 27,
              lineHeight: 1.5,
              color: palette.muted,
            }}
          >
            {description}
          </div>
        </Fade>
      </div>
      <div style={{flex: 1, display: 'flex', justifyContent: 'flex-end'}}>
        <Fade delay={10}>{children}</Fade>
      </div>
    </div>
  );
};

export const BrowserMock: React.FC<{
  tabs: string[];
  active?: number;
  loadingTab?: number;
  url: string;
  children: React.ReactNode;
}> = ({tabs, active = 0, loadingTab, url, children}) => {
  const frame = useCurrentFrame();
  const typed = url.slice(0, Math.min(url.length, Math.floor(frame / 1.6)));

  return (
    <div
      style={{
        width: 830,
        height: 510,
        borderRadius: 14,
        overflow: 'hidden',
        display: 'flex',
        flexDirection: 'column',
        background: palette.panelDark,
        border: `1px solid ${palette.line}`,
        boxShadow: '0 36px 90px rgba(0,0,0,0.5)',
      }}
    >
      <div
        style={{
          height: 48,
          flexShrink: 0,
          display: 'flex',
          alignItems: 'flex-end',
          gap: 8,
          padding: '0 14px',
          background: palette.panel,
        }}
      >
        {tabs.map((tab, i) => (
          <div
            key={`${tab}-${i}`}
            style={{
              height: 36,
              minWidth: 150,
              maxWidth: 200,
              padding: '0 14px',
              display: 'flex',
              alignItems: 'center',
              gap: 10,
              borderRadius: '8px 8px 0 0',
              background: i === active ? palette.panelDark : '#141820',
              color: i === active ? palette.text : palette.muted,
              fontSize: 18,
              whiteSpace: 'nowrap',
              overflow: 'hidden',
            }}
          >
            {loadingTab === i ? (
              <span
                style={{
                  width: 14,
                  height: 14,
                  flexShrink: 0,
                  borderRadius: '50%',
                  border: '2px solid rgba(216,178,91,0.25)',
                  borderTopColor: palette.accent,
                  transform: `rotate(${frame * 14}deg)`,
                }}
              />
            ) : (
              <span
                style={{
                  width: 12,
                  height: 12,
                  flexShrink: 0,
                  borderRadius: 3,
                  background: i === active ? palette.accent : palette.line,
                }}
              />
            )}
            <span style={{overflow: 'hidden', textOverflow: 'ellipsis'}}>
              {tab}
            </span>
          </div>
        ))}
        <div
          style={{
            marginLeft: 'auto',
            display: 'flex',
            gap: 8,
            paddingBottom: 12,
          }}
        >
          {['−', '□', '×'].map((symbol) => (
            <span
              key={symbol}
              style={{color: palette.muted, fontSize: 20, lineHeight: 1}}
            >
              {symbol}
            </span>
          ))}
        </div>
      </div>

      <div
        style={{
          height: 58,
          flexShrink: 0,
          display: 'flex',
          alignItems: 'center',
          gap: 18,
          padding: '0 20px',
          borderBottom: `1px solid ${palette.line}`,
          background: palette.panelDark,
        }}
      >
        {['‹', '›', '↻'].map((symbol) => (
          <span key={symbol} style={{color: palette.muted, fontSize: 28}}>
            {symbol}
          </span>
        ))}
        <div
          style={{
            flex: 1,
            height: 38,
            display: 'flex',
            alignItems: 'center',
            paddingLeft: 16,
            borderRadius: 19,
            background: '#202633',
            color: palette.text,
            fontSize: 19,
          }}
        >
          {typed}
          <span
            style={{
              width: 2,
              height: 20,
              marginLeft: 2,
              background: palette.accent,
              opacity: frame % 30 < 15 ? 1 : 0,
            }}
          />
        </div>
      </div>

      <div style={{flex: 1, padding: 28}}>{children}</div>
    </div>
  );
};

export const ProgressBar: React.FC<{progress: number}> = ({progress}) => (
  <div
    style={{
      height: 12,
      borderRadius: 6,
      background: '#202633',
      overflow: 'hidden',
    }}
  >
    <div
      style={{
        height: '100%',
        width: `${progress * 100}%`,
        borderRadius: 6,
        background: palette.accent,
      }}
    />
  </div>
);
