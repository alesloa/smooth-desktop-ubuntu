# How Smooth works

This is the map: what the parts are, which rules hold them together, and the reasons that cannot be read from the code.

## Rules

1. **The dock and the top bar can always be brought back.** Everything that touches them is written so that the program may die on the next line.
2. **Nothing runs when nothing happens.** The program sleeps in the main loop of GLib. There are no frames, no polling for things that can
   announce themselves, and what must be polled (processor load, for example) is polled only while it is on screen.
3. **What moves is moved by the compositor.** The program says where things should end up; the extension gets them there, inside
   GNOME Shell and at the refresh rate of the screen. A busy program does not make a movement stutter.
4. **What can be decided without asking the system is decided in `core`** and has tests.
5. **No guest code in other programs, but for one.** GNOME Shell runs the extension, which is the way GNOME has for this. It decides nothing, and
   undoes whatever it changed. Nothing is injected anywhere else, and no system file is changed.

## Two halves

On Wayland only the compositor may put things above every window, blur what is behind them, take the Super key, or know which windows are
open. So there is a program, which decides and paints, and an extension for GNOME Shell, which does what only a compositor can. They
talk over a socket. [PROTOCOL.md](PROTOCOL.md) says what they tell each other.

```
motion   springs; no dependencies            ┐
shapes   colours, palettes, rectangles       ├ MIT or Apache-2.0, usable on their own
compose  glass, text, small moving parts     ┘
core     settings, dates, search, parsers, which button belongs to which window
bridge   the line to the extension
platform windows, keys, sound, media, network, notifications, dock and top bar, tray
shell    state, views, input, and the loop that ties them together

kit      what the windows of the explorer and the task manager share: look, menus, dialogs, threads
fs       what a file manager does, without its window: folders, copying, undo, archives, search, thumbnails
files    the explorer: the window, and one module for each part of it
tasks    the task manager: what is measured, what can be done about it, and the window

extension  the other half, in JavaScript: a file for each thing it does
```

The bar paints by itself, because it has to be above all windows and blur what is behind it. The explorer and the task manager are ordinary windows. They use
GTK 4 with a look of their own, and are programs of their own, so that the bar loads none of it.

`compose` knows nothing about the shell, `platform` draws nothing, and `core` asks the system nothing.

The names of the original are kept wherever a thing is the same: a “window” of Smooth is a part of the stage of GNOME Shell and no window at all,
and visuals and brushes are called what Windows calls them. That way a change to the original can still be brought over.

## One screen

Each monitor has a pair of windows covering all of it. Both are actors in the extension, not windows in the eyes of GNOME:

- the **showing** window holds the tree of visuals and lets every click through;
- the **input** window has no looks and takes the pointer only over the islands and panels, so clicks elsewhere reach whatever is below.

One pair per screen, however many islands there are, is what makes a pill able to grow into a panel without any window being
resized. With *Floating panels* enabled, the same pair draws the panel separately and leaves the islands in place.
Neither window ever takes part in Alt+Tab, the overview or “show desktop”.

Above the painted content come live window pictures from the compositor (`compose/thumbs.rs`).

## Glass

A `Glass` is a backdrop, a tint, a rim, a shadow and content. All of them are tied by expressions to **five numbers in one property
set**: x, y, width, height, corner radius. The springs run on those numbers. The parts cannot drift apart while the shape
changes, because none of them has a size of its own.

Three backdrops: *live* (blurred windows behind, by an effect in the extension), *wallpaper* (a blurred picture painted once, the
cheapest that still looks like glass) and *solid* (also used when Ubuntu is told to show high contrast).

A menu opens over panels, whose text would shine through. So it has a second blur between backdrop and tint that takes care of
those (`Glass::over`).

## Movement

`motion` describes springs by angular frequency and damping, and keeps an exact model of each one that runs. When a movement is
interrupted, the model supplies the position and the velocity at that moment and the next spring starts from there. This avoids asking
the extension, whose answer would be a frame old.

Springs go over the line with the numbers Windows has for them. What is called `Period` there is `1/ω`, not the time of one oscillation.

Three things move on layers of their own, so that they never have to know about each other:

- An island sits in a *carrier* (`compose/play.rs`) that takes it over the edge of the screen and back. All islands set out from the pointer: the delay grows
  with the distance to it, and what is close starts smaller and is damped less, so it swings further. That is why the bar looks fullest where the
  pointer is. A carrier that is called back halfway turns around where it is.
