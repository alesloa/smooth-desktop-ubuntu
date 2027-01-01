# Changing Smooth Desktop for Ubuntu

Start with [docs/DESIGN.md](docs/DESIGN.md); it is short and says which rules must hold. [docs/PROTOCOL.md](docs/PROTOCOL.md) says how the program and
the extension talk.

This is the version for Ubuntu. A change that has nothing to do with Ubuntu, such as a better translation or a sum the calculator gets wrong, is worth more
in [the original](https://github.com/laroping/smooth-desktop), where everybody gets it. Problems with this version do not belong there.

## Building

You need Ubuntu with GNOME 50, [Rust](https://rustup.rs) 1.92 or newer, and what the libraries of the desktop need for building:

```sh
sudo apt install git build-essential
xargs -a dev/packages sudo apt install
cargo build --profile fast     # builds in seconds, runs like the release
```

## Trying it

Not on the desktop you are working on: a mistake in the extension is a mistake in GNOME Shell, and takes all your windows with it. `dev/headless.sh` starts
another one without a screen. It has a bus, settings and a home folder of its own, and the extension from your tree is in it.

```sh
dev/headless.sh start work                     # 1920x1080; "start work 2560x1440 1.5" for another size and scale
dev/headless.sh spawn work /tmp/smooth.log target/fast/smooth
dev/headless.sh shot work out.png              # a picture of the whole desktop
dev/headless.sh eval work 'Main.panel.visible' # ask GNOME Shell something
dev/headless.sh log work                       # what GNOME Shell had to say
dev/headless.sh stop work
```

GNOME Shell reads an extension once, when it starts. So after a change to `extension/`, stop and start. A change to the program only needs the program again.

Wi-Fi, Bluetooth, power and brightness in there are those of your computer. They can be looked at but not changed: the line to the system bus lets nothing
else through, and `/tmp/smooth-dev/work/system.log` says what it refused.

On your own desktop, `target/fast/smooth --install` and logging out and in puts it in place, and `smooth --try` runs beside your dock with no keys taken.
If something goes wrong, `smooth --quit` or `gnome-extensions disable smooth@alesloa.github.io` brings the dock and the top bar back.

## Before you send a change

```
cargo fmt --all
cargo clippy --workspace --all-targets
cargo test --workspace
```

- Logic belongs in `core`, with a test. A bug that can be tested gets a test that failed before the fix.
- A change to a view comes with a picture: `smooth --render home out.png`, dark and light, and once with `de` or `ru`, whose texts are
  longer. It also says which texts did not fit.
- Nothing may run while nothing happens. After a change to timers or animations, look at the processor time of an idle copy.
- Anything near the dock and the top bar must survive `kill -9` at any moment.
- Whatever the extension changes in GNOME, it undoes in `gone()` and `destroy()`. It never waits and never reads a file while others wait: the whole
  desktop would stand still. It decides nothing; that is what the program is for.
- Whatever the two halves say to each other is in `docs/PROTOCOL.md`.
- `unsafe` stays close to the call that needs it, and out of `core`, `kit`, `motion`, `shapes` and `bridge`.
- Texts of the bar go through `tr("…")`. English is the key; the other languages are files in `crates/core/src/lang/`, one line each. In `files`, `fs`,
  `tasks` and `kit` all languages of a text stand in one place: `t!("Russian", "English", de: "German", …)`, and `tf!` with values in it.
  A sentence with a value in it is one text with `{}`, never pieces put together, because the order of words differs.
- New dependencies need a reason. There are few on purpose.

## Languages

A better translation is a change to one line in one file, and very welcome. Another language is a copy of `lang/pl.txt` and its name in
`languages!` in `i18n.rs`; the list in the settings, the detection of the language of the system and `--render` pick it up, and a test checks that the file has
everything the others have. At the top of a file:

- `@tags`: what the system calls the language, such as `zh-TW|zh-HK`. Only needed when it is not the name of the file.
- `@plural`: how many forms a number has: `one`, `one-other`, `french`, `czech`, `polish` or `east-slavic`. The texts with `one|many` as the key need as many forms.
  The number goes in front, or where a form has `{}`.
- `@long_date`, `@month_year`, `@months` (as in a date), `@months_nominative` (on their own), `@days`, `@days_short`, `@units`.
- `@add_…`: words that are understood when somebody adds an appointment or starts a timer, with commas between them. `@add_short` are those names of days
  that are also ordinary words, `@add_joiners` the words in front of a day or a time ("on", "at"), `@add_at` those of them that only stand before a time.

Look at the result with `smooth --render settings-general out.png de`, and at narrow places such as `quick`, `home`, `settings-bar` and `settings-ai`.
The command names the texts that were cut.

## Making a release

1. Write a section `## x.y.z` at the top of [CHANGELOG.md](CHANGELOG.md). It is the text of the release and what people read before they update.
   Use headings, lists and plain sentences; the program shows nothing else.
2. Set the same version in `Cargo.toml`, and run `cargo check` so that `Cargo.lock` follows.
3. Commit, then `git tag vx.y.z` and `git push origin main vx.y.z`.

[The workflow](.github/workflows/release.yml) builds it, runs the tests and publishes it, with the licences of all libraries beside it (`dev/licences.py`).
Smooth looks for the files `smooth-x86_64-linux`, `smooth-files-x86_64-linux` and `smooth-tasks-x86_64-linux` in the repository named in `core/release.rs`. Every copy offers the new version within six hours,
so try the build before the tag. To take a release back, delete it on GitHub and publish a higher number: nobody goes back to a lower one.

## Reporting a problem

Say which Ubuntu and which GNOME you have (`gnome-shell --version`), how many screens and at what scaling, which other extensions are switched on
(`gnome-extensions list --enabled`), and whether it also happens with `--try`. What the extension had to say is in `journalctl --user -b _COMM=gnome-shell`. If Smooth
ended by itself, add `~/.local/share/smooth/crash.txt`. Read both before you send them: titles of windows can be in there.

## Licence

Contributions to `motion`, `shapes` and `compose` are under MIT or Apache-2.0, at the choice of whoever uses them; everything else is under GPL-3.0.
