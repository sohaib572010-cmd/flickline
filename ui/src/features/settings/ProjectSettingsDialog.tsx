import { createSignal, type JSX } from 'solid-js';
import { Dialog, Select, Toggle } from '../../components/Controls';
import { NumberField } from '../../components/NumberField';
import { run } from '../../core/actions';
import { api } from '../../core/ipc';
import type { AspectPreset, ProxyUse, Rational } from '../../core/ipc/model';
import { t } from '../../core/i18n';
import { project } from '../../core/store/project';

const FPS_OPTIONS: { value: string; label: string }[] = [
  '24000/1001',
  '24/1',
  '25/1',
  '30000/1001',
  '30/1',
  '48/1',
  '50/1',
  '60000/1001',
  '60/1',
  '120/1',
].map((v) => ({
  value: v,
  label: (Number(v.split('/')[0]) / Number(v.split('/')[1])).toFixed(3).replace(/\.?0+$/, ''),
}));

/** A size the renderer accepts: even, 16 to 8192. */
export const canvasSide = (v: number): number =>
  Number.isFinite(v) ? Math.min(8192, Math.max(16, Math.round(v / 2) * 2)) : 1080;

function Row(props: { label: string; children: JSX.Element }): JSX.Element {
  return (
    <div class="frow">
      <span>{props.label}</span>
      <div>{props.children}</div>
    </div>
  );
}

export function ProjectSettingsDialog(props: { onClose: () => void }): JSX.Element {
  const s = project.settings;
  const [w, setW] = createSignal(s?.canvas.width ?? 1920);
  const [h, setH] = createSignal(s?.canvas.height ?? 1080);
  const [rate, setRate] = createSignal(s ? `${s.fps.num}/${s.fps.den}` : '30/1');
  const [proxies, setProxies] = createSignal<ProxyUse>(s?.proxies ?? 'auto');
  const [arrange, setArrange] = createSignal(s?.arrangeLayers ?? true);
  const [copy, setCopy] = createSignal(s?.copyMedia ?? false);
  // A rate that is not in the list, from a file, stays selectable.
  const own = s && !FPS_OPTIONS.some((o) => o.value === `${s.fps.num}/${s.fps.den}`) ? s.fps : null;
  const rates = own
    ? [{ value: `${own.num}/${own.den}`, label: (own.num / own.den).toFixed(3) }, ...FPS_OPTIONS]
    : FPS_OPTIONS;
  const save = async (): Promise<void> => {
    if (!s) return;
    const [n, d] = rate().split('/').map(Number);
    const fps: Rational = { num: n ?? 30, den: d ?? 1 };
    const width = canvasSide(w());
    const height = canvasSide(h());
    // The name of the shape stays while the shape does.
    const same = Math.abs(width / height - s.canvas.width / s.canvas.height) < 0.002;
    const preset: AspectPreset = same ? s.canvas.preset : 'custom';
    const ok = await run({
      type: 'setProjectSettings',
      settings: {
        ...s,
        canvas: { width, height, preset },
        fps,
        proxies: proxies(),
        arrangeLayers: arrange(),
        copyMedia: copy(),
      },
    });
    if (!ok) return;
    if (proxies() !== s.proxies) void api().ensureProxies();
    props.onClose();
  };
  return (
    <Dialog
      title={t('Project settings')}
      width={480}
      onClose={props.onClose}
      footer={
        <>
          <button class="btn" onClick={props.onClose}>
            {t('Cancel')}
          </button>
          <button class="btn primary" onClick={() => void save()}>
            {t('Save')}
          </button>
        </>
      }
    >
      <div class="form">
        <Row label={t('Size')}>
          <div dir="ltr" style={{ display: 'flex', gap: '6px', 'align-items': 'center' }}>
            <NumberField aria-label={t('Width')} value={w()} min={16} max={8192} step={2} decimals={0} onInput={setW} />
            ×
            <NumberField
              aria-label={t('Height')}
              value={h()}
              min={16}
              max={8192}
              step={2}
              decimals={0}
              onInput={setH}
            />
          </div>
        </Row>
        <Row label={t('Frame rate')}>
          <Select aria-label={t('Frame rate')} value={rate()} options={rates} onChange={setRate} />
        </Row>
        <Row label={t('Imported media')}>
          <Select
            aria-label={t('Imported media')}
            value={copy() ? 'copy' : 'stay'}
            options={[
              { value: 'stay', label: t('Stay in original location') },
              { value: 'copy', label: t('Copy to project') },
            ]}
            onChange={(v) => setCopy(v === 'copy')}
          />
        </Row>
        <Row label={t('Proxies')}>
          <Select
            aria-label={t('Proxies')}
            value={proxies()}
            options={[
              { value: 'auto', label: t('Automatic (large videos)') },
              { value: 'always', label: t('For every video') },
              { value: 'never', label: t('Off') },
            ]}
            onChange={setProxies}
          />
        </Row>
        <p class="muted" style={{ margin: 0 }}>
          {t('Proxies are smaller copies that make editing smoother. Exports always use the original files.')}
        </p>
        <Row label={t('Arrange layers')}>
          <Toggle aria-label={t('Arrange layers')} value={arrange()} onChange={setArrange} />
        </Row>
      </div>
    </Dialog>
  );
}
