//! What the parts of the window know of it.
use smooth_fs::listing::{GroupBy, SortBy};
use smooth_fs::prefs::{Look, View};
use smooth_fs::{Entry, Location};
use smooth_kit::gtk;
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum How {
    #[default]
    Here,
    /// A tab beside this one, behind it or in front.
    Tab {
        front: bool,
    },
    Window,
    /// On the other side, which is opened for it.
    Side,
}

/// Everything the user can want. Keys, buttons and menus all end up as one of these, and `window::acts` does them. Those
/// about files mean the selection unless they name some.
#[derive(Clone, Debug, PartialEq)]
pub enum Cmd {
    Open,
    OpenIn(How),
    OpenWith(Option<smooth_kit::gio::AppInfo>),
    /// The folder a found or recent file is in, with the file selected.
    ShowInFolder,
    Cut,
    Copy,
    CopyPath,
    Paste,
    PasteInto(PathBuf),
    /// From a drag or a paste. `cut` moves.
    Put {
        from: Vec<PathBuf>,
        to: PathBuf,
        cut: bool,
    },
    LinkTo {
        from: Vec<PathBuf>,
        to: PathBuf,
    },
    /// From a drag out of an archive; `inside` are the paths there.
    TakeOut {
        file: PathBuf,
        inside: Vec<String>,
        to: PathBuf,
    },
    /// Links to what is on the clipboard.
    PasteLinks,
    Trash,
    DeleteForever,
    Restore,
    /// Everything in the trash.
    RestoreAll,
    EmptyTrash,
    Duplicate,
    LinkHere,
    /// In place for one, in a window of its own for several.
    Rename,
    RenameTo(PathBuf, String),
    NewFolder,
    NewFile(Option<PathBuf>),
    /// Asks what it leads to.
    NewLink,
    /// Asks for a type of file that will be in the menu `New`.
    NewType,
    FolderWithSelection,
    Extract {
        here: bool,
    },
    Pack {
        ending: String,
        password: bool,
    },
    Undo,
    Redo,
    SelectAll,
    SelectNone,
    SelectOther,
    Properties,
    Checksum,
    QuickLook,
    Terminal,
    TerminalAsAdmin,
    /// The chosen program or script.
    RunInTerminal,
    /// What the chosen folders hold, or all of them if nothing is chosen.
    Sizes,
    AsAdmin,
    Pin(PathBuf),
    Unpin(PathBuf),
    Wallpaper,
    Mount(String),
    Eject(String),
    View(View),
    /// All of it at once, as a menu has it: this view with that size, folders first or not.
    Look(Look),
    /// Between details and icons.
    ToggleView,
    /// Bigger or smaller by steps, 0 is the usual size.
    Zoom(i32),
    Sort(SortBy, bool),
    Group(GroupBy),
    Hidden,
    SidePane,
    DetailsPane,
    Split,
    OtherSide,
    Back,
    Forward,
    Up,
    Reload,
    /// The address as text.
    Address,
    /// The same, begun with a letter.
    AddressWith(char),
    HomeFolder,
    Search,
    Filter,
    NewTab,
    NewWindow,
    CloseTab,
    ReopenTab,
    NextTab(i32),
    TabAt(usize),
    Fullscreen,
    /// What a right click opens, with the keyboard.
    Menu,
    Settings,
    Close,
}

/// The window as its parts see it, always the side and the tab that have the keyboard.
pub trait Host {
    fn window(&self) -> gtk::Window;
    fn location(&self) -> Location;
    /// From top to bottom.
    fn selection(&self) -> Vec<Entry>;
    fn go(&self, to: Location, how: How);
    fn run(&self, cmd: Cmd);
    /// A short message at the foot of the window.
    fn toast(&self, text: &str);
}