- An app icon is two visuals. The outer one glides along the bar and grows under the pointer, by an expression; the inner one is squashed by a click
  and hops.
- The highlight of a button is squeezed, and a round light clipped to the button spreads from the click. It is thrown away afterwards.

To put a moving value somewhere *at once*, start an animation of a millisecond (`glass::put`). It surely takes the place of the one before. On Windows,
stopping the old one and setting the value was wrong now and then, and the code is still the same.
A spring from a value to the same value is not started at all.

If Ubuntu is set to show no animations, values jump and only short fades remain.

## Painting

A view is a function `fn(&mut Ui)`. It draws itself and, in the same pass, records what it is made of: clickable spots with their action and
accessible name, and things that must move (progress, wave, caret, running text). The record is then used for hit
testing, keyboard focus, hover frames and screen readers. There is no tree of widgets that could disagree with the picture.

The settings are a panel of the bar like the others, because they show what the bar knows at that moment. They look like the explorer and the task manager,
which are windows of GTK: title bar, side pane, cards, switches, menus. So that the two cannot drift apart, both take their colours from one place, `Pal` in
`shapes/color.rs`. `Ui::of` gives a view those colours when it belongs to the settings, and glass whose tint lets nothing through does without a blur.

Ubuntu has settings of its own, for Wi-Fi, screens, users and all the rest. `dress.rs` gives them the same look and leaves them what they are. GLib reads
files of ours in the place of the ones inside that program if `G_RESOURCE_OVERLAYS` says so: a style, and two layouts, which are made from those in the
installed version. A script called `gnome-control-center` in the folder for programs of the user sets the variable, and a service of the user lets the
desktop start that script. After an update of Ubuntu only the style is used, until the layouts have been made again. The colours are in
`res/settings/style.css`, and have to be those of `Pal`. Take the files away, and it is as it was.

Everything that changes has a topic (a bit). A message sets bits, and a surface repaints if it cares about one of them. Long lists are
painted in strips, only near what is visible.

Cairo draws and Pango sets the text, on the processor and into main memory: the pictures are small and rarely change. The pixels go over the
line, and the extension makes textures of them. The blur, the springs and the blending are done by the compositor on the graphics card.

Three typefaces come with the program, because those of Windows may not be given away: Selawik for text, which has the widths of Segoe UI, so everything
fits as it does in the original, and Fluent UI System Icons for the signs. Only this process can see them, but for Selawik, which the dressed settings of
Ubuntu need in the folder for fonts of the user. The eight signs of the
weather are from Fluent Emoji, which is what Windows shows. Letters that Selawik does not have come from Noto, made as large as those of Segoe UI.
The figure 1 is Selawik's own with a foot added, because the one of Segoe UI Variable has one; it is in small fonts of its own, under Selawik's licence.

Icons of apps come from the icon theme of the desktop, by the name in the app's desktop file.

## The loop

```
wait → what the extension reports is written into a queue → events and messages
from threads change the state and set topics → repaint what cares → send what
has changed in one piece → tell screen readers → wait
```

Whoever hears an event only writes down what happened. Nothing re-enters the program halfway through a change, which is what makes one
mutable `App` possible without locks.

Four things to know before changing it:

- what `bridge::on` calls runs on the thread of the line and must never `bridge::call`: it would wait for itself;
- a thread that wants signals from D-Bus or GSettings needs a main loop of its own;
- nothing in the extension may wait or read a file while others wait for it, because the whole desktop stands still for as long;
- do not touch the scene in a tick that changes nothing, because every touch makes the compositor draw a frame.

Slow work (files, network, icons, sound, media) lives on other threads and answers with messages.

## Keys

The program says which keys it wants, and the extension takes them (`extension/keys.js`). Mutter, the compositor in GNOME Shell, looks a key up in a table
of its own before any program sees it. What nobody has in there is added. What somebody has, be it GNOME or another extension, stays there: Mutter asks before it
carries a binding out, and the extension says no and takes the key itself. So no setting is written, nothing of theirs is taken down, and
when the program leaves, everything is as it was.

Super on its own is Mutter's `overlay-key`. While Smooth wants it, the others who listen to that are kept from hearing it. In the overview, where nothing of
Smooth's is to be seen, all of it is GNOME's.

A key is meant by what it types: a digit even where digits need Shift, and with letters of another script the Latin one in the same place.

