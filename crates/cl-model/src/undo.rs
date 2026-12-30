//! Undo stack, transactions and the [`Editor`] facade used by the project actor.

use crate::command::Command;
use crate::edit::{Applied, apply, apply_from};
use crate::error::EditError;
use crate::patch::{Dirty, EntityChange, MediaChange, StatePatch, apply_patch, diff, entity_changes};
use crate::project::Project;
use crate::timeline::{ClipKind, Timeline};
use cl_core::{ClipId, Time};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

#[derive(Debug, Clone)]
struct Entry {
    label: String,
    undo: StatePatch,
    redo: StatePatch,
    bytes: usize,
}

/// Memory-bounded undo/redo stack (keeps at least `min_entries`).
#[derive(Debug, Clone)]
pub struct UndoStack {
    entries: Vec<Entry>,
    cursor: usize,
    max_bytes: usize,
    min_entries: usize,
    bytes: usize,
}

impl Default for UndoStack {
    fn default() -> Self {
        Self::new(256 * 1024 * 1024, 500)
    }
}

impl UndoStack {
    pub fn new(max_bytes: usize, min_entries: usize) -> Self {
        Self { entries: Vec::new(), cursor: 0, max_bytes, min_entries, bytes: 0 }
    }

    fn push(&mut self, label: String, mut undo: StatePatch, mut redo: StatePatch) {
        // Magnet and linkage are view state: they never make an undo step.
        if let (Some(u), Some(r)) = (&mut undo.settings, &redo.settings) {
            u.edit = r.edit;
            if u == r {
                undo.settings = None;
                redo.settings = None;
            }
        }
        if undo.is_empty() && redo.is_empty() {
            return;
        }
        for e in self.entries.drain(self.cursor..) {
            self.bytes -= e.bytes;
        }
        let bytes = undo.approx_bytes() + redo.approx_bytes();
        self.bytes += bytes;
        self.entries.push(Entry { label, undo, redo, bytes });
        self.cursor = self.entries.len();
        while self.bytes > self.max_bytes && self.entries.len() > self.min_entries {
            let e = self.entries.remove(0);
            self.bytes -= e.bytes;
            self.cursor -= 1;
        }
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn undo_label(&self) -> Option<&str> {
        self.cursor.checked_sub(1).and_then(|i| self.entries.get(i)).map(|e| e.label.as_str())
    }

    pub fn redo_label(&self) -> Option<&str> {
        self.entries.get(self.cursor).map(|e| e.label.as_str())
    }
}

/// Result of an editor operation, sent to the UI as a project patch.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct ApplyResult {
    #[cfg_attr(feature = "specta", specta(type = specta_typescript::Number))]
    pub rev: u64,
    pub changes: Vec<EntityChange>,
    pub dirty: Dirty,
    /// Side effects worth telling the user, such as a removed transition.
    #[serde(default)]
    pub notices: Vec<String>,
    pub undo_label: Option<String>,
    pub redo_label: Option<String>,
    /// The open compound clip is gone or this step happened outside it: the
    /// shown timeline is another one now and has to be read again.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub reload: bool,
}

/// A compound clip on the way to the shown timeline.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct ScopeStep {
    pub id: ClipId,
    pub name: String,
}

/// The steps that can be undone and redone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct History {
    pub labels: Vec<String>,
    pub applied: u32,
}

/// The whole project with what the UI needs to continue from it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct ProjectSnapshot {
    pub project: Arc<Project>,
    #[cfg_attr(feature = "specta", specta(type = specta_typescript::Number))]
    pub rev: u64,
    pub undo_label: Option<String>,
    pub redo_label: Option<String>,
    /// The compound clips that lead to the shown timeline; empty = the
    /// project's own.
    #[serde(default)]
    pub scope: Vec<ScopeStep>,
}

#[derive(Debug, Clone)]
struct Txn {
    label: String,
    base: Arc<Project>,
}

/// Single-writer project editor: commands, undo/redo and transactions.
#[derive(Debug, Clone)]
pub struct Editor {
    /// Shared with the engine: an edit builds a new project and swaps it in.
    project: Arc<Project>,
    undo: UndoStack,
    rev: u64,
    txn: Option<Txn>,
    /// Revision at which the project was last saved.
    saved_rev: u64,
    /// Compound clips from the outermost to the open one.
    scope: Vec<ClipId>,
    /// What is shown and edited: the project, with the timeline of the open
    /// compound clip in place of its own.
    view: Arc<Project>,
    /// The project `view` was taken from.
    shown_from: Arc<Project>,
}

