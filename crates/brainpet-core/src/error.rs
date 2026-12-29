use thiserror::Error;

#[derive(Debug, Error)]
pub enum Error {
    #[error("database error: {0}")]
    Db(#[from] rusqlite::Error),

    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("invalid config.toml: {0}")]
    ConfigParse(#[from] toml::de::Error),

    #[error("could not write config.toml: {0}")]
    ConfigWrite(#[from] toml::ser::Error),

    #[error("could not determine the data directory (is %APPDATA% set?)")]
    NoDataDir,

    #[error("todo #{0} not found")]
    TodoNotFound(i64),

    #[error("todo #{0} is already done")]
    TodoAlreadyDone(i64),

    #[error("a focus session is already running ({0} min left); stop it with `pet focus --stop`")]
    FocusActive(i64),

    #[error("{0}")]
    Invalid(String),
}

pub type Result<T> = std::result::Result<T, Error>;
