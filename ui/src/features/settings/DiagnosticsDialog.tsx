// Facts for a bug report, and the log of this run.
import { createResource, createSignal, type JSX } from 'solid-js';
import { Checkbox, Dialog, Tabs } from '../../components/Controls';
import { api } from '../../core/ipc';
import { t } from '../../core/i18n';
import { toast } from '../../core/store/ui';

export function DiagnosticsDialog(props: { onClose: () => void }): JSX.Element {
  const [tab, setTab] = createSignal('report');
  const [paths, setPaths] = createSignal(false);
  const [text] = createResource(
    () => [tab(), paths()] as const,
    ([which, p]) => (which === 'log' ? api().logText(p) : api().diagnostics(p)).catch((e: unknown) => String(e)),
  );
  const copy = async (): Promise<void> => {
    try {
      await navigator.clipboard.writeText(text() ?? '');
      toast(t('Copied'));
    } catch (e) {
      toast(String(e), 'error');
    }
  };
  const openLogs = async (): Promise<void> => {
    try {
      await api().openPath((await api().appPaths()).logs);
    } catch (e) {
      toast(String(e), 'error');
    }
  };
  return (
    <Dialog
      title={t('Diagnostics')}
      width={680}
      onClose={props.onClose}
      footer={
        <>
          <button class="btn" onClick={() => void openLogs()}>
            {t('Open log folder')}
          </button>
          <span style={{ flex: 1 }} />
          <button class="btn" onClick={props.onClose}>
            {t('Close')}
          </button>
          <button class="btn primary" disabled={!text()} onClick={() => void copy()}>
            {t('Copy')}
          </button>
        </>
      }
    >
      <p class="muted" style={{ margin: '0 0 8px' }}>
        {t('Helpful in a bug report. Nothing is sent; copy it and paste it where you want it.')}
      </p>
      <Tabs
        tabs={[
          { id: 'report', label: t('Report') },
          { id: 'log', label: t('Log') },
        ]}
        value={tab()}
        onChange={setTab}
      />
      <textarea
        class="field mono diag"
        aria-label={t('Diagnostics')}
        readOnly
        spellcheck={false}
        rows={18}
        value={text.loading ? '…' : (text() ?? '')}
      />
      <Checkbox value={paths()} onChange={setPaths} label={t('Include file paths and names')} />
    </Dialog>
  );
}
