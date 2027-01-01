//! Settings, rules and the history, kept with `kit::store`.
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// The page it opens with: `processes`, `performance`, …; empty is the last one.
    pub start_page: String,
    pub last_page: String,
    /// Milliseconds between readings; 0 stands still.
    pub every: u64,
    pub on_top: bool,
    /// Goes to the tray instead of the dock when it is minimized or closed.
    pub tray: bool,
    pub ask_before_end: bool,
    /// Apps and background processes apart.
    pub sections: bool,
    pub kernel_processes: bool,
    pub suspicious: bool,
    pub history: bool,
    pub nav_wide: bool,
    /// Network in bytes, not bits.
    pub net_bytes: bool,
    /// The processor as one graph, or one for each thread.
    pub each_core: bool,
    pub kernel_times: bool,
}
impl Default for Settings {
    fn default() -> Settings {
        Settings {
            start_page: String::new(),
            last_page: "processes".into(),
            every: 1000,
            on_top: false,
            tray: false,
            ask_before_end: true,
            sections: true,
            kernel_processes: false,
            suspicious: true,
            history: true,
            nav_wide: true,
            net_bytes: false,
            each_core: false,
            kernel_times: false,
        }
    }
}
/// Main thread, as are the two below.
pub fn settings() -> Settings {
    smooth_kit::store::load("tasks.toml")
}
pub fn change(f: impl FnOnce(&mut Settings)) {
    let mut s = settings();
    f(&mut s);
    smooth_kit::store::save("tasks.toml", &s);
}
pub fn on_change(_f: impl Fn(&Settings) + 'static) {}

/// What is done about a program whenever it runs.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Rule {
    /// The name of the program, in small letters.
    pub program: String,
    pub enabled: bool,
    /// Only above this percentage of the processor, for so many seconds. 0 is always.
    pub above: f32,
    pub secs: u32,
    pub nice: Option<i32>,
    pub cores: Option<Vec<usize>>,
    pub end: bool,
    /// How often it did something.
    pub hits: u32,
}
pub fn rules() -> Vec<Rule> {
    vec![]
}
pub fn set_rules(_r: Vec<Rule>) {}
/// Carries the rules out on a reading. On the thread that measures; says what it did.
pub fn enforce(_s: &crate::data::Snapshot) -> Vec<String> {
    vec![]
}

/// One line of the history: what an app took on a day.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Past {
    pub app: String,
    pub name: String,
    pub icon: Option<String>,
    /// Seconds of processor time.
    pub cpu: f64,
    /// Bytes.
    pub disk: u64,
    pub net: u64,
    /// The most memory it had.
    pub mem: u64,
}
/// Adds a reading. Written to the disk every few minutes and at the end.
pub fn remember(_s: &crate::data::Snapshot) {}
/// The sums of the last days.
pub fn history(_days: u32) -> Vec<Past> {
    vec![]
}
pub fn forget() {}
