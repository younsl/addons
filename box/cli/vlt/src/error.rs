use thiserror::Error;

#[derive(Debug, Error)]
pub enum VltError {
    #[error("vault is already initialized")]
    AlreadyInitialized,

    #[error("vault is not initialized")]
    NotInitialized,

    #[error("no vault at {0}, run vlt to create one")]
    NoVault(String),

    #[error("invalid master password")]
    InvalidMasterPassword,

    #[error("item not found: {0}")]
    ItemNotFound(String),

    #[error("several items match {0}, use an id instead: {1}")]
    AmbiguousItem(String, String),

    #[error("vault was changed by another vlt process, restart vlt to reload it")]
    ChangedOnDisk,

    #[error("cannot prompt for the {0} without a terminal: {1}")]
    Prompt(&'static str, std::io::Error),

    #[error("invalid input: {0}")]
    InvalidInput(String),

    #[error("crypto error: {0}")]
    Crypto(String),

    #[error("io error: {0}")]
    Io(#[from] std::io::Error),

    #[error("serde error: {0}")]
    Serde(#[from] serde_json::Error),

    #[error("config dir not found")]
    NoConfigDir,
}

pub type VltResult<T> = Result<T, VltError>;
