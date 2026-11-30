//! Edit errors.

use thiserror::Error;

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum EditError {
    #[error("{0} not found")]
    NotFound(String),
    #[error("track is locked")]
    Locked,
    #[error("invalid edit: {0}")]
    Invalid(String),
    #[error("nothing to do")]
    NoOp,
    #[error("no open transaction")]
    NoTransaction,
    #[error("a transaction is already open")]
    TransactionOpen,
}
