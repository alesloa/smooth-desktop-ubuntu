# The line between Smooth and GNOME Shell

On Wayland only the compositor may put things above every window, blur what is behind them, take the Super key,
or know which windows are open. So Smooth is two halves:

- **The program** (`crates/`) decides and paints: state, views, layout, text, icons, every setting.
- **The extension** (`extension/`) lives inside GNOME Shell and does what only a compositor can: it shows the scene
  and moves it, blurs, passes on the pointer and the keys, and manages windows. It decides nothing.

They talk over a socket, `$XDG_RUNTIME_DIR/smooth/host.sock` (`~/.cache/smooth/host.sock` without that
folder, `SMOOTH_SOCKET` for tests). The extension listens, one program at a time.

**When the line ends, for whatever reason, the extension puts everything back as it was**: the dock, the top bar,
the keys, the banners. This is what replaces trust in a program that may crash.

## Frames

`u32` little endian: the length of what follows. `u8`: the kind. Then the body.

| kind | body |
|------|------|
| 0 | JSON, UTF-8 |
| 1 | pixels: `u32` surface, `u32` width, `u32` height, then premultiplied BGRA without padding |

JSON is one of

- `{"id": 7, "m": "wins.list", "p": …}`: a question. Without `id` nobody waits for an answer.
- `{"id": 7, "ok": …}` or `{"id": 7, "err": "why"}`: the answer.
- `{"ev": "wins.changed", "p": …}`: the extension reports something.

Frames are handled in the order they were sent, pixels included. The first question is `hello` with
`{"home": "<data folder>", "trial": true|false}`; a trial hides nothing and takes no keys. The answer is
`{"version": 1, "fingerprint": "…"}`: the language of the line, and which files of the extension GNOME is running. The
program writes that sum into `metadata.json` when it installs them; without one the extension comes from its source.
GNOME loads other files only after the next login, so the program asks for that when the sum is not its own.

In Rust: `bridge::call` waits (two seconds at most), `bridge::tell` does not, `bridge::on("wins.", f)` hears events
by the beginning of their name, on the thread of the line, which must never `call`. In JavaScript: a part exports
`make(host)` and returns `{methods, greeted, gone, destroy}`.

What the extension reads is never trusted, because a mistake in there would take every open program with it. A frame is at
most 256 MB. A message that makes no sense gets an error, or a line in the log if nobody waits for the answer, and changes
nothing; pixels that do not fit their size, more than 256 MB of them waiting for a batch, a length that cannot be, and 32 MB of
answers and events that the program does not read end the line. Numbers that are not finite are ignored.

## Places and numbers

- **Points and boxes are pixels of the desktop as Smooth counts them**, never the logical units of GNOME. Only
  `extension/space.js` converts.
- **A screen** is the number `desk.monitors` gives it. It stays the same for the same connector.
- **A window of another program** is the number `extension/windows.js` gives it. It is never used again.
- **A window of Smooth's own** is a number the program chose, starting at 1, in `win.open`.
- **A key** is the number Windows has for it, see `crates/platform/src/vk.rs`. The extension sends keysyms; the
  program converts.

## Windows of Smooth's own (`input.js`, `win.rs`)

`win.open {id, kind, x, y, w, h}` makes one. `kind` is `"show"`, which is only looked at, or `"input"`, which has no
looks and takes the pointer in its region. `host.windows.get(id)` is `{page, kind}`: `page` is an actor whose children
are placed in pixels from the corner of the window; the scene hangs its root in there.
`host.focused` is the number of the one that has the keys, or 0.

| method | |
|--------|-|
| `win.place {id, x, y, w, h}`, `win.visible {id, on}`, `win.raise id`, `win.destroy id` | |
| `win.region {id, boxes}` | where it takes the pointer: `[left, top, right, bottom, radius]` from its corner |
| `win.focus id` | takes the keys; `true` unless a dialog of the system has them |
| `win.focused` | the number of the one that has the keys, or 0 |
| `win.give_back` | if a window of ours has the keys, the one in front gets them |
| `win.capture id` or `null` | the pointer stays with a window from press to release anyway; this takes it again or lets go |
| `win.cursor true` or `false` | the text cursor, or the arrow |
| `win.caret {id, x, y, h}`, `win.cancel_ime` | for input methods |

