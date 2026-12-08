use thiserror::Error;

/// Gemeinsame Fehlertypen. Crate-spezifische Fehler wrappen diesen Typ.
#[derive(Debug, Error)]
pub enum CoreError {
    #[error("unbekannte ID: {0}")]
    UnknownId(String),
    #[error("ungültiger Wert für {field}: {reason}")]
    InvalidValue { field: &'static str, reason: String },
}
