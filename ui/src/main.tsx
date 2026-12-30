import { render } from 'solid-js/web';
import './styles/base.css';
import './components/components.css';
import './app/app.css';
import { App } from './app/App';
import { PlayerWindow } from './features/player/PlayerWindow';
import { initBackend } from './core/ipc';
import { applyDirection } from './core/language';
import { initTheme, onThemeChange } from './core/theme';
import { refreshTimelineTheme } from './features/timeline/render';

onThemeChange(refreshTimelineTheme);
initTheme();
applyDirection();

const root = document.getElementById('root');
void initBackend().then(() => {
  // The window for a second screen runs the same page.
  const second = location.hash === '#player';
  if (root) render(() => (second ? <PlayerWindow /> : <App />), root);
  if (second) return;
  if (import.meta.env.VITE_BENCH) void import('./bench/app').then((m) => m.startBench());
});