fn inside<'a>(p: &'a Project, path: &[ClipId]) -> Option<&'a Timeline> {
    path.iter().try_fold(&p.timeline, |t, id| match &t.clip(*id)?.kind {
        ClipKind::Compound(c) => Some(&*c.timeline),
        _ => None,
    })
}

fn view_of(p: &Arc<Project>, path: &[ClipId]) -> Option<Arc<Project>> {
    if path.is_empty() {
        return Some(p.clone());
    }
    let timeline = inside(p, path)?.clone();
    let mut v = Project { timeline: Timeline::default(), ..Project::clone(p) };
    v.timeline = timeline;
    Some(Arc::new(v))
}

impl Editor {
    pub fn new(project: Project) -> Self {
        let project = Arc::new(project);
        Self {
            view: project.clone(),
            shown_from: project.clone(),
            project,
            undo: UndoStack::default(),
            rev: 0,
            txn: None,
            saved_rev: 0,
            scope: Vec::new(),
        }
    }

    /// The timeline being edited, as a project (cheap).
    pub fn view(&self) -> Arc<Project> {
        self.view.clone()
    }

    pub fn scope(&self) -> &[ClipId] {
        &self.scope
    }

    /// Opens the timeline inside a compound clip (`path` from the outermost
    /// one), or goes back to the project's own with an empty path. Every
    /// command works on the open timeline from then on. Returns `t`, a time on
    /// the timeline shown so far, as a time on the new one.
    pub fn open_scope(&mut self, path: &[ClipId], t: Time) -> Result<Time, EditError> {
        let view = view_of(&self.project, path).ok_or_else(|| EditError::NotFound("compound clip".into()))?;
        let common = self.scope.iter().zip(path).take_while(|(a, b)| a == b).count();
        let step = |path: &[ClipId]| {
            let (id, outer) = path.split_last()?;
            let c = inside(&self.project, outer)?.clip(*id)?;
            match &c.kind {
                ClipKind::Compound(cc) => Some((c.start, c.duration, cc.source_in, cc.rate)),
                _ => None,
            }
        };
        let mut t = t;
        for n in (common + 1..=self.scope.len()).rev() {
            if let Some((start, duration, from, rate)) = step(&self.scope[..n]) {
                t = start + (t - from).scale_f64(1.0 / rate).clamp_to(Time::ZERO, duration);
            }
        }
        for n in common + 1..=path.len() {
            if let Some((start, duration, from, rate)) = step(&path[..n]) {
                t = from + (t - start).clamp_to(Time::ZERO, duration).scale_f64(rate);
            }
        }
        self.scope = path.to_vec();
        self.view = view;
        Ok(t.max(Time::ZERO))
    }

    /// `cmd` as a command on the whole project.
    fn scoped(&self, cmd: &Command) -> Command {
        if self.scope.is_empty() || cmd.is_project_wide() {
            return cmd.clone();
        }
        match cmd {
            // Parts for the project and parts for the timeline can be mixed.
            Command::Batch { label, commands } => {
                Command::Batch { label: label.clone(), commands: commands.iter().map(|c| self.scoped(c)).collect() }
            }
            _ => Command::InCompound { path: self.scope.clone(), command: Box::new(cmd.clone()) },
        }
    }

    /// Brings the view up to date with the project and turns `changes` into
    /// those of the shown timeline. `travel` = a step through the history,
    /// which goes to where something happened.
    fn refresh(&mut self, changes: Vec<EntityChange>, dirty: Dirty, travel: bool) -> (Vec<EntityChange>, Dirty, bool) {
        let before = std::mem::replace(&mut self.shown_from, self.project.clone());
        if self.scope.is_empty() {
            self.view = self.project.clone();
            return (changes, dirty, false);
        }
        let old = self.view.clone();
        let depth = self.scope.len();
        loop {
            if let Some(v) = view_of(&self.project, &self.scope) {
                let same = || inside(&before, &self.scope) == inside(&self.project, &self.scope);
                if self.scope.len() == depth {
                    let d = diff(&old, &v);
                    if !(travel && d.forward.is_empty()) {
                        self.view = v;
                        return (entity_changes(&d.forward, &self.view), d.dirty, false);
                    }
                } else if self.scope.is_empty() || !travel || !same() {
                    self.view = v;
                    break;
                }
            }
            self.scope.pop();
        }
        (Vec::new(), Dirty { all: true, ranges: Vec::new() }, true)
    }

