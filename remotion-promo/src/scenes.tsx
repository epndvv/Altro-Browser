import React from 'react';
import {
  AbsoluteFill,
  Img,
  interpolate,
  spring,
  staticFile,
  useCurrentFrame,
  useVideoConfig,
} from 'remotion';
import {
  BrowserMock,
  Chip,
  Fade,
  palette,
  ProgressBar,
  reveal,
  SceneShell,
} from './ui';

export const Intro: React.FC = () => {
  const frame = useCurrentFrame();
  const {fps} = useVideoConfig();
  const entrance = spring({
    frame,
    fps,
    config: {damping: 200, mass: 0.8},
  });
  const scale = interpolate(entrance, [0, 1], [0.65, 1]);
  const shift = interpolate(entrance, [0, 1], [90, 0]);

  return (
    <AbsoluteFill
      style={{
        alignItems: 'center',
        justifyContent: 'center',
        flexDirection: 'column',
      }}
    >
      <div
        style={{
          transform: `translateY(${shift}px) scale(${scale})`,
        }}
      >
        <Img
          src={staticFile('app-icon.png')}
          style={{width: 250, height: 250, display: 'block'}}
        />
      </div>
      <Fade delay={12}>
        <div
          style={{
            marginTop: 34,
            fontSize: 132,
            fontWeight: 800,
            letterSpacing: -5,
            color: palette.text,
          }}
        >
          Altro
        </div>
      </Fade>
      <Fade delay={20}>
        <div style={{fontSize: 38, color: palette.muted}}>
          минималистичный браузер
        </div>
      </Fade>
      <Fade delay={34}>
        <div style={{display: 'flex', gap: 16, marginTop: 44}}>
          <Chip>Tauri 2 + Rust</Chip>
          <Chip>маленькое потребление памяти</Chip>
        </div>
      </Fade>
    </AbsoluteFill>
  );
};

const Card: React.FC<{title: string; body: string; delay: number}> = ({
  title,
  body,
  delay,
}) => (
  <Fade delay={delay}>
    <div
      style={{
        width: 340,
        minHeight: 168,
        padding: 26,
        borderRadius: 14,
        border: `1px solid ${palette.line}`,
        background: 'rgba(255,255,255,0.025)',
      }}
    >
      <div style={{color: palette.accent, fontSize: 26, fontWeight: 700}}>
        {title}
      </div>
      <div
        style={{marginTop: 14, color: palette.muted, fontSize: 21, lineHeight: 1.45}}
      >
        {body}
      </div>
    </div>
  </Fade>
);

export const Lightweight: React.FC = () => {
  return (
    <AbsoluteFill
      style={{
        padding: '80px 110px',
        flexDirection: 'row',
        alignItems: 'center',
        gap: 70,
      }}
    >
      <div style={{width: 480, flexShrink: 0}}>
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
            ЛЁГКОСТЬ
          </div>
        </Fade>
        <Fade delay={6}>
          <div
            style={{
              marginTop: 20,
              fontSize: 68,
              fontWeight: 800,
              lineHeight: 1.08,
              letterSpacing: -2,
              color: palette.text,
            }}
          >
            Меньше памяти.
            <br />
            Больше работы.
          </div>
        </Fade>
        <Fade delay={16}>
          <div
            style={{
              marginTop: 26,
              fontSize: 25,
              lineHeight: 1.5,
              color: palette.muted,
            }}
          >
            Без собственного Chromium и тяжёлого рантайма — только системный
            WebView2 и компактный Rust-бэкенд.
          </div>
        </Fade>
      </div>

      <div style={{display: 'flex', flexWrap: 'wrap', gap: 20, width: 720}}>
        <Card
          delay={12}
          title="Системный WebView2"
          body="Движок уже есть в Windows — Altro не таскает его с собой."
        />
        <Card
          delay={20}
          title="Tauri + Rust"
          body="Компактный бэкенд вместо громоздкого Electron-рантайма."
        />
        <Card
          delay={28}
          title="Preact + signals"
          body="Минимум кода в интерфейсе и точечные обновления."
        />
        <Card
          delay={36}
          title="Только нужное"
          body="Неактивные вкладки скрываются, хром отделён от страниц."
        />
      </div>
    </AbsoluteFill>
  );
};

