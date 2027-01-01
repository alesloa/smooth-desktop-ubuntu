//! The services of systemd, those of the system and those of the user.
use super::Result;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Service {
    /// `ssh.service`
    pub id: String,
    pub about: String,
    pub user: bool,
    pub running: bool,
    pub failed: bool,
    /// `enabled`, `disabled`, `static`, `masked`, …
    pub start: String,
    pub pid: u32,
    /// Bytes, if systemd counts them.
    pub mem: Option<u64>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Do {
    Start,
    Stop,
    Restart,
    Enable,
    Disable,
}
pub fn all() -> Result<Vec<Service>> {
    Ok(vec![])
}
/// Polkit asks for a password by itself where one is needed.
pub fn act(_s: &Service, _what: Do) -> Result<()> {
    Ok(())
}
/// The last lines it wrote into the journal.
pub fn log(_s: &Service, _lines: u32) -> Result<String> {
    Ok(String::new())
}