    pub fn project(&self) -> &Project {
        &self.project
    }

    /// The current state, shared (cheap).
    pub fn snapshot(&self) -> Arc<Project> {
        self.project.clone()
    }

    pub fn full_snapshot(&self) -> ProjectSnapshot {
        ProjectSnapshot {
            project: self.view.clone(),
            rev: self.rev,
            undo_label: self.undo.undo_label().map(str::to_owned),
            redo_label: self.undo.redo_label().map(str::to_owned),
            scope: self
                .scope
                .iter()
                .enumerate()
                .filter_map(|(i, id)| {
                    let name = inside(&self.project, &self.scope[..i])?.clip(*id)?.name.clone();
                    Some(ScopeStep { id: *id, name })
                })
                .collect(),
        }
    }

    pub fn rev(&self) -> u64 {
        self.rev
    }

    pub fn is_dirty(&self) -> bool {
        self.rev != self.saved_rev
    }

    pub fn mark_saved(&mut self) {
        self.saved_rev = self.rev;
    }

    pub fn in_transaction(&self) -> bool {
        self.txn.is_some()
    }

    pub fn undo_stack(&self) -> &UndoStack {
        &self.undo
    }

    fn result(&mut self, changes: Vec<EntityChange>, dirty: Dirty, travel: bool) -> ApplyResult {
        self.rev += 1;
        let (changes, dirty, reload) = self.refresh(changes, dirty, travel);
        ApplyResult {
            rev: self.rev,
            changes,
            dirty,
            notices: Vec::new(),
            undo_label: self.undo.undo_label().map(str::to_owned),
            redo_label: self.undo.redo_label().map(str::to_owned),
            reload,
        }
    }

    /// Applies a command (inside a transaction it is coalesced on commit).
    pub fn apply(&mut self, cmd: &Command) -> Result<ApplyResult, EditError> {
        let cmd = &self.scoped(cmd);
        let mut next = Project::clone(&self.project);
        let Applied { label, forward, backward, changes, dirty, undoable, notices } =
            apply_from(&self.project, &mut next, cmd)?;
        match &mut self.txn {
            // Imports, proxies and flags that arrive during a gesture are not
            // part of it: they also change the state its undo returns to.
            Some(t) if !cmd.is_undoable() => {
                let mut base = Project::clone(&t.base);
                if apply(&mut base, cmd).is_ok() {
                    t.base = Arc::new(base);
                }
            }
            None if undoable => self.undo.push(label, backward, forward),
            _ => {}
        }
        self.project = Arc::new(next);
        Ok(ApplyResult { notices, ..self.result(changes, dirty, false) })
    }

    /// Commits a finished gesture as one undo step. When it changed nothing,
    /// the revision stays and there is no undo step.
    pub fn commit_gesture(&mut self, label: String, commands: Vec<Command>) -> Result<ApplyResult, EditError> {
        let mut next = Project::clone(&self.project);
        let a = match apply_from(&self.project, &mut next, &self.scoped(&Command::Batch { label, commands })) {
            Ok(a) if !a.forward.is_empty() => a,
            Ok(_) | Err(EditError::NoOp) => return Ok(self.unchanged()),
            Err(e) => return Err(e),
        };
        if self.txn.is_none() {
            self.undo.push(a.label, a.backward, a.forward);
        }
        self.project = Arc::new(next);
        Ok(ApplyResult { notices: a.notices, ..self.result(a.changes, a.dirty, false) })
    }

    fn unchanged(&self) -> ApplyResult {
        ApplyResult {
            rev: self.rev,
            changes: Vec::new(),
            dirty: Dirty::default(),
            notices: Vec::new(),
            undo_label: self.undo.undo_label().map(str::to_owned),
            redo_label: self.undo.redo_label().map(str::to_owned),
            reload: false,
        }
    }

    pub fn begin_transaction(&mut self, label: impl Into<String>) -> Result<(), EditError> {
        if self.txn.is_some() {
            return Err(EditError::TransactionOpen);
        }
        self.txn = Some(Txn { label: label.into(), base: self.project.clone() });
        Ok(())
    }