const MockLine: React.FC<{children: React.ReactNode}> = ({children}) => (
  <div
    style={{
      display: 'flex',
      alignItems: 'center',
      justifyContent: 'space-between',
      padding: '16px 20px',
      borderRadius: 10,
      background: '#181d27',
      color: palette.text,
      fontSize: 21,
    }}
  >
    {children}
  </div>
);

export const TabsScene: React.FC = () => (
  <SceneShell
    index="01 / Вкладки"
    title="Вкладки"
    description="Каждая вкладка — отдельный WebView. Во время загрузки дуга крутится прямо на метке, а не полосой над страницей."
  >
    <BrowserMock
      tabs={['Новая вкладка', 'example.com', 'Документы']}
      loadingTab={1}
      url="altro://newtab"
    >
      <div style={{display: 'flex', flexDirection: 'column', gap: 14}}>
        <MockLine>
          <span>Независимые WebView</span>
          <span style={{color: palette.accent}}>✓</span>
        </MockLine>
        <MockLine>
          <span>Дуга загрузки на вкладке</span>
          <span style={{color: palette.accent}}>✓</span>
        </MockLine>
        <MockLine>
          <span>Перетаскивание окна за полоску</span>
          <span style={{color: palette.accent}}>✓</span>
        </MockLine>
      </div>
    </BrowserMock>
  </SceneShell>
);

export const NavigationScene: React.FC = () => (
  <SceneShell
    index="02 / Навигация"
    title="Куда угодно"
    description="Адрес или поисковый запрос: example.com превратится в https://example.com, а текст уйдёт в Google. Назад, вперёд и журнал до 100 переходов."
  >
    <BrowserMock tabs={['example.com']} url="https://example.com/">
      <div style={{display: 'flex', flexDirection: 'column', gap: 14}}>
        <MockLine>
          <span style={{color: palette.muted}}>Ввод</span>
          <span>example.com</span>
        </MockLine>
        <MockLine>
          <span style={{color: palette.muted}}>Переход</span>
          <span style={{color: palette.accent}}>https://example.com/</span>
        </MockLine>
        <MockLine>
          <span style={{color: palette.muted}}>Поиск</span>
          <span>любой текст → Google</span>
        </MockLine>
        <MockLine>
          <span style={{color: palette.muted}}>Журнал</span>
          <span>до 100 шагов</span>
        </MockLine>
      </div>
    </BrowserMock>
  </SceneShell>
);

export const HistoryScene: React.FC = () => (
  <SceneShell
    index="03 / История и закладки"
    title="Всё под рукой"
    description="История с поиском и группировкой по датам, закладки в один клик по звёздочке. Всё сохраняется между запусками."
  >
    <BrowserMock tabs={['История']} active={0} url="altro://history">
      <div style={{display: 'flex', flexDirection: 'column', gap: 12}}>
        <div style={{color: palette.accent, fontSize: 20, letterSpacing: 2}}>
          СЕГОДНЯ
        </div>
        <MockLine>
          <span>Remotion — документация</span>
          <span style={{color: palette.muted}}>remotion.dev</span>
        </MockLine>
        <MockLine>
          <span>Главная</span>
          <span style={{color: palette.muted}}>example.com</span>
        </MockLine>
        <div style={{color: palette.accent, fontSize: 20, letterSpacing: 2}}>
          ЗАКЛАДКИ
        </div>
        <MockLine>
          <span>Статья по Tauri</span>
          <span style={{color: palette.accent}}>★</span>
        </MockLine>
      </div>
    </BrowserMock>
  </SceneShell>
);