Not everything that changes the volume is a key. When GNOME shows its bubble and the volume changes at the same moment, the bubble is hidden and the pill
speaks instead (`core/bubble.rs`). One without the other is somebody else's business: a program that sets the volume by itself, or the
brightness, which has the same bubble.

## Handing on the keyboard

Start needs the keyboard, so nothing else has it when something is launched from there. GNOME Shell starts the app itself (`extension/apps.js`), so that it may
come to the front. A browser that is running already may not: it only asks for attention, and its new window would lie there without the keyboard.
So whoever starts something says so (`App::expect`), and the first window that is new, or that asks for attention within five seconds, is brought to the
front by us. If the keyboard has moved on in the meantime, nothing happens. If no window comes, the keyboard goes back to where it was before Start.

An Enter that chose something is still down at that moment, and programs for X11 would hear it as one of theirs. So the keyboard only goes over once
it is up.

## What was copied

`core/stash.rs` keeps the list, `shell/clips.rs` does everything with it. Pictures are saved the way they were copied, each in a folder
of its own, so that the file can have a name that says something wherever it is dragged to. The folder is named after the
picture, so the same one is never there twice. There is room for 60 pictures and 150 other things; what is kept for good does not count.

Wayland shows the clipboard only to the program that has the keyboard, so the extension reads and writes it (`extension/clipboard.js`). What a password manager
marks as secret is never asked for. The middle mouse button has a clipboard of its own, which stays out of this.

Pasting is a short wait rather than an action. The thing goes on the clipboard, the window from before gets the keyboard back, and Ctrl+V is only
pressed once that window has had it for a moment and *every key is up*. An Enter still held down would repeat in the other window, and in a chat that
sends the message. A terminal gets Ctrl+Shift+V. If the window does not come, it stays with copying, and the pill says so.

A picture counts as a screenshot if it comes from a program that takes them, or right after the keys for one. It then flies from
the pointer to its place in the pill.

What is dragged goes from one Wayland program to another, and the bar is drawn inside GNOME Shell and is none. So for as long as something is dragged there
are real windows of ours without any looks: one over each screen that takes things, or one that a drag of our own begins in (`shell/drop.rs`,
`extension/drag.js`). They live on a thread of their own. Only copying is offered, so no program can take the file out of the list.
The picture on the pointer is ours. It leans back from the way it goes, and a screenshot that nobody took flies back into the pill.

## Dock and top bar

1. The extension moves both far above the screens and gives their space back to the windows (`extension/taskbar.js`). They stay switched on and go on working, so
   nothing has to be built again when they return, and GNOME's own menus still open for the keys Smooth leaves alone.
2. The extension keeps in memory how each of them was. When the line to the program ends, for whatever reason, it puts them back, together
   with the keys and everything else it changed. No setting is written, so there is nothing to repair after a crash of the whole session.
3. The dock builds itself anew when a screen comes or one of its settings changes. The new one is put away again.
4. The guard process waits for the main one to end and starts it again after a crash, unless it had run for less than a minute or somebody ended it on
   purpose. It is started by an intermediate process that ends at once, so it does not belong to the main one and ending that
   with everything it has started does not reach it.

The bar reserves its strip with an actor nobody sees, which GNOME keeps maximised windows off. A bar that hides by itself reserves nothing.

A trial (`--try`) hides nothing and takes no keys. The extension sees to that itself, whatever the program asks for.

## Hiding

What a screen shows of the bar is one of four things (`Side` in `shell/overlay.rs`): all of it, only the pill, only a panel in the middle
of the screen, or nothing. A pure function decides, from whether the bar is unwanted there (a full-screen window, the setting, a window that
reaches it), whether the pointer called it back, whether something of it is open, and whether the pill has something to say.

- The islands are one row in the middle of the screen. A pill that comes out alone takes the middle itself, and slides to its place in the row
  if the rest of the bar follows.
- With nothing to show, the window is hidden too, so the system can hand the screen to a video or a game directly.
- The input window keeps a thread of two pixels along the edge. Touching it lights up the place at once, and 30 ms later the bar comes out
  from there. It leaves once the pointer is 80 units away.
- What is full screen has the edge to itself, without the thread. A video has buttons down there, and in many games the pointer wanders about
  unseen while the mouse turns the view.
- The space between an island and the edge belongs to the island. The pointer that called the bar is right there, so it already points at something,
  and the edge is easy to hit.
