//! What the computer is told to do. Everything here can wait for the system: call it on a thread.
pub mod boot;
pub mod power;
pub mod process;
pub mod services;
pub mod startup;
pub mod users;

/// Why something did not work, to be shown. `denied`: with the rights of an administrator it may.
#[derive(Clone, Debug, PartialEq)]
pub struct Error {
    pub text: String,
    pub denied: bool,
}
pub type Result<T> = std::result::Result<T, Error>;
