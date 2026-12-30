//! Edit errors.

use thiserror::Error;

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum EditError {
    #[error("{0} not found")]
    NotFound(String),
    #[error("track is locked")]
    Locked,
    #[error("a linked clip is on a locked track; unlock it, or hold Alt to edit this clip alone")]
    LinkedLocked,
    #[error("invalid edit: {0}")]
    Invalid(String),
    /// A command left the project inconsistent: a bug, never the user's fault.
    #[error("this edit could not be applied")]
    Invariant(Vec<String>),
    #[error("nothing to do")]
    NoOp,
    #[error("no open transaction")]
    NoTransaction,
    #[error("a transaction is already open")]
    TransactionOpen,
}