| event | |
|-------|-|
| `win.move`, `win.press`, `win.release`, `win.wheel` | `{id, x, y, mods}`, with `button` (1 left, 2 middle, 3 right) or `by` (120 is a notch) |
| `win.leave id`, `win.lost` | the pointer is elsewhere; it was taken away in the middle of a drag |
| `win.key {id, sym, latin, mods}` | a key goes down. `latin`: what a Latin layout has there |
| `win.char {id, text, mods}`, `win.ime {id, preedit, cursor}`, `{id, commit}`, `{id, end}` | text |
| `win.mods mods` | a modifier has gone up. `mods` everywhere: 1 Shift, 2 Control, 4 Alt, 8 Super |
| `win.active [id, on]` | it has got or lost the keys |

## Keys for the whole desktop (`keys.js`, `keys.rs`)

`keys.take {on, alone, list, hold, spare, record}` says which keys are ours. A key is `[mods, keysym]`, the keysym as without
Shift and in the Latin layout. `alone`: Super by itself. `list`: also those GNOME or the dock have. After one in `hold`
the extension keeps the whole keyboard until Alt goes up. `spare`: only if nobody else has them. All others go where they
always went. In the overview, and while GNOME has a menu or a dialog open, no key is taken.

While `record` is true, every key comes as `keys.down`, those of GNOME included, and does nothing else: somebody presses a
new shortcut. Only Shift and the like do not come on their own.

| method | |
|--------|-|
| `keys.free` | the switcher is closed although Alt may still be down |
| `keys.paste` | presses Ctrl+V, in a terminal Ctrl+Shift+V |
| `keys.busy` | whether something is held down that would spoil that |

| event | |
|-------|-|
| `keys.win` | Super was pressed and let go of, with nothing in between |
| `keys.down {key, again, text}` | one of `list`, `hold` or `spare`, or any key while the keyboard is kept. `again`: it is held. `text`: what it writes in the layout of the keyboard |
| `keys.let_go` | Alt is up, and the keyboard free again |
| `keys.picture` | GNOME makes a picture of the screen, by whatever key |

## Keyboard layouts (`layout.js`, `layout.rs`)

| method | |
|--------|-|
| `layout.now` | `{at, all: [{id, code, name}]}`: those chosen in GNOME, and which one is on. `id`: `xkb:us+dvorak`, `ibus:mozc-jp`. `code`: the short one of the top bar; two of one language are `en₁` and `en₂` |
| `layout.next back` | the next one, with `true` the one before. Answers like `layout.now`, after the change |

The event `layout.changed` says the same, whoever has changed it.

## The place of the bars (`taskbar.js`, `taskbar.rs`)

| method | |
|--------|-|
| `bar.hide`, `bar.show`, `bar.hidden` | the top bar, the dock and the dash of the overview; also docks that come later |
| `bar.strip {id, screen, edge, deep, gap}`, `bar.forget id` | keeps maximised windows off: `deep` pixels at the `edge` of the bar (`bottom`, `top`, `left`, `right`), `gap` at the three others |
| `bar.desktop` | puts all windows away, or brings them back |
| `bar.run` | the dialog of Alt+F2 |
| `bar.hide_bubble` | the bubble for volume and brightness, which the event `bar.bubble` has reported |

## Icons of other programs (`tray.rs`)

They are objects on the session bus (StatusNotifierItem, menus as `com.canonical.dbusmenu`) and do not come over this
line. Only `desk.token` does: a token by which a program that is running already may come to the front. An icon gets it
before a click or a choice in its menu, if it has `ProvideXdgActivationToken`.

## Windows of other programs (`wins.js`, `wins.rs`)

The extension sends the whole list, at most once per turn of the main loop, whenever something in it has changed. The
program keeps it and answers from memory. While a window is dragged its place is only sent if `wins.follow` is on, every
30 ms, and in any case at the end.

| event | |
|-------|-|
| `wins.changed {active, shell, menus, drag, screens, all}` | `active`: the window with the keys, one of Smooth's own included; -1: GNOME itself has them. `shell`: who draws the desktop. `menus`: programs that show a menu. `drag`: the window somebody moves or sizes right now, or 0. `all`: the windows, in the order of use, those put away last |

A window is `{id, title, app, pid, main, screen, at, task, here, desktop, min, max, full, sized, moves, up, down,
attention, game, alive, x}`. `main`: the window it is a dialog of, or itself. `at`: `[screen, x, y, w, h]` for each screen
it is on, its own first. `task`: a taskbar shows it. `here`: on the open workspace. `up`, `down`: it can be maximised, put
away. `x`: what X calls it, or 0.

