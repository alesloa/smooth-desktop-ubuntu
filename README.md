<p align="center"><img src="docs/images/banner.webp" width="100%" alt="The bar over three wallpapers: its glass takes their colours while the pill shows music, a message and the volume"></p>
<h1 align="center">Smooth</h1>
<p align="center">A shell for Ubuntu: a floating bar of glass islands, and one pill that grows into whatever you need.</p>
<p align="center"><a href="#getting-it">Getting it</a> · <a href="#what-is-different-from-windows">What is different from Windows</a> · <a href="CHANGELOG.md">What is new</a></p>

![Dark theme: quick settings, home panel and Start above the bar](docs/images/dark.jpg)

Smooth takes the place of the dock, the top bar, the list of apps, Alt+Tab and the quick settings. It is a native program
written in Rust and a small extension for GNOME Shell, and is drawn by the compositor that GNOME itself uses. No browser engine,
no background service, no account.

This is [Smooth for Windows 11](https://github.com/fursonek/smooth) by [fursonek](https://github.com/fursonek) and its contributors,
brought to Ubuntu. The idea, the looks and most of the code are theirs. The pictures on this page were made with the original.

> **State: 0.6 for Ubuntu, early.** It is careful with your dock and top bar, but it is young, so expect
> rough edges. `smooth --try` starts it next to the normal ones and changes nothing.

## What it does

**The bar** has one island per thing: apps, date and weather, memory, processor, disks, network, AI plan limits, GitHub
activity, screen time, wallpaper. Drag islands and apps to reorder them. Icons grow under the pointer, windows show live
previews that can be dragged to where the window should go, a program that wants you turns amber. It appears on every
screen, at the bottom or at the top, and always in the middle, whatever is on it. It can hide by itself, always or only
while a window reaches it: touch the edge of the screen and it comes out from under the pointer, spreading to both
sides.

Hover over a player on the bar to play, pause or skip tracks from its window preview. Smooth shows the controls the
player offers to the desktop when it can match the app to a single player. Turn off *Settings → Home panel → Music*
to hide these controls.

**It answers to the touch.** Icons give way when pressed and hop when they open something, until its window is there. Buttons
light up from the point of the click, islands rise to meet the pointer. There is a calm style without the bounces, and
three speeds.

**The pill** in the middle shows what matters now: the music with a live sound wave, a running timer, the next event, a
notification, a volume change, a microphone or camera in use, a login code to copy. Click it and it becomes the home panel:

- player with seeking, timer and focus mode;
- stash: the last things you copied, and files you dropped on the pill, ready to be dragged out again into any program;
- to-do list, notifications, calendar. “Dentist at 3 pm tomorrow” is enough to add an event.

**What you copied** opens with <kbd>Super</kbd>+<kbd>V</kbd>: texts, links, colours, files, and pictures you can actually see.
Type to search, arrows to choose, and <kbd>Enter</kbd> puts it right where you were typing. What you use often can be kept for good.

**A screenshot** flies into the pill and waits there for a few seconds. Drag it straight into a chat or a folder, or point at it for a
closer look and draw on it. If you do nothing, it goes away by itself, and is in the list if you need it later.

![The clipboard list and a screenshot in the pill](docs/images/clipboard.jpg)

**Start and search** open with the Super key: apps, Steam games, settings, files, sums, a few words with a meaning
of their own (`timer 10`, `yt lo-fi`, `gh rust`), and the web. A right click on an app pins it, runs it as administrator, shows where
its file is, or uninstalls it.

**Alt+Tab** shows live windows. Type to filter, press a number to jump, Delete to close.

**AI plan limits** of all your accounts are one small mark on the bar, a ring for each that empties as the plan is used,
quiet until little is left. A click shows how much of every limit is left, when it starts over, and whether it will last at
this pace. The numbers come from what other programs keep on your computer: [T3 Code](https://github.com/pingdotgg/t3code)
(every account you use in it), the Claude app, Claude Code, Codex, or [any file or address of your own](#limits-from-anywhere).

**Agents.** If you let several of them work in T3 Code, the pill can tell you when one is done, has a question or needs your
permission, and a click opens that thread. Off until you switch it on under *Notifications*.

**Quick settings** hold Wi-Fi, Bluetooth, sound output, a volume for every app, brightness (external monitors too), power
mode, colour picker, night light, and the icons other programs keep in the notification area.

![Light theme: weather, home panel and Start](docs/images/light.jpg)

Colours follow the wallpaper. There is a dark and a light theme, keyboard control everywhere, names and values for screen readers,
and no movement when Ubuntu is told to show no animations.

**Languages:** English, Čeština, Deutsch, Español, Français, Italiano, Magyar, Polski, Português, Tiếng Việt, Türkçe, Русский, 日本語,
简体中文, 繁體中文 and 한국어. Smooth follows the language of Ubuntu, or the one you choose under *Settings → General*. A better word
or another language is [a small change](CONTRIBUTING.md#languages).

| Keys | |
|---|---|
| <kbd>Super</kbd> or <kbd>Ctrl</kbd>+<kbd>Esc</kbd> | Start and search |
| <kbd>Super</kbd>+<kbd>1</kbd>…<kbd>9</kbd> | that app on the bar; with <kbd>Shift</kbd> a new window |
| <kbd>Super</kbd>+<kbd>A</kbd> | quick settings |
| <kbd>Super</kbd>+<kbd>N</kbd> | notifications in the home panel |
| <kbd>Super</kbd>+<kbd>Ctrl</kbd>+<kbd>V</kbd> | volume of each app, and where the sound goes |
| <kbd>Super</kbd>+<kbd>B</kbd> | focus the first notification-area icon in quick settings. Use the arrows to choose one and <kbd>Shift</kbd>+<kbd>F10</kbd> or the Menu key to open its menu |
| <kbd>Super</kbd>+<kbd>V</kbd> | what you copied; <kbd>Ctrl</kbd>+<kbd>Enter</kbd> copies it without pasting, <kbd>Ctrl</kbd>+<kbd>P</kbd> keeps it, <kbd>Ctrl</kbd>+<kbd>Tab</kbd> shows only pictures, texts or files |
| <kbd>Alt</kbd>+<kbd>Tab</kbd> | windows |
| middle click on an app | new window by default. Turn on *Settings → Bar → Apps → Middle-click to close an app* to close all its windows instead |
| drag a window's preview | move the window there, also to another screen; <kbd>Esc</kbd> puts it back |
| right click | menu; <kbd>Shift</kbd>+right click on a notification-area icon to pin it, unpin it or end its program |

Each of these can be handed back to GNOME in the settings.

Turn on *Settings → Bar → Floating panels* to open Start, search, quick settings and other panels above the bar without moving its icons.
If the bar is at the top, panels open below it. Turn the switch off to let the islands expand again.

To show the bar on the main monitor alone, turn off *Settings → Bar → On every screen*. With a bar on every screen, *Open apps* below it chooses
whether each shows all open apps or only those with a window on that screen.

Turn on *Settings → Bar → Islands → Show desktop* for a button in the corner that works like <kbd>Super</kbd>+<kbd>D</kbd>.
Click it to show the desktop and click again to bring your windows back. Drag it along the bar to move it.

To keep a notification-area icon on the bar, open quick settings and choose *Pin icons* beside *In the background*.
You can also use *Settings → Bar → Tray icons*. Pinned icons appear together while their apps are running.
Drag the group to move it. When space runs out, select the count to see the rest in quick settings.

## Your dock and top bar always come back

Replacing a part of the system is only acceptable if it can never leave you without one.

- The dock and the top bar are only moved out of sight, and go on working there. No setting of theirs is changed.
- The extension puts them back as soon as it no longer hears from the program: when Smooth quits, crashes or is killed. The keys go back
  to GNOME at the same moment.
- A second, tiny process waits for the first. After a crash it starts Smooth again, unless it had been running for less than a minute.
- No system file is touched and no administrator rights are needed. One part does run inside another program: the extension, in
  GNOME Shell. It hides nothing and takes no keys while Smooth is not running.

To get the old ones back yourself: `smooth --quit`. They stay until you start Smooth again; it no longer starts with Ubuntu once you turn off
*Settings → General → Start with Ubuntu*. If all else fails, switch off the extension:
`gnome-extensions disable smooth@alesloa.github.io`.

## Getting it

Smooth needs Ubuntu with GNOME 50 on x64, such as Ubuntu 26.04. There is no file to download yet, so build it. Get
[Rust](https://rustup.rs) 1.90 or newer and these packages:

```sh
sudo apt install build-essential pkg-config libcairo2-dev libpango1.0-dev libpulse-dev libsqlite3-dev libgdk-pixbuf-2.0-dev
cargo build --release
target/release/smooth --install
```

Then **log out and in once**. GNOME looks for new extensions only when you log in; after that, Smooth starts by itself.

```
smooth                  start it, or open its settings if it is running
smooth --try            beside the dock and the top bar, no keys taken
smooth --quit           end it
smooth --uninstall      remove it, with everything it added elsewhere
```

`--try` needs the extension too, so install first, log in again, `--quit`, and then try.

It is all in your home folder: the program in `~/.local/bin`, the extension in `~/.local/share/gnome-shell/extensions`, an entry in the list
of apps and one that starts Smooth when you log in. Settings, to-dos and the rest live in `~/.local/share/smooth`; `config.toml` can be edited
by hand. They are only deleted if you say so.

**Updates** come from inside, once there are releases for Ubuntu. When there is a new version, the pill says so; a click shows what is new, and
*Update now* brings it. If the new version does not start, the old one takes its place again. Nothing is installed without that click,
and *Settings → About* has a switch to stop looking. If the extension has changed too, Smooth asks you to log out and in again.

## What it costs

Release build, Ryzen 9 8945HS, Ubuntu 26.04, GNOME 50, December 2026. Measured in a hidden desktop (`dev/headless.sh`) on a
quiet computer:

| | |
|---|---|
| Program file | 7.2 MB, with the extension and the icons in it |
| From starting it to seeing the bar | 76–88 ms |
| Private memory, one 1080p screen | 14–18 MB; 21 MB after Start has shown its apps |
| Private memory, three screens | 16 MB |
| What GNOME Shell needs more, as it draws everything | 1–10 MB; up to 15 MB after Start has shown its apps; about 25 MB of graphics memory |
| Processor while nothing is touched | 0.1–0.2 % of one core (of sixteen), and 0.4–0.5 % for GNOME Shell, with the memory, processor and disk islands on |
| The guard process | 2 MB |

The interface sleeps between events, and the compositor moves things at the refresh rate of the screen without it. Processor
time at rest comes from reading the load for the islands every two seconds, and from the sound wave while music plays.

## Privacy

There is no telemetry and no account. One thing is on from the start, and can be switched off under *Settings → About*: a few times a
day Smooth asks GitHub whether there is a new version. GitHub sees what it sees of every visitor, an address and the name of the program. Everything
else talks to the network only once you switch it on:

| | |
|---|---|
| New versions | nothing about you or your computer, to [GitHub](https://github.com/fursonek/smooth/releases) |
| Weather | what you type to find your town, then its coordinates, to [Open-Meteo](https://open-meteo.com) |
| GitHub activity | your public contributions page, once you enter a user name |
| Calendars | the `.ics` addresses you add |
| AI plan limits | the `https://` addresses you add, if any |

Login codes are found by looking at notifications on your computer, stay there, and are never written to the disk unless you
pin one. The clipboard list, pictures included, is a folder on your computer and nothing else. It can be switched off, and
leaves out what password managers mark as private. AI plan limits come from files T3 Code, the Claude app and Codex keep on
your computer and from the status line of Claude Code, which you can connect and disconnect in the settings; Smooth never
signs in anywhere for them.

## Limits from anywhere

*Settings → AI limits → Something else* takes the path of a JSON file or an `https://` address. Whatever can write this
can put a limit on the bar:

```json
{
  "name": "Budget",
  "windows": [{ "label": "Tokens", "used": 40, "of": 200, "resets_at": "2027-02-01", "minutes": 43200 }]
}
```

`used` is a percentage unless there is an `of`. `resets_at` is a date or Unix seconds, `minutes` is how long the limit runs; both
may be left out. For several accounts, give a list of these, or `{"accounts": [...]}`. The file is read again every few minutes.

## What is different from Windows

It should look and work like the original. What does not:

- There are two halves, the program and the extension, because on Ubuntu only GNOME Shell may put a bar above all windows, blur what
  is behind it and take the Super key. That is why you log out and in once.
- The top bar goes together with the dock. What was in it is in quick settings, the home panel and the pill.
- Super is the key that the original calls Win. Super+V and others already mean something in GNOME; while Smooth runs, it answers them, and
  afterwards GNOME does again. In the overview all keys belong to GNOME.
- What the original asks Windows for, it asks Ubuntu for: dark or light, high contrast, animations, the 12- or 24-hour clock.
- Files are found through the index GNOME keeps. If there is none, Smooth looks through your home folder for a moment.
- Apps are removed by whoever brought them: `apt`, snap, flatpak or Steam. What the desktop itself needs cannot be removed.
- Icons in the background are those of programs that speak StatusNotifierItem, as on Ubuntu's own top bar.
- The colour picker is GNOME's own.
- Drawing on a screenshot needs a program that can. `sudo apt install drawing` brings a small one; without any, the picture opens in the viewer.
- The typeface is Selawik and the icons are Fluent UI System Icons, because those of Windows may not be given away.

## Known limits

- Workspaces and the overview stay with GNOME.
- A program you have allowed to take the shortcuts, such as a virtual machine, gets the keys instead of Smooth.
- GNOME 50 only. Another version of GNOME needs a new version of the extension.
- Tried only a little: full screen, with ordinary windows but no real game, and input methods, of which only Cangjie 5.
- Not tried at all: touch screens, ARM64.

## The code

| | |
|---|---|
| [`crates/motion`](crates/motion) | springs that can be interrupted at any moment |
| [`crates/shapes`](crates/shapes) | colours, palettes from a wallpaper, rectangles |
| [`crates/compose`](crates/compose) | glass, shadows, text and springs |
| [`crates/core`](crates/core) | everything decided without asking the system; fully unit-tested |
| [`crates/platform`](crates/platform) | windows, sound, media, notifications, network, dock and top bar |
| [`crates/bridge`](crates/bridge) | the line to the extension |
| [`crates/shell`](crates/shell) | the program |
| [`extension`](extension) | the half inside GNOME Shell: shows the picture, moves and blurs it, passes on the pointer and the keys |

The program decides and paints; the extension does what only a compositor can, and decides nothing.
[docs/DESIGN.md](docs/DESIGN.md) explains how it works and why, and [docs/PROTOCOL.md](docs/PROTOCOL.md) how the two halves talk.
[CONTRIBUTING.md](CONTRIBUTING.md) says how to change it. The film and the banner above are code too, and still made on Windows:
see [`film`](film).

## Licence

Smooth was made by [fursonek](https://github.com/fursonek/smooth) and its contributors. The original and this version are free software
under the [GNU GPL, version 3](LICENSE). `motion`, `shapes` and `compose` can be used in anything, under
MIT or Apache 2.0. Weather data by [Open-Meteo](https://open-meteo.com), CC BY 4.0.

Smooth is an independent project, not affiliated with or endorsed by Canonical, the GNOME Foundation or Microsoft. Ubuntu is a trademark of
Canonical, GNOME of the GNOME Foundation, and Windows of Microsoft.