    /// Commits the open transaction as a single undo entry.
    pub fn commit_transaction(&mut self) -> Result<ApplyResult, EditError> {
        let txn = self.txn.take().ok_or(EditError::NoTransaction)?;
        let d = diff(&txn.base, &self.project);
        if !d.forward.is_empty() {
            self.undo.push(txn.label, d.backward, d.forward);
        }
        Ok(self.result(Vec::new(), Dirty::default(), false))
    }

    /// Rolls back the open transaction exactly.
    pub fn rollback_transaction(&mut self) -> Result<ApplyResult, EditError> {
        let txn = self.txn.take().ok_or(EditError::NoTransaction)?;
        let d = diff(&self.project, &txn.base);
        self.project = txn.base;
        let changes = entity_changes(&d.forward, &self.project);
        Ok(self.result(changes, d.dirty, false))
    }

    pub fn undo(&mut self) -> Result<ApplyResult, EditError> {
        let i = self.undo.cursor.checked_sub(1).ok_or(EditError::NoOp)?;
        self.travel(i, |e| &e.undo, i)
    }

    pub fn redo(&mut self) -> Result<ApplyResult, EditError> {
        let i = self.undo.cursor;
        self.travel(i, |e| &e.redo, i + 1)
    }

    /// Names of all steps, oldest first, and how many of them are applied.
    pub fn history(&self) -> History {
        History {
            labels: self.undo.entries.iter().map(|e| e.label.clone()).collect(),
            applied: self.undo.cursor as u32,
        }
    }

    /// Undoes or redoes until `applied` steps are in effect.
    pub fn history_jump(&mut self, applied: u32) -> Result<ApplyResult, EditError> {
        if self.txn.is_some() {
            return Err(EditError::TransactionOpen);
        }
        let (from, to) = (self.undo.cursor, applied as usize);
        if from == to || to > self.undo.entries.len() {
            return Err(EditError::NoOp);
        }
        let mut next = Project::clone(&self.project);
        let mut step = |patch: &StatePatch| {
            let mut patch = patch.clone();
            keep_current_facts(&mut patch, &self.project);
            apply_patch(&mut next, &patch);
        };
        if to < from {
            self.undo.entries[to..from].iter().rev().for_each(|e| step(&e.undo));
        } else {
            self.undo.entries[from..to].iter().for_each(|e| step(&e.redo));
        }
        let d = diff(&self.project, &next);
        self.project = Arc::new(next);
        self.undo.cursor = to;
        let changes = entity_changes(&d.forward, &self.project);
        Ok(self.result(changes, d.dirty, true))
    }

    /// Applies one side of history entry `i` and moves the cursor.
    fn travel(
        &mut self,
        i: usize,
        side: impl Fn(&Entry) -> &StatePatch,
        cursor: usize,
    ) -> Result<ApplyResult, EditError> {
        if self.txn.is_some() {
            return Err(EditError::TransactionOpen);
        }
        let mut patch = side(self.undo.entries.get(i).ok_or(EditError::NoOp)?).clone();
        keep_current_facts(&mut patch, &self.project);
        let mut next = Project::clone(&self.project);
        apply_patch(&mut next, &patch);
        let d = diff(&self.project, &next);
        self.project = Arc::new(next);
        self.undo.cursor = cursor;
        let changes = entity_changes(&patch, &self.project);
        Ok(self.result(changes, d.dirty, true))
    }

    /// Replaces the project (open/recovery) and clears history.
    pub fn replace(&mut self, project: Project) {
        self.project = Arc::new(project);
        self.view = self.project.clone();
        self.shown_from = self.project.clone();
        self.scope.clear();
        self.undo = UndoStack::default();
        self.txn = None;
        self.rev += 1;
        self.saved_rev = self.rev;
    }
}

/// History never brings back view state (magnet, linkage) or old facts about
/// a media file (probe, proxy, missing status).
fn keep_current_facts(patch: &mut StatePatch, now: &Project) {
    if let Some(s) = &mut patch.settings {
        s.edit = now.settings.edit;
    }
    for m in &mut patch.media {
        if let MediaChange::Set { asset } = m
            && let Some(cur) = now.media.get(&asset.id)
            && cur.path == asset.path
        {
            asset.info = cur.info.clone();
            asset.status = cur.status;
            asset.proxy = cur.proxy.clone();
        }
    }
}