| method | |
|--------|-|
| `wins.list` | the same as in `wins.changed` |
| `wins.activate id` | to the front, with the dialog of it that was used last; comes back if it was put away |
| `wins.minimize id`, `wins.maximize id`, `wins.restore id`, `wins.close id` | |
| `wins.move {w, screen, box}` | without `box` it stays maximised or full-screen, on that screen |
| `wins.homes [[id, screen, x, y, w, h], …]` | where windows shrink to when they are put away, and grow from again: their icons on the bar. Those that are not in the list lose theirs |
| `wins.let_forward` | for five seconds a window that asks for attention comes to the front instead |
| `wins.follow true` or `false` | |
| `wins.genie true` or `false` | windows run into their home when they are put away or closed, and come back out of it, instead of what GNOME shows (`flight.js`) |
| `wins.comes [x, y, w, h]` or `null` | the next new window, within twelve seconds, comes out of that box. Only with `wins.genie` |
| `wins.peek {w, ms}` or `null` | shows that window whole, above all others and below what is Smooth's, where it is or would come back to. It fades in and out in that time and takes no clicks |

**For our task manager** the program tells on what it knows. Beside the socket by which copies of it find each other,
`$XDG_RUNTIME_DIR/smooth/<first 16 letters of the sha256 of the data folder>.sock`, there is one that ends in
`.windows.sock`. Whoever connects says nothing and gets `[[pid, "title"], …]`, the windows on the bar, the one used last
first; then the line closes. Without windows it is `[]`.

## What is copied (`clipboard.js`, `clipboard.rs`)

Only what is copied on purpose, never what is merely selected for the middle button.

| event | |
|-------|-|
| `clip.changed {n}` | something new was copied. `n` goes up by one each time. That GNOME keeps the copy of a program that has ended is not new |
| `clip.read {ticket, text}` or `{ticket, err}` | the answer to the method of that name. Without `text` it is in the file |

| method | |
|--------|-|
| `clip.now` | `{n, types, own, pid, secret}`. `own`: Smooth wrote it. `pid`: the program of the window that had the keys then. `secret`: a password manager says so, and nothing of it is read |
| `clip.read {ticket, n, type, most, file}` | only while copy `n` is there, and no more than `most` bytes. With `file` it goes there, for pictures |
| `clip.forget ticket` | nobody waits for that one any more |
| `clip.write {types: {type: text}}` or `{type, file}` | several forms of one copy, or a picture |

The program that copied hands it over when it likes, so `clip.read` is answered at once and the content follows as the
event.

## Notifications (`notify.js`, `notify.rs`)

They stay GNOME's: it takes them in, keeps them, and decides by its own rules what is worth a banner. Only the banner
itself is Smooth's while the line is up. A trial hides nothing.

| event | |
|-------|-|
| `notify.list {all, fresh}` | `all`: `{id, name, app, title, body, markup, at, face, quiet}` each. `app`: the desktop file or the program. `name`, `title` and `body` end after 100 000 characters. `markup`: the body has some. `at`: seconds since 1970. `face`: a file with its picture. `quiet`: GNOME would have shown no banner for it. `fresh`: the ids of the new ones. One that is replaced gets a new id |

| method | |
|--------|-|
| `notify.start folder`, `notify.stop` | pictures that came without a file are put in that folder, and removed with their notification |
| `notify.look` | sends the list again |
| `notify.banners true` or `false` | whether GNOME shows its own after all |
| `notify.remove [ids]` | as if they were dismissed one by one |
| `notify.open id` | what a click on it does; the sender is told |

## Starting apps (`apps.js`, `apps.rs`)

`apps.launch {id, action, files}`: `id` is the name of the desktop file, with its ending. With `action`, one of the
`[Desktop Action …]` of that file; with `files`, a list of addresses, it opens those; with neither it opens a new window
if the app can, and otherwise starts it or brings it to the front. The error says when there is no such app. GNOME Shell
starts it, with a time of now, so that its window may come to the front.

## How bright the screens are (`light.js`, `power.rs`)

Only for what GNOME can dim: the panel of a laptop, and screens that show HDR. The program talks to all others itself,
over the cable (DDC/CI).

| method | |
|--------|-|
| `light.list` | `[{id, level, cables}]`: `level` from 0 to 1, or `null` where GNOME cannot do it; `cables`: the connectors, such as `DP-1` |
| `light.set {id, level}` | without the bubble GNOME shows; `false` where it cannot |

The event `light.changed` says that something else has changed one, the keys for brightness for example.

## The desktop itself (`desktop.js`, `util.rs`)

