import { render } from 'solid-js/web';
import './styles/base.css';
import './components/components.css';
import './app/app.css';
import { App } from './app/App';
import { initBackend } from './core/ipc';

const root = document.getElementById('root');
void initBackend().then(() => {
  if (root) render(() => <App />, root);
});
