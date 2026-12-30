import { Match, Switch, type JSX } from 'solid-js';
import { setUi, ui } from '../core/store/ui';
import { ExportDialog } from './export/ExportDialog';
import { ExportQueue } from './export/ExportQueue';
import { StillDialog } from './export/StillDialog';
import { NotesDialog, PackageDialog, TimelineDialog } from './ProjectDialogs';
import { ShortcutsDialog } from './shortcuts/ShortcutsDialog';
import { AboutDialog } from './settings/AboutDialog';
import { DiagnosticsDialog } from './settings/DiagnosticsDialog';
import { ProjectSettingsDialog } from './settings/ProjectSettingsDialog';
import { SettingsDialog } from './settings/SettingsDialog';
import { CoverDialog, RelinkDialog } from './ExtraDialogs';
import { Palette } from './Palette';
import { VoiceDialog } from './VoiceDialog';
import { UpdateDialog } from './updates/UpdateDialog';

export function Dialogs(): JSX.Element {
  const close = (): void => setUi({ dialog: null, exportSelectedOnly: false });
  return (
    <Switch>
      <Match when={ui.dialog === 'palette'}>
        <Palette onClose={close} />
      </Match>
      <Match when={ui.dialog === 'export'}>
        <ExportDialog onClose={close} />
      </Match>
      <Match when={ui.dialog === 'exports'}>
        <ExportQueue onClose={close} />
      </Match>
      <Match when={ui.dialog === 'still'}>
        <StillDialog onClose={close} />
      </Match>
      <Match when={ui.dialog === 'package'}>
        <PackageDialog onClose={close} />
      </Match>
      <Match when={ui.dialog === 'timeline'}>
        <TimelineDialog onClose={close} />
      </Match>
      <Match when={ui.dialog === 'notes'}>
        <NotesDialog onClose={close} />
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
      <Match when={ui.dialog === 'relink'}>
        <RelinkDialog onClose={close} />
      </Match>
      <Match when={ui.dialog === 'cover'}>
        <CoverDialog onClose={close} />
      </Match>
      <Match when={ui.dialog === 'record'}>
        <VoiceDialog onClose={close} />
      </Match>
      <Match when={ui.dialog === 'diagnostics'}>
        <DiagnosticsDialog onClose={close} />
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
