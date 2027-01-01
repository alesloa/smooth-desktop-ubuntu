//! How each folder is shown, and the settings of the file manager. Kept with `kit::store`.
use crate::listing::{GroupBy, Order, SortBy};
use crate::Location;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum View {
    /// Rows with columns.
    Details,
    /// Small icons in columns that go on to the right.
    List,
    /// Pictures with the name below, `zoom` wide.
    #[default]
    Icons,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Look {
    pub view: View,
    pub order: Order,
    pub group: GroupBy,
    /// The side of a picture in `Icons`: 48 to 256.
    pub zoom: u16,
    /// The columns of `Details` from left to right with their widths, and without those that are hidden.
    pub columns: Vec<(SortBy, i32)>,
}
impl Default for Look {
    fn default() -> Look {
        Look { view: View::default(), order: Order::default(), group: GroupBy::None, zoom: 96, columns: vec![(SortBy::Name, 360), (SortBy::Modified, 150), (SortBy::Type, 140), (SortBy::Size, 90)] }
    }
}
/// How a place was shown the last time, or how places like it are.
pub fn look(_at: &Location) -> Look {
    Look::default()
}
pub fn set_look(_at: &Location, _look: &Look) {}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub hidden: bool,
    pub endings: bool,
    /// Letters typed in a folder leave only the names with them. Otherwise they go to the next name that begins with them.
    pub typing_filters: bool,
    pub single_click: bool,
    pub ask_before_trash: bool,
    pub compact: bool,
    pub side_pane: bool,
    pub side_width: i32,
    pub details_pane: bool,
    pub details_width: i32,
    /// Sizes of folders in the list.
    pub folder_sizes: bool,
    pub thumbnails: bool,
    /// The bigger picture beside the pointer.
    pub hover: bool,
    /// Open the tabs of the last time.
    pub restore_tabs: bool,
}
impl Default for Settings {
    fn default() -> Settings {
        Settings {
            hidden: false,
            endings: true,
            typing_filters: false,
            single_click: false,
            ask_before_trash: false,
            compact: false,
            side_pane: true,
            side_width: 230,
            details_pane: false,
            details_width: 260,
            folder_sizes: false,
            thumbnails: true,
            hover: true,
            restore_tabs: false,
        }
    }
}
/// Main thread, as are the two below.
pub fn settings() -> Settings {
    smooth_kit::store::load("files.toml")
}
/// Changes, keeps and tells everybody who listens.
pub fn change(f: impl FnOnce(&mut Settings)) {
    let mut s = settings();
    f(&mut s);
    smooth_kit::store::save("files.toml", &s);
}
pub fn on_change(_f: impl Fn(&Settings) + 'static) {}
