//! Undo stack, transactions and the [`Editor`] facade used by the project actor.

use crate::command::Command;
use crate::edit::{Applied, apply};
use crate::error::EditError;
use crate::patch::{Dirty, EntityChange, StatePatch, apply_patch, diff, entity_changes};
use crate::project::Project;
use serde::{Deserialize, Serialize};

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

    fn push(&mut self, label: String, undo: StatePatch, redo: StatePatch) {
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
    pub undo_label: Option<String>,
    pub redo_label: Option<String>,
}

#[derive(Debug, Clone)]
struct Txn {
    label: String,
    base: Project,
}

/// Single-writer project editor: commands, undo/redo and transactions.
#[derive(Debug, Clone)]
pub struct Editor {
    project: Project,
    undo: UndoStack,
    rev: u64,
    txn: Option<Txn>,
    /// Revision at which the project was last saved.
    saved_rev: u64,
}

impl Editor {
    pub fn new(project: Project) -> Self {
        Self { project, undo: UndoStack::default(), rev: 0, txn: None, saved_rev: 0 }
    }

    pub fn project(&self) -> &Project {
        &self.project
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

    fn result(&mut self, changes: Vec<EntityChange>, dirty: Dirty) -> ApplyResult {
        self.rev += 1;
        ApplyResult {
            rev: self.rev,
            changes,
            dirty,
            undo_label: self.undo.undo_label().map(str::to_owned),
            redo_label: self.undo.redo_label().map(str::to_owned),
        }
    }

    /// Applies a command (inside a transaction it is coalesced on commit).
    pub fn apply(&mut self, cmd: &Command) -> Result<ApplyResult, EditError> {
        let Applied { label, forward, backward, changes, dirty, undoable } = apply(&mut self.project, cmd)?;
        if undoable && self.txn.is_none() {
            self.undo.push(label, backward, forward);
        }
        Ok(self.result(changes, dirty))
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
        Ok(self.result(Vec::new(), Dirty::default()))
    }

    /// Rolls back the open transaction exactly.
    pub fn rollback_transaction(&mut self) -> Result<ApplyResult, EditError> {
        let txn = self.txn.take().ok_or(EditError::NoTransaction)?;
        let d = diff(&self.project, &txn.base);
        apply_patch(&mut self.project, &d.forward);
        let changes = entity_changes(&d.forward, &self.project);
        Ok(self.result(changes, d.dirty))
    }

    pub fn undo(&mut self) -> Result<ApplyResult, EditError> {
        if self.txn.is_some() {
            return Err(EditError::TransactionOpen);
        }
        let i = self.undo.cursor.checked_sub(1).ok_or(EditError::NoOp)?;
        let patch = self.undo.entries[i].undo.clone();
        let before = self.project.clone();
        apply_patch(&mut self.project, &patch);
        self.undo.cursor = i;
        let d = diff(&before, &self.project);
        let changes = entity_changes(&patch, &self.project);
        Ok(self.result(changes, d.dirty))
    }

    pub fn redo(&mut self) -> Result<ApplyResult, EditError> {
        if self.txn.is_some() {
            return Err(EditError::TransactionOpen);
        }
        let entry = self.undo.entries.get(self.undo.cursor).ok_or(EditError::NoOp)?;
        let patch = entry.redo.clone();
        let before = self.project.clone();
        apply_patch(&mut self.project, &patch);
        self.undo.cursor += 1;
        let d = diff(&before, &self.project);
        let changes = entity_changes(&patch, &self.project);
        Ok(self.result(changes, d.dirty))
    }

    /// Replaces the project (open/recovery) and clears history.
    pub fn replace(&mut self, project: Project) {
        self.project = project;
        self.undo = UndoStack::default();
        self.txn = None;
        self.rev += 1;
        self.saved_rev = self.rev;
    }
}