- To notice windows that come close, Smooth listens to the end of every move. On the way it hears of a dragged window only if it asked to, and at
  most every 30 ms.

## Moving windows

A preview dragged out of the bar becomes a card of its own (`Overlay::haul`). It follows the pointer without a spring, on every
screen it touches, so between two screens each shows its part. The outline is where the window will go; no outline means that
letting go changes nothing: over the bar, over the place the preview came from, or on the same screen for a maximised window.

`wins::landing` works that out from the window as it is now, and `wins::move_to` does it. An ordinary window keeps its size,
corrected for the scale of the other screen, and its shadow does not count. A maximised one goes to the other screen as it is.
Nobody waits for the program whose window it is, so one that hangs cannot take the bar with it.

The live picture is moved, not registered again, or it would blink with every step of the mouse.

## Notification-area icons

On Ubuntu these are objects on the session bus (StatusNotifierItem), and one program, the watcher, keeps the list of them. Mostly that is the extension
`ubuntu-appindicators`, whose list we read. When nobody is the watcher, we are, until somebody else wants to be. So the icons are in the top bar again without
a gap when Smooth ends.

A menu comes over the bus as well, as a description that Smooth draws itself. Programs made with Ubuntu's own library have a middle click of their own and turn the
wheel the other way; `platform/tray.rs` knows them by where they keep the icon.

## Limits and agents

Plan limits are read, never asked for. `core/usage.rs` turns each source into the same accounts: the files T3 Code refreshes in
`~/.t3/caches` (only the limits; the rest of those files is left alone), the sessions Codex writes down, what Claude Code hands to its status
line, the history the Claude app keeps of its percentages (without when they start over; that is taken from another reading if one knows), and files or addresses in a format of our own. The same account from two sources is one account, with the newer numbers. An
account T3 Code has not refreshed for a day longer than the others is a leftover and is not shown. Numbers, bars and rings say what is left, unless the settings ask for what is used.

The agents of T3 Code come from its database, `userdata/statev2.sqlite`. It is opened read-only and only for the length of one query (3 ms on a
database of 1.2 GB), because T3 Code replaces the file when it tidies up, and only after its write-ahead log has changed. The query asks for
titles and states, never for messages. The SQLite is the one that comes with Ubuntu. `core/agents.rs` decides what they mean, by the rules T3 Code applies itself. A database this does not
understand is the same as none.

## Notifications

GNOME gathers them in its message tray, whoever sent them. The extension passes on a copy of that list whenever something in it changes, and says which are
new (`extension/notify.js`). GNOME keeps them, so nothing is lost when Smooth ends. While the pill shows them, GNOME does everything as always, sounds
included, only without a banner. Whoever switches them off in the pill gets the banners back.

Only the sender knows where a click on one leads, so GNOME is asked to do what a click on the banner would. A picture that comes with a
notification is written to a file for as long as the notification is there. One without a picture shows the icon of the app.

## Uninstalling

Whoever brought an app takes it away again (`core/removal.rs`): `apt`, snap, flatpak or Steam. The desktop file of the app says which, and for `apt` the
package that file belongs to. An app that is only an entry in the user's own list goes to the trash.

What the system needs to run stays: the packages `apt` calls essential or important, the desktop, and everything these need. In doubt
nothing goes.

Smooth asks first, and names what will be removed, if that is known by another name than what was clicked. The system then asks for the password itself. An
app counts as gone when its entry is, and only then do its pins go.

## Updating

`shell/update.rs` does it, `core/release.rs` reads what GitHub says. Smooth looks for a new version 40 seconds after it starts and every six hours, and tells about each
version once. It never installs anything by itself.

A release counts if it is neither a draft nor a preview, its number is higher, and it has all three programs, `smooth-x86_64-linux`, `smooth-files-x86_64-linux`
and `smooth-tasks-x86_64-linux`, in the repository named in `core/release.rs`, each with a SHA-256 sum. The sum is the one GitHub works out for every uploaded file, and nothing is run before it matches. It guards against a broken download, not
against somebody who can publish releases here; that would take a signature.

A running program cannot be overwritten, but it can be renamed. So:

1. The downloads go next to the programs as `smooth.new`, `smooth-files.new` and `smooth-tasks.new`. The first has to answer
   `--version` with `Smooth x.y.z`, the version it was announced as, and the others have to start. A file for another processor fails here, while nothing
   has changed yet.
