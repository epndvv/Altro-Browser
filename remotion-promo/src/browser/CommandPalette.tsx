import React from 'react';
import {Icon, type IconName} from './icons';
import {BROWSER_FONT, type Tokens} from './tokens';
import {FRAME} from '../layout';

export interface PaletteResult {
  id: string;
  label: string;
  hint: string;
  icon: IconName;
}

export const CommandPalette: React.FC<{
  t: Tokens;
  progress: number;
  query: string;
  selected: number;
  results: PaletteResult[];
  enterPulse?: number;
  listHeight?: number;
}> = ({t, progress, query, selected, results, enterPulse = 0, listHeight}) => {
  return (
    <div
      style={{
        position: 'absolute',
        left: 0,
        top: 0,
        width: FRAME.width,
        height: FRAME.height,
        zIndex: 50,
        display: 'flex',
        alignItems: 'flex-start',
        justifyContent: 'center',
        paddingTop: 269,
        background: `rgba(0,0,0,${0.42 * progress})`,
        fontFamily: BROWSER_FONT,
        opacity: progress,
        pointerEvents: 'none',
      }}
    >
      <div
        style={{
          width: 560,
          overflow: 'hidden',
          border: `1px solid ${t.borderStrong}`,
          borderRadius: 14,
          background: t.surface,
          boxShadow: t.shadowLg,
          transform: `translateY(${(1 - progress) * -14}px) scale(${0.975 + 0.025 * progress})`,
          transformOrigin: 'top center',
        }}
      >
        <div
          style={{
            display: 'flex',
            alignItems: 'center',
            gap: 10,
            padding: '14px 16px',
            borderBottom: `1px solid ${t.border}`,
            color: t.muted,
          }}
        >
          <Icon name="command" size={17} color="currentColor" />
          <span
            style={{
              flex: 1,
              minWidth: 0,
              fontSize: 14,
              color: query ? t.text : t.faint,
              whiteSpace: 'nowrap',
              overflow: 'hidden',
              textOverflow: 'ellipsis',
            }}
          >
            {query || 'Введите команду…'}
          </span>
          <span
            style={{
              padding: '2px 6px',
              border: `1px solid ${t.border}`,
              borderRadius: 5,
              background: t.elevated,
              color: t.faint,
              fontSize: 10,
              lineHeight: 1.5,
            }}
          >
            esc
          </span>
        </div>

        <div
          style={{
            height: listHeight,
            maxHeight: 320,
            overflow: 'hidden',
            padding: 8,
            boxSizing: 'border-box',
          }}
        >
          {results.length === 0 ? (
            <div style={{padding: 24, textAlign: 'center', color: t.faint, fontSize: 13}}>
              Ничего не найдено
            </div>
          ) : (
            results.slice(0, 8).map((item, index) => {
              const active = index === selected;
              return (
                <div
                  key={item.id}
                  style={{
                    width: '100%',
                    display: 'flex',
                    alignItems: 'center',
                    gap: 10,
                    padding: '9px 10px',
                    borderRadius: 8,
                    background: active ? t.accentSoft : 'transparent',
                    color: active ? t.text : t.muted,
                    transform:
                      active && enterPulse > 0
                        ? `translateX(${enterPulse * 3}px)`
                        : undefined,
                    fontSize: 13,
                  }}
                >
                  <Icon name={item.icon} size={15} color="currentColor" />
                  <span
                    style={{
                      flex: 1,
                      minWidth: 0,
                      overflow: 'hidden',
                      textOverflow: 'ellipsis',
                      whiteSpace: 'nowrap',
                    }}
                  >
                    {item.label}
                  </span>
                  <small style={{color: t.faint, fontSize: 10}}>{item.hint}</small>
                </div>
              );
            })
          )}
        </div>

        <div
          style={{
            display: 'flex',
            gap: 16,
            padding: '10px 16px',
            borderTop: `1px solid ${t.border}`,
            color: t.faint,
            fontSize: 10,
          }}
        >
          <span>
            <Key>↑</Key>
            <Key>↓</Key> выбрать
          </span>
          <span>
            <Key>↵</Key> выполнить
          </span>
        </div>
      </div>
    </div>
  );
};

const Key: React.FC<{children: React.ReactNode}> = ({children}) => (
  <span
    style={{
      display: 'inline-block',
      marginRight: 3,
      padding: '0 4px',
      border: '1px solid rgba(255,255,255,0.14)',
      borderRadius: 4,
      background: 'rgba(255,255,255,0.05)',
      lineHeight: 1.5,
    }}
  >
    {children}
  </span>
);
