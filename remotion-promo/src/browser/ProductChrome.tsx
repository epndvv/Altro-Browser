import React from 'react';
import {useCurrentFrame} from 'remotion';
import {Icon, type IconName} from './icons';
import {BROWSER_FONT, type Tokens} from './tokens';
import {CHROME, FRAME, TAB_STRIP} from '../layout';

export interface ProductTab {
  title: string;
  mark: string;
  icon?: string;
  pinned?: boolean;
  active?: boolean;
  loading?: boolean;
  opacity?: number;
  scale?: number;
}

export interface TabMenuState {
  x: number;
  y: number;
  progress: number;
  highlight: string | null;
}

const MENU_ITEMS: {
  id: string;
  label: string;
  hint?: string;
  icon: IconName;
  disabled?: boolean;
  separatorBefore?: boolean;
}[] = [
  {id: 'new', label: 'Новая вкладка', hint: 'Ctrl+T', icon: 'plus'},
  {id: 'reload', label: 'Обновить', hint: 'Ctrl+R', icon: 'reload', disabled: true},
  {id: 'duplicate', label: 'Дублировать', icon: 'copy'},
  {id: 'pin', label: 'Закрепить вкладку', icon: 'pin'},
  {id: 'copy', label: 'Копировать адрес', icon: 'link', disabled: true},
  {id: 'bookmark', label: 'Добавить закладку', icon: 'star'},
  {id: 'close', label: 'Закрыть', hint: 'Ctrl+W', icon: 'close', separatorBefore: true},
  {id: 'close-others', label: 'Закрыть другие', icon: 'close'},
  {id: 'close-right', label: 'Закрыть вкладки справа', icon: 'close'},
  {
    id: 'reopen',
    label: 'Открыть закрытую вкладку',
    hint: 'Ctrl+Shift+T',
    icon: 'restore',
    separatorBefore: true,
  },
];

const iconBtn: React.CSSProperties = {
  width: 32,
  height: 32,
  display: 'flex',
  alignItems: 'center',
  justifyContent: 'center',
  padding: 0,
  border: 0,
  borderRadius: '50%',
  background: 'transparent',
};

const TabMenu: React.FC<{
  t: Tokens;
  state: TabMenuState;
}> = ({t, state}) => {
  const x = Math.max(8, Math.min(state.x, FRAME.width - 228));
  const y = Math.max(8, Math.min(state.y, FRAME.height - 400));
  return (
    <div
      style={{
        position: 'absolute',
        left: x,
        top: y,
        width: 220,
        padding: 6,
        border: `1px solid ${t.borderStrong}`,
        borderRadius: 10,
        background: t.surface,
        boxShadow: t.shadowLg,
        fontFamily: BROWSER_FONT,
        zIndex: 45,
        opacity: state.progress,
        transform: `translateY(${(1 - state.progress) * -8}px) scale(${0.97 + 0.03 * state.progress})`,
        transformOrigin: 'top left',
      }}
    >
      {MENU_ITEMS.map((item) => (
        <React.Fragment key={item.id}>
          {item.separatorBefore && (
            <div style={{height: 1, margin: '5px 4px', background: t.border}} />
          )}
          <div
            style={{
              height: 32,
              display: 'flex',
              alignItems: 'center',
              gap: 9,
              padding: '0 9px',
              borderRadius: 6,
              background: state.highlight === item.id ? t.hover : 'transparent',
              color:
                state.highlight === item.id
                  ? t.text
                  : item.disabled
                    ? t.faint
                    : t.muted,
              opacity: item.disabled ? 0.45 : 1,
              fontSize: 12,
            }}
          >
            <Icon name={item.icon} size={14} color="currentColor" />
            <span style={{flex: 1}}>{item.label}</span>
            {item.hint && <small style={{color: t.faint, fontSize: 10}}>{item.hint}</small>}
          </div>
        </React.Fragment>
      ))}
    </div>
  );
};

