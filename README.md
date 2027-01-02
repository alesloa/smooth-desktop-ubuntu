<h1 align="center">Smooth Desktop for Ubuntu</h1>
<p align="center">A floating glass bar, Start, quick search, a file explorer and a task manager for Ubuntu.<br>Quit, and Ubuntu is back as it was.</p>

![The bar, the explorer and the task manager on Ubuntu](docs/images/desktop.webp)

**This is [Smooth Desktop](https://github.com/laroping/smooth-desktop) by [laroping](https://github.com/laroping), made to work on Ubuntu.**
The idea, the looks and the features are theirs, and so is a large part of the code. It was made for Windows 11. Here the same desktop runs on
Ubuntu with GNOME. [Everybody whose work is in it](#who-made-it) is named below.

If you use Windows, get [the original](https://github.com/laroping/smooth-desktop).

> **State: 1.0, young.** It is careful with your files, your dock and your top bar, but it is new on Ubuntu, so expect rough edges.

## What is in it

| | |
|---|---|
| ![The explorer](docs/images/files.webp) | ![The task manager](docs/images/tasks.webp) |
| **Explorer.** Tabs, two folders side by side, thumbnails, archives that open like folders, undo, and a look into any file with <kbd>Space</kbd> | **Task manager.** Processes, graphs for every disk, network and graphics card, startup, services, and rules for programs |

**The bar** has one island per thing: apps, date and weather, memory, processor, disks, network, AI plan limits, GitHub activity, screen time,
wallpaper. Drag islands and apps to reorder them. Windows show live previews that can be dragged to where the window should go. It stands at any of the
four edges of the screen, on every screen, and can hide by itself.

**The pill** in the middle shows what matters now: music, a running timer, the next event, a notification, the volume, a login code to copy. Click it
and it becomes the home panel, with a player, a timer, the last things you copied, files you dropped there, to-dos, notifications and a calendar.

**Start and search** open with the Super key: apps, Steam games, settings, files, sums, and the web. Drop one pinned app on another to make a folder.
**Quick search** opens with <kbd>Alt</kbd>+<kbd>Space</kbd> in any program.

**The explorer** opens with <kbd>Super</kbd>+<kbd>E</kbd>, and wherever a folder is opened, also by "show in folder" in a browser. It has tabs, two
folders side by side, thumbnails, folder sizes, search, renaming of many files at once, and undo. <kbd>Space</kbd> shows a look into the selected
file: pictures, Photoshop files, PDF, text, music and videos that play. Copies can be paused, and ask before they replace something.
Archives open like folders, and files can be dragged out of them. Dragged files move on the same disk and are copied to another one; what comes from
another program is copied. <kbd>Ctrl</kbd> copies, <kbd>Shift</kbd> moves, and the right button asks.

**The task manager** opens with <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>Esc</kbd>: processes by app, performance with graphs, a history by app and by minute, startup,
users, services of systemd, and rules that a program keeps after a restart. Its page Boost says what is slow, and has a profile for games and one for work: each
closes the programs that are in the way, and opens them again when you switch it off.

**What you copied** opens with <kbd>Super</kbd>+<kbd>V</kbd>. **A screenshot** flies into the pill and waits there for a few seconds.
**Alt+Tab** shows live windows; type to filter. **Quick settings** hold Wi-Fi, Bluetooth, sound, a volume for every app, brightness and power mode.

Colours follow the wallpaper. There is a dark and a light theme, keyboard control everywhere, and no movement when Ubuntu is told to show no animations.
**16 languages:** English, Čeština, Deutsch, Español, Français, Italiano, Magyar, Polski, Português, Tiếng Việt, Türkçe, Русский, 日本語, 简体中文, 繁體中文, 한국어.
The explorer and the task manager are translated into Deutsch, Español, Français, Polski and Русский. In the other languages a part of them is still in
English: a small one in 日本語 and 简体中文, and most or all of it in Čeština, Italiano, Magyar, Tiếng Việt and 한국어.

<details>
<summary><b>All keys</b></summary>

| Keys | |
|---|---|
| <kbd>Super</kbd> or <kbd>Ctrl</kbd>+<kbd>Esc</kbd> | Start and search |
| <kbd>Alt</kbd>+<kbd>Space</kbd> | quick search |
| <kbd>Super</kbd>+<kbd>E</kbd> | explorer |
| <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>Esc</kbd> | task manager |
| <kbd>Super</kbd>+<kbd>1</kbd>…<kbd>9</kbd> | that app on the bar; with <kbd>Shift</kbd> a new window |
| <kbd>Super</kbd>+<kbd>A</kbd> | quick settings |
| <kbd>Super</kbd>+<kbd>N</kbd> | notifications in the home panel |
| <kbd>Super</kbd>+<kbd>Ctrl</kbd>+<kbd>V</kbd> | volume of each app, and where the sound goes |
| <kbd>Super</kbd>+<kbd>B</kbd> | the icons other programs keep in the background, with the arrows |
| <kbd>Super</kbd>+<kbd>V</kbd> | what you copied; <kbd>Ctrl</kbd>+<kbd>Enter</kbd> copies it without pasting, <kbd>Ctrl</kbd>+<kbd>P</kbd> keeps it |
| <kbd>Alt</kbd>+<kbd>Tab</kbd> | windows |
| middle click on an app | a new window, or close it: *Settings → Bar → Apps* |
| <kbd>Shift</kbd>+right click on a background icon | pin it, unpin it or end its program |
| drag a window's preview | move the window there, also to another screen; <kbd>Esc</kbd> puts it back |

Each of these can be handed back to GNOME in the settings.

</details>

<details>
<summary><b>Keys in the explorer</b></summary>

| Keys | |
|---|---|
| <kbd>Ctrl</kbd>+<kbd>T</kbd>, <kbd>Ctrl</kbd>+<kbd>W</kbd>, <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>T</kbd> | new tab, close it, open it again |
| <kbd>Ctrl</kbd>+<kbd>N</kbd>, <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>N</kbd> | new window, new folder |
| <kbd>Ctrl</kbd>+<kbd>\</kbd>, <kbd>F6</kbd> | two folders side by side, go to the other one |
| <kbd>Space</kbd> | a look into the file |
| <kbd>Ctrl</kbd>+<kbd>F</kbd>, <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>F</kbd> | search, show only names that fit |
| <kbd>Ctrl</kbd>+<kbd>L</kbd> | the address as text |
| <kbd>F2</kbd> | rename one or many |
| <kbd>Ctrl</kbd>+<kbd>Z</kbd>, <kbd>Ctrl</kbd>+<kbd>Y</kbd> | undo, redo |
| <kbd>Ctrl</kbd>+<kbd>H</kbd> | hidden files |
| <kbd>F9</kbd>, <kbd>Alt</kbd>+<kbd>P</kbd> | side pane, details |
| <kbd>Ctrl</kbd>+<kbd>,</kbd> | settings |

Most of them can be changed in the settings of the explorer, under *Shortcuts*.

</details>

## Getting it

You need **Ubuntu 26.04 with GNOME 50** on x64. Build it with this:

```sh
sudo apt install git cargo
git clone https://github.com/alesloa/smooth-desktop-ubuntu
cd smooth-desktop-ubuntu
xargs -a dev/packages sudo apt install
cargo build --release
target/release/smooth --install
```

Rust from [rustup](https://rustup.rs) does as well, from version 1.92 on. Put `build-essential` in the place of `cargo` then.

Then **log out and in once**. GNOME looks for new extensions only when you log in. After that, Smooth starts by itself.

```
smooth                  start it, or open its settings if it is running
smooth --try            beside the dock and the top bar, no keys taken
smooth --quit           end it
smooth --restore        end it even if it hangs, and bring the dock, the top bar and your file manager back
smooth --uninstall      remove it, with everything it added elsewhere
smooth-files [FOLDER]   the explorer alone; --select FILE shows that file, --new-window takes no open one
smooth-tasks            the task manager alone
smooth-tasks --undo-profile    open again what the profile for games or for work has closed
```

Everything is in your home folder: the programs in `~/.local/bin`, the extension in `~/.local/share/gnome-shell/extensions`, and the settings in
`~/.local/share/smooth`.

These packages are worth having. Everything works without them, only with less to see:

```sh
sudo apt install gstreamer1.0-plugins-good ffmpegthumbnailer poppler-utils 7zip libheif-plugin-libde265
```

They are for films and music in the quick look, thumbnails of films and PDF files, more kinds of archives, and photos from iPhones.
For most RAR files you also need `7zip-rar`.

Programs that make thumbnails and open archives see only the file they work on, and no network. `bubblewrap` does that, which Ubuntu has already.

## Quit, and it is gone

- The dock and the top bar are only moved out of sight. They come back when Smooth quits, crashes or is killed, and the keys go back to GNOME.
- What opened folders before is written down **before** Smooth takes over, and gets its place back afterwards. If you have chosen another app
  meanwhile, your choice stays.
- A second, tiny process waits for the first, and tidies up if that one is killed.
- No system file is touched. Smooth asks for your password only for things that need an administrator, such as a file that belongs to the system. What runs then
  is the program in your home folder, so only give the password when you have just asked for such a thing.

If all else fails: `gnome-extensions disable smooth@alesloa.github.io`.

## Privacy

No telemetry and no account. It talks to the network only for this:

| | |
|---|---|
| New versions | asks GitHub for the latest release. Nothing about you is sent. Can be switched off under *Settings → About* |
| Weather | what you type to find your town, then its coordinates, to [Open-Meteo](https://open-meteo.com), once you switch it on |
| GitHub activity | your public contributions page, once you enter a user name |
| Calendars | the `.ics` addresses you add |
| Covers of songs | the picture at the address the player names, such as one of Spotify |
| AI plan limits | files that other programs keep on your computer, and the `https://` addresses you add, if any |

The clipboard list is a folder on your computer and nothing else. It can be switched off, and leaves out what password managers mark as private.

## What is different from Windows

- There are two halves: the program, and a small extension for GNOME Shell. On Ubuntu only GNOME Shell may put a bar above all windows, blur what is
  behind it and take the Super key. That is why you log out and in once.
- Explorer and task manager are programs of their own, `smooth-files` and `smooth-tasks`, so that the bar stays small.
- Where the original asks Windows, this one asks Ubuntu: systemd for services, the autostart folder for startup, the trash and bookmarks that
  Ubuntu's own file manager uses, too.
- There is no *Permanent mode*. It replaces a part of Windows that Ubuntu does not have.
- Workspaces, the overview and the tool for screenshots stay with GNOME, and so do swipes on the touchpad.
- The desktop itself stays with Ubuntu, with its icons and its menu.
- The settings of Ubuntu get the look of Smooth and keep all their pages. *Settings → Appearance* switches that off.
- *Share* gives files to Telegram, LocalSend, a mail, Bluetooth and programs of your own, because Ubuntu has no window for sharing like that of Windows.
- Not here yet: web pages shown as pages in the quick look, and a version for ARM64.
- The typeface is Selawik and the icons are Fluent UI System Icons, because those of Windows may not be given away.

## Who made it

**[Smooth Desktop](https://github.com/laroping/smooth-desktop)** is the original, by **[laroping](https://github.com/laroping)**, with
[AugustoOM](https://github.com/AugustoOM), [thexjacob](https://github.com/thexjacob), [vrobot-2](https://github.com/vrobot-2),
[r1verie](https://github.com/r1verie), [lukasz26671](https://github.com/lukasz26671), [PSYRJT](https://github.com/PSYRJT) and everybody who reported what was wrong. This project follows its version 1.0.13.

It is built on the work of others, and so is this:

| | |
|---|---|
| [Smooth](https://github.com/fursonek/smooth) by [fursonek](https://github.com/fursonek) and its contributors | the bar, Start and the panels |
| [WinRust](https://github.com/HuhDept/WinRust) by Lemxy | the explorer and the task manager that Smooth Desktop has |
| [Fluent UI System Icons](https://github.com/microsoft/fluentui-system-icons), [Fluent Emoji](https://github.com/microsoft/fluentui-emoji) and [Selawik](https://github.com/microsoft/Selawik) by Microsoft | icons, the signs of the weather, and typeface |
| [Open-Meteo](https://open-meteo.com) | the weather, CC BY 4.0 |

The version for Ubuntu is by [alesloa](https://github.com/alesloa). If you like the desktop, give [the original](https://github.com/laroping/smooth-desktop) a star.
If something is wrong on Ubuntu, [tell us here](https://github.com/alesloa/smooth-desktop-ubuntu/issues), not there.

## The code

| | |
|---|---|
| [`crates/shell`](crates/shell) | the program: bar, panels, settings, updates |
| [`crates/files`](crates/files), [`crates/fs`](crates/fs) | the explorer: its window, and what it does with files |
| [`crates/tasks`](crates/tasks) | the task manager |
| [`crates/kit`](crates/kit) | what the windows of both share: look, menus, dialogs |
| [`crates/core`](crates/core) | everything decided without asking the system; fully unit-tested |
| [`crates/platform`](crates/platform), [`crates/bridge`](crates/bridge) | what the bar asks of Ubuntu, and the line to the extension |
| [`crates/compose`](crates/compose), [`crates/motion`](crates/motion), [`crates/shapes`](crates/shapes) | glass and text, springs, colours |
| [`extension`](extension) | the half inside GNOME Shell |

[docs/DESIGN.md](docs/DESIGN.md) explains how it works and why. [CONTRIBUTING.md](CONTRIBUTING.md) says how to change it.

## Licence

Free software under the [GNU GPL, version 3](LICENSE), like the original. It is a changed version of Smooth Desktop, changed for Ubuntu since January 2027. The
explorer and the task manager follow those of WinRust, © 2026 Lemxy, MIT or Apache-2.0 ([licenses/winrust](licenses/winrust)). `motion`, `shapes` and
`compose` can be used in anything, under MIT or Apache 2.0.

An independent project, not affiliated with or endorsed by the makers of the original, Canonical, the GNOME Foundation or Microsoft. Ubuntu is a trademark of Canonical, GNOME
of the GNOME Foundation, and Windows of Microsoft.
