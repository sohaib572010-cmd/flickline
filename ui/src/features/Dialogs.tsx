import { Match, Switch, type JSX } from 'solid-js';
import { setUi, ui } from '../core/store/ui';
import { ExportDialog } from './export/ExportDialog';
import { ShortcutsDialog } from './shortcuts/ShortcutsDialog';
import { CropDialog } from './player/CropDialog';
import { ProjectSettingsDialog, SettingsDialog, AboutDialog } from './settings/SettingsDialog';
import { CoverDialog, RelinkDialog, VoiceoverDialog } from './ExtraDialogs';
import { UpdateDialog } from './updates/UpdateDialog';

export function Dialogs(): JSX.Element {
  const close = (): void => setUi({ dialog: null, exportSelectedOnly: false });
  return (
    <Switch>
      <Match when={ui.dialog === 'export'}>
        <ExportDialog onClose={close} />
      </Match>
      <Match when={ui.dialog === 'shortcuts'}>
        <ShortcutsDialog onClose={close} />
      </Match>
      <Match when={ui.dialog === 'settings'}>
        <SettingsDialog onClose={close} />
      </Match>
      <Match when={ui.dialog === 'projectSettings'}>
        <ProjectSettingsDialog onClose={close} />
      </Match>
      <Match when={ui.dialog === 'crop' && ui.selection[0]}>
        {(id) => <CropDialog clipId={id()} onClose={close} />}
      </Match>
      <Match when={ui.dialog === 'relink'}>
        <RelinkDialog onClose={close} />
      </Match>
      <Match when={ui.dialog === 'cover'}>
        <CoverDialog onClose={close} />
      </Match>
      <Match when={ui.dialog === 'record'}>
        <VoiceoverDialog onClose={close} />
      </Match>
      <Match when={ui.dialog === 'about'}>
        <AboutDialog onClose={close} />
      </Match>
      <Match when={ui.dialog === 'update'}>
        <UpdateDialog onClose={close} />
      </Match>
    </Switch>
  );
}