export const ProductChrome: React.FC<{
  t: Tokens;
  tabs: ProductTab[];
  layout: {x: number; width: number}[];
  addX: number;
  addPulse?: number;
  opacity?: number;
  url?: string;
  omniboxFocused?: boolean;
  starFilled?: boolean;
  menu?: TabMenuState;
}> = ({
  t,
  tabs,
  layout,
  addX,
  addPulse = 0,
  opacity = 1,
  url = '',
  omniboxFocused = false,
  starFilled = false,
  menu,
}) => {
  const frame = useCurrentFrame();

  return (
    <div
      style={{
        position: 'absolute',
        left: CHROME.x,
        top: CHROME.y,
        width: CHROME.width,
        height: CHROME.height,
        fontFamily: BROWSER_FONT,
        opacity,
        zIndex: 30,
      }}
    >
      <div
        style={{
          position: 'absolute',
          left: 0,
          top: 0,
          width: FRAME.width,
          height: TAB_STRIP.height,
          background: t.surface2,
          display: 'flex',
          alignItems: 'flex-end',
        }}
      >
        <div
          style={{
            position: 'absolute',
            left: addX,
            top: 8,
            width: 28,
            height: 32,
            display: 'flex',
            alignItems: 'center',
            justifyContent: 'center',
            borderRadius: '50%',
            background: addPulse > 0 ? t.hover : 'transparent',
            color: addPulse > 0 ? t.text : t.muted,
            transform: `scale(${1 + addPulse * 0.12})`,
            zIndex: 2,
          }}
        >
          <Icon name="plus" size={15} color="currentColor" />
        </div>

        {tabs.map((tab, i) => {
          const box = layout[i] ?? {x: TAB_STRIP.startX, width: 0};
          if (box.width <= 0.02) return null;
          const pinned = tab.pinned;
          return (
            <div
              key={`${tab.title}-${i}`}
              style={{
                position: 'absolute',
                left: box.x,
                top: 8,
                width: box.width,
                height: 32,
                display: 'flex',
                alignItems: 'center',
                justifyContent: pinned ? 'center' : 'flex-start',
                gap: 8,
                padding: pinned ? 0 : '0 7px 0 10px',
                borderRadius: '8px 8px 0 0',
                background: tab.active ? t.surface : 'transparent',
                boxShadow: tab.active ? `inset 0 1px ${t.borderStrong}` : undefined,
                color: tab.active ? t.text : t.muted,
                opacity: tab.opacity ?? 1,
                transform: `scale(${tab.scale ?? 1})`,
                transformOrigin: 'bottom center',
                overflow: 'hidden',
                whiteSpace: 'nowrap',
              }}
            >
              <span
                style={{
                  position: 'relative',
                  flex: '0 0 auto',
                  width: 14,
                  height: 14,
                  display: 'grid',
                  placeItems: 'center',
                  borderRadius: 4,
                  background: t.accentSoft,
                  color: t.muted,
                  fontSize: 9,
                  lineHeight: 1,
                }}
              >
                {tab.icon ? (
                  <img
                    src={tab.icon}
                    alt=""
                    style={{width: 14, height: 14, objectFit: 'contain'}}
                  />
                ) : tab.pinned ? (
                  <Icon name="lupin" size={12} color="currentColor" />
                ) : (
                  tab.mark
                )}
                {tab.loading && (
                  <span
                    style={{
                      position: 'absolute',
                      inset: -3,
                      border: '1.5px solid transparent',
                      borderTopColor: t.text,
                      borderRightColor: t.muted,
                      borderRadius: '50%',
                      transform: `rotate(${(frame * 9) % 360}deg)`,
                    }}
                  />
                )}
              </span>
              {!pinned && (
                <span
                  style={{
                    flex: '1 1 auto',
                    minWidth: 0,
                    overflow: 'hidden',
                    textOverflow: 'ellipsis',
                    fontSize: 12.5,
                  }}
                >
                  {tab.title}
                </span>
              )}
              {!pinned && box.width > 84 && (
                <span
                  style={{
                    flex: '0 0 auto',
                    width: 18,
                    height: 18,
                    display: 'flex',
                    alignItems: 'center',
                    justifyContent: 'center',
                    color: t.faint,
                    opacity: tab.active ? 1 : 0,
                  }}
                >
                  <Icon name="close" size={12} color="currentColor" />
                </span>
              )}
            </div>
          );
        })}

        <div
          style={{
            position: 'absolute',
            right: TAB_STRIP.windowControlsWidth + TAB_STRIP.dragMin,
            bottom: 0,
            width: TAB_STRIP.dragMin,
            height: 32,
          }}
        />
        <div
          style={{
            position: 'absolute',
            right: 0,
            top: 0,
            height: TAB_STRIP.height,
            display: 'flex',
          }}
        >
          {(['minimize', 'maximize', 'close'] as const).map((name) => (
            <span
              key={name}
              style={{
                width: 42,
                height: TAB_STRIP.height,
                display: 'grid',
                placeItems: 'center',
                color: t.muted,
              }}
            >
              <Icon name={name} size={name === 'close' ? 13 : 12} color={t.muted} />
            </span>
          ))}
        </div>
      </div>

      <div
        style={{
          position: 'absolute',
          left: 0,
          top: TAB_STRIP.height,
          width: FRAME.width,
          height: TAB_STRIP.toolbarHeight,
          display: 'flex',
          alignItems: 'center',
          gap: 10,
          padding: '0 10px',
          background: t.surface,
          borderBottom: `1px solid ${t.border}`,
        }}
      >
        <div style={{display: 'flex', alignItems: 'center', gap: 2, flex: '0 0 auto'}}>
          {(['arrowLeft', 'arrowRight', 'reload'] as const).map((name) => (
            <span key={name} style={iconBtn}>
              <Icon name={name} size={name === 'reload' ? 15 : 16} color={name === 'arrowLeft' ? t.faint : t.muted} />
            </span>
          ))}
        </div>

        <div
          style={{
            flex: '1 1 auto',
            minWidth: 0,
            display: 'flex',
            justifyContent: 'center',
          }}
        >
          <div
            style={{
              width: '100%',
              maxWidth: 760,
              height: 32,
              display: 'flex',
              alignItems: 'center',
              gap: 8,
              padding: '0 14px',
              border: `1px solid ${omniboxFocused ? t.borderStrong : t.border}`,
              borderRadius: 16,
              background: t.elevated,
              boxShadow: omniboxFocused ? `0 0 0 3px ${t.accentSoft}` : undefined,
            }}
          >
            <Icon name="search" size={15} color={t.faint} />
            <span
              style={{
                flex: 1,
                minWidth: 0,
                overflow: 'hidden',
                textOverflow: 'ellipsis',
                whiteSpace: 'nowrap',
                fontSize: 12.5,
                color: url ? t.text : t.faint,
              }}
            >
              {url || 'Поиск или адрес сайта'}
            </span>
          </div>
        </div>

        <div style={{display: 'flex', alignItems: 'center', gap: 2, flex: '0 0 auto'}}>
          <span style={iconBtn}>
            <Icon
              name="star"
              size={15}
              color={starFilled ? t.text : t.muted}
              filled={starFilled}
            />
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

      {menu && menu.progress > 0.001 && <TabMenu t={t} state={menu} />}
    </div>
  );
};