2. Each program is renamed to `….old`, and the new one takes its name. The bar is the first. If the computer goes off in between, the next start sees
   how far it got and finishes it or takes it back (`repair`).
3. `smooth.old --handover` waits for the running copy to end, starts the new one and watches it for 20 seconds. If it ends badly or has no
   windows by then, the names are changed back, the old version starts, and says what happened.
4. The new copy deletes the old ones once that is over.

The extension is inside the program and is written out with it. GNOME Shell keeps the one it has loaded until the next login. Each knows a sum of
its files, so the program notices when it talks to an older one, and asks the user to log out and in again.

So two things have to stay as they are, because older versions rely on them: the names of the files in a release, and the answer to `--version`.

GitHub answers “not found” for a repository that is not public. In that case Smooth asks `gh`, GitHub's own command line tool, if it is installed;
it signs in by itself, and Smooth never sees a token.

## Files

In `~/.local/share/smooth` (or the folder in `SMOOTH_HOME`):

| | |
|---|---|
| `config.toml` | settings; a wrong value falls back alone, an unreadable file is kept as `config.broken.toml` |
| `todos.json`, `events.json`, `stash.json`, `screen.json` | your data |
| `stash` | the pictures that were copied |
| `timer.json` | there only during an update: the timer that was running |
| `update.json` | which version ran last, and which one you have been told about |
| `claude.json`, `claude-line.txt` | the last plan limits Claude Code reported, and the status line it had before Smooth |
| `before.json` | what opened folders before Smooth |
| `files.toml`, `files-….toml` | the explorer: its settings, tabs, side pane, and how each folder is shown |
| `tasks.toml`, `tasks-….toml`, `history` | the task manager: its settings, tables and rules, and the app history, a file for each day |
| `window-….toml` | how large the windows of both were |
| `crash.txt` | the last panic, if there was one; it is not sent anywhere |

Every file is written next to the old one and then swapped in, so a power cut leaves either the old or the new version.

What `--install` writes elsewhere, and `--uninstall` takes away again:

| | |
|---|---|
| `~/.local/bin/smooth`, `smooth-files`, `smooth-tasks` | the programs |
| `~/.local/share/gnome-shell/extensions/smooth@alesloa.github.io` | the extension |
| `~/.local/share/applications`, `~/.local/share/icons/hicolor` | their entries in the list of apps, and their icons |
| `~/.config/autostart/smooth.desktop` | starting with Ubuntu |

Two more are changed while Smooth runs and opens folders, and put back when it ends: the line for folders in `~/.config/mimeapps.list`, and
`~/.local/share/dbus-1/services/org.freedesktop.FileManager1.service`.

## Trying things

- `dev/headless.sh start <name>` starts a GNOME desktop without a screen, with the extension of this tree in it. It has a bus, settings and a home folder of
  its own, so nothing that happens there reaches yours. `run` starts something inside, `shot` takes a picture of it, `eval` asks GNOME Shell something.
- `smooth --try` starts beside the dock and the top bar and takes no keys.
- `smooth --render <view> out.png [light] [pl|ru] [scale=1.5] [wall=picture.jpg]` paints one view with made-up data and no window: `bar`, `home`,
  `month`, `notes`, `start`, `search`, `clips`, `clips-pictures`, `shot`, `quick`, `wifi`, `sound`, `weather`, `switcher`, `settings-look`, `widget-ai`, `pill-timer`, `update`, `updating`…
- `smooth --render layers <folder> <view>…` takes views apart: the content without the glass, icons on their own, and `layers.json` with where it all goes.
  Views can have a value there, such as `pill-volume:0.4` or `search:timer 10`. Pictures and the film are put together from these.
- `SMOOTH_HOME` is the data folder. Two copies with different folders can run at once.
- `SMOOTH_SOCKET` is the way to the extension, if it is not the usual one.
- `SMOOTH_SCREEN=1` uses that monitor only, counted from 0; `1,2` uses both. `SMOOTH_TEST=1` is for automatic checks: the program takes neither the focus nor the clipboard.
- `cargo run -p smooth-platform --example probe -- <part>` prints what the platform layer sees.

## Left out on purpose

- An assistant to chat with: it needs keys, a renderer for answers, and a good reason to be in a shell.
- Updates that install themselves: a shell should not restart in the middle of something.
- Replacing the overview and the workspaces: the original leaves Win+Tab and virtual desktops to Windows, so these stay with GNOME.