| method | |
|--------|-|
| `desk.monitors`, `desk.cursor`, `desk.pressed key`, `desk.idle` | the screens; where the pointer is; whether a button or modifier is down; how long nobody did anything, in milliseconds |
| `desk.open address`, `desk.spawn [program, …]`, `desk.token` | starts something that may come to the front |
| `desk.sound name`, `desk.screenshot` | a sound of the theme; what the Print key does |
| `desk.menu [[name, text], …]` | entries at the top of the menu GNOME shows on the empty desktop. The one somebody picks comes as the event `desk.chosen name` |

The event `desk.monitors` says that the screens are others now.

## Dragging to and from other programs, and picking a colour (`drag.js`, `drop.rs`, `take.rs`, `pick.rs`)

Only a Wayland client can take part in a drag, and an actor of GNOME Shell is none. So the program has transparent
windows of its own, there only while something is dragged. `drag.js` knows them by the process (`host.pid`) and by
their titles, `<token> <name>`; it puts them in their places and keeps them out of every list.
A place is `{name, x, y, scale, w, h, boxes}`: the corner in pixels, the rest in units of the stage from there.

| method | |
|--------|-|
| `drag.token word` | what the titles begin with. Other programs cannot guess it |
| `drag.accept id`, `drag.refuse id` | things may be dropped on this input window, in its boxes |
| `drag.out` | a press that is still held becomes a drag: the place of the window to begin it in, or `false` if the button is up |
| `pick.colour` | follow the pointer until a click, Esc or another button; `false` if that is going on already |

| event | |
|-------|-|
| `drag.over [place…]` | another program drags something: where it may be dropped, with `win`, the number of the window. Empty when it is over |
| `drag.moved`, `drag.stop` | the pointer moved with something of ours; never mind |
| `pick.colour {at: [x, y], rgb, taken}` or `null` | what is under the pointer, `taken` when it was clicked; `null` when it was called off |

## The scene (`scene.js`, `compose`)

The program keeps a tree of visuals, brushes, clips and animations with the names Windows has for them. Changes gather
and go over once per turn of the main loop, so that what belongs together appears together. Movement then runs in the
extension, at the rate of the screen, and the program sleeps.

`scene.batch [op…]` is the only method. A thing is a number the program chose; it is never used again.

| op | |
|----|-|
| `["new", id, kind]` | the kinds are in `comp.rs`: `container`, `sprite`, `shapes`, `color`, `surface`, `effect`, … |
| `["set", id, name, value]` | a property: a number, a list of numbers, a word, true or false |
| `["give", id, name, other]` | a thing to use: `Brush`, `Clip`, `Source`, `Geometry`, `Root`, … |
| `["put", parent, kid, next]` | right below `next`, on top of all for `null`. Shapes and colour stops too |
| `["take", kid]`, `["free", id]` | out of its parent; gone for good |
| `["start", id, property, recipe]` | from now on it moves, from where it is and as fast as it goes. `Offset.X` is one side only |
| `["stop", id, property]` | it stays where it is |
| `["pictures", win, radius, [[window, x, y, w, h]…], how?]` | live pictures of other windows in that window of ours: these and no others |

`how` the new pictures come and those before them go, all times in seconds: `{"wait", "time", "out", "zoom", "size", "to",
"steps"}`. They fade in over `time` after `wait`, the old ones out over `out`; without `out` those are gone at once.
`zoom`: `[x, y, from, seconds]`, they grow from that part of their size out of that point, and with `size` the old ones
shrink back to it. `to` is where the glass under them goes, and `steps`, `[[seconds, dx, dy, vx, vy]…]`, how far from there
it is on its way: all pictures travel along with it.

A recipe is one of

- `{"t": "spring", "z": damping, "p": period, "to": 1, "from"?, "v"?, "after"?, "early"?}`. The period is one over omega,
  in seconds. `from` and `v`, the speed, are what they are now if they are missing.
- `{"t": "keys", "k": [[at, value, curve?]…], "d": seconds, "forever"?, "after"?, "early"?}`. `at` goes from 0 to 1; a curve
  is `[x1, y1, x2, y2]`, `"linear"` or a number of steps.
- `{"t": "formula", "f": "Vector2(g.w, g.h)", "o": {"g": id}, "n": {"k": 1.5}}`: follows the numbers of other things.

`after` is a rest before it sets out, in seconds; with `early` it has its first value during the rest already.

Pixels of a surface (frames of kind 1) wait for the next batch and appear together with it. While nothing moves,
nothing is painted and no timer runs.