export const DownloadsScene: React.FC = () => {
  const frame = useCurrentFrame();
  const progress = interpolate(frame, [18, 62], [0.08, 0.86], {
    extrapolateLeft: 'clamp',
    extrapolateRight: 'clamp',
  });
  const percent = Math.round(progress * 100);

  return (
    <SceneShell
      index="04 / Загрузки"
      title="Загрузки"
      description="Точный процент и объём из WebView2, активные задачи в тулбаре и кнопки «Открыть» / «Показать в папке»."
    >
      <BrowserMock tabs={['Загрузки']} url="altro://downloads">
        <div style={{display: 'flex', flexDirection: 'column', gap: 22}}>
          <MockLine>
            <span>документ.pdf</span>
            <span style={{color: palette.accent}}>{percent}%</span>
          </MockLine>
          <ProgressBar progress={progress} />
          <div style={{display: 'flex', gap: 14}}>
            <Chip>Открыть</Chip>
            <Chip>Показать в папке</Chip>
          </div>
          <div style={{color: palette.muted, fontSize: 20}}>
            Ctrl+J — страница загрузок
          </div>
        </div>
      </BrowserMock>
    </SceneShell>
  );
};

export const ControlsScene: React.FC = () => (
  <SceneShell
    index="05 / Управление"
    title="Под контролем"
    description="Тёмная и светлая тема, командная палитра Ctrl+K и горячие клавиши для всего важного."
  >
    <BrowserMock tabs={['Настройки']} url="altro://settings">
      <div style={{display: 'flex', flexDirection: 'column', gap: 12}}>
        <MockLine>
          <span>Тема</span>
          <span style={{color: palette.accent}}>тёмная / светлая</span>
        </MockLine>
        <div style={{color: palette.accent, fontSize: 20, letterSpacing: 2}}>
          Ctrl+K
        </div>
        <MockLine>
          <span>Новая вкладка</span>
          <span style={{color: palette.muted}}>Ctrl+T</span>
        </MockLine>
        <MockLine>
          <span>История</span>
          <span style={{color: palette.muted}}>Ctrl+H</span>
        </MockLine>
        <MockLine>
          <span>Закладка</span>
          <span style={{color: palette.muted}}>Ctrl+D</span>
        </MockLine>
      </div>
    </BrowserMock>
  </SceneShell>
);

export const PagesScene: React.FC = () => (
  <SceneShell
    index="06 / Свои страницы"
    title="Без лишнего"
    description="Новая вкладка, история, загрузки и настройки рисуются хромом без отдельного WebView — поиск сразу с подсказками."
  >
    <BrowserMock tabs={['Новая вкладка']} url="altro://newtab">
      <div style={{display: 'flex', flexDirection: 'column', gap: 20}}>
        <div
          style={{
            height: 54,
            borderRadius: 10,
            background: '#202633',
            display: 'flex',
            alignItems: 'center',
            paddingLeft: 20,
            color: palette.muted,
            fontSize: 21,
          }}
        >
          Поиск или адрес…
        </div>
        <div style={{display: 'flex', flexWrap: 'wrap', gap: 12}}>
          <Chip>altro://newtab</Chip>
          <Chip>altro://history</Chip>
          <Chip>altro://downloads</Chip>
          <Chip>altro://settings</Chip>
        </div>
        <div style={{color: palette.muted, fontSize: 20}}>
          Подсказки по истории и закладкам
        </div>
      </div>
    </BrowserMock>
  </SceneShell>
);

export const Outro: React.FC = () => {
  const frame = useCurrentFrame();
  const opacity = reveal(frame, 8);

  return (
    <AbsoluteFill
      style={{
        alignItems: 'center',
        justifyContent: 'center',
        flexDirection: 'column',
        opacity,
      }}
    >
      <Img
        src={staticFile('app-icon.png')}
        style={{width: 150, height: 150}}
      />
      <div
        style={{
          marginTop: 26,
          fontSize: 110,
          fontWeight: 800,
          letterSpacing: -4,
          color: palette.text,
        }}
      >
        Altro
      </div>
      <div style={{marginTop: 12, fontSize: 32, color: palette.muted}}>
        лёгкий браузер с характером
      </div>
      <div style={{marginTop: 36, display: 'flex', gap: 16}}>
        <Chip>Tauri 2 + Rust</Chip>
        <Chip>минимум памяти</Chip>
        <Chip>максимум контроля</Chip>
      </div>
    </AbsoluteFill>
  );
};
