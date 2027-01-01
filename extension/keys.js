// The keys Smooth answers instead of GNOME. The program says which; what it does not want goes where it always went.
//
// Mutter looks a key up in a table of its own before any program or actor sees it. What nobody has in there we add.
// What somebody has (GNOME, the dock, the media keys, another extension) stays there: Mutter asks before it carries a
// binding out, and we say no and take the key ourselves. So no setting is written and nothing of theirs is taken
// down, and when we stop asking everything is as it was.
import Clutter from 'gi://Clutter';
import GObject from 'gi://GObject';
import Meta from 'gi://Meta';
import Shell from 'gi://Shell';
import * as Main from 'resource:///org/gnome/shell/ui/main.js';

const {ModifierType: Mod, EventType: Type} = Clutter;
const [SHIFT, CONTROL, ALT, WIN] = [1, 2, 4, 8];
const MASKS = [[SHIFT, Mod.SHIFT_MASK], [CONTROL, Mod.CONTROL_MASK], [ALT, Mod.MOD1_MASK], [WIN, Mod.MOD4_MASK]];
const modsOf = state => MASKS.reduce((n, [bit, mask]) => state & mask ? n | bit : n, 0);
// As Mutter reads it. It knows no Mod4, and would take the key without anything held.
const accelerator = ([mods, sym]) => [[SHIFT, '<Shift>'], [CONTROL, '<Control>'], [ALT, '<Alt>'], [WIN, '<Super>']]
    .map(([bit, word]) => mods & bit ? word : '').join('') + Clutter.keyval_name(sym);

const ALTS = new Set([Clutter.KEY_Alt_L, Clutter.KEY_Alt_R, Clutter.KEY_Meta_L, Clutter.KEY_Meta_R]);
// Keys that only change what another one means: Shift and the like, the locks, and the ones to further levels.
const turns = sym => sym >= 0xffe1 && sym <= 0xffee || sym >= 0xfe01 && sym <= 0xfe13 || sym === Clutter.KEY_Num_Lock || sym === Clutter.KEY_Mode_switch;
const ENTERS = new Set([Clutter.KEY_Return, Clutter.KEY_KP_Enter]);
// What the keys have on them where the letters are Latin, by their place on the keyboard. Clutter counts the places
// from 8, as X did.
const LATIN = new Map([[10, '1234567890-='], [24, 'qwertyuiop[]'], [38, "asdfghjkl;'`"], [51, '\\zxcvbnm,./']]
    .flatMap(([first, row]) => [...row].map((c, i) => [first + i, c.charCodeAt(0)])));
// GNOME's own bindings for a picture of the screen, whatever keys they are on.
const PICTURES = new Set(['show-screenshot-ui', 'screenshot', 'screenshot-window']);

// The keysym that stands for the key itself: a digit even where digits need Shift, a small letter, and with letters
// of another script the Latin one in the same place.
function plain(e) {
    const sym = e.get_key_symbol();
    const place = LATIN.get(e.get_key_code());
    if (place >= Clutter.KEY_0 && place <= Clutter.KEY_9)
        return place;
    if (sym === Clutter.KEY_ISO_Left_Tab)
        return Clutter.KEY_Tab;
    const c = String.fromCodePoint(Clutter.keysym_to_unicode(sym) || 0).toLowerCase();
    if (c >= 'a' && c <= 'z')
        return c.charCodeAt(0);
    return c > '\x7f' && place ? place : sym;
}

export function make(host) {
    const {display, stage} = global;
    const name = ([mods, sym]) => `${mods}:${sym}`;
    let trial = true;
    let on = false;
    // Somebody presses the keys of a new shortcut: whatever it is, nothing but that happens.
    let record = false;
    // Super on its own; keys by name; those after which the keyboard stays with us until Alt is let go of; and those
    // we only want if nobody else has them.
    let alone = false;
    let list = new Map();
    let hold = new Map();
    let spare = new Map();
    // What Mutter calls the ones that were free: accelerator → action.
    const added = new Map();

    const keyOf = e => [modsOf(e.get_state()), plain(e)];
    const again = e => (e.get_flags() & Clutter.EventFlags.FLAG_REPEATED) !== 0;
    // Where one can write, the input method hears a key and hands back what it has no use for: the same key again. In a
    // panel of ours that is the second time it comes by here, in a program the first. So a press is known by its time.
    let last = '';
    function twice(e) {
        const press = `${e.get_key_code()} ${e.get_time_us()}`;
        const same = press === last;
        last = press;
        return same;
    }
    const tell = e => host.emit('keys.down', {key: keyOf(e), again: again(e), text: e.get_key_unicode()});

    // The keyboard is ours for a while: 'once' for a key of the list, 'enter' for one that chose something, until any
    // key goes up; 'alt' until that one does; 'record' until the program has heard enough. No window has the keyboard then, so none hears half of a shortcut. The
    // pointer still reaches everything of the shell's, so a window in the switcher can be clicked.
    let held = null;
    function seize(until, code = 0) {
        if (held) {
            Object.assign(held, {until, code});
            return;
        }
        const h = held = {until, code, grab: stage.grab(stage), signal: stage.connect('captured-event', (_s, e) => heard(e))};
        // Somebody may take the keyboard from us: a dialog of GNOME, its tool for screenshots, the lock screen. It then
        // hears the end of the key, and we would wait for that with everything in our hands. Only a page of our own that is
        // clicked gives it back.
        h.taken = h.grab.connect('notify::revoked', () => Promise.resolve().then(() => {
            const top = stage.get_grab_actor();
            if (held !== h || !h.grab.is_revoked() || [...host.windows.values()].some(w => w.page === top))
                return;
            if (h.until === 'alt')
                letGo();
            else
                free();
        }));
    }
    function free() {
        const h = held;
        held = null;
        if (!h)
            return;
        stage.disconnect(h.signal);
        h.grab.disconnect(h.taken);
        h.grab.dismiss();
    }
    function letGo() {
        free();
        host.emit('keys.let_go');
    }
    function heard(e) {
        const type = e.type();
        const down = type === Type.KEY_PRESS;
        if (!down && type !== Type.KEY_RELEASE) {
            // Alt was let go of where we could not see it.
            if (held.until === 'alt' && type === Type.MOTION && !(e.get_state() & Mod.MOD1_MASK))
                letGo();
            return Clutter.EVENT_PROPAGATE;
        }
        if (held.until === 'record') {
            if (down && !turns(e.get_key_symbol()))
                tell(e);
        } else if (held.until === 'alt') {
            if (down)
                tell(e);
            else if (ALTS.has(e.get_key_symbol()))
                letGo();
        } else if (!down) {
            free();
        } else if (again(e)) {
            if (held.until === 'once')
                tell(e);
        } else if (e.get_key_code() !== held.code) {
            // Somebody types fast. In a panel of ours that key still arrives.
            free();
            return Clutter.EVENT_PROPAGATE;
        }
        return Clutter.EVENT_STOP;
    }

    // Mutter is about to do what `binding` says. True keeps it from that; the key then goes on as if it had none.
    function filter(_wm, binding) {
        if (held?.until === 'record')
            return true;
        const e = Clutter.get_current_event();
        if (e?.type() !== Type.KEY_PRESS || Main.actionMode !== Shell.ActionMode.NORMAL)
            return false;
        if (held && (held.until === 'alt' || again(e)))
            return true;
        const k = keyOf(e);
        if ((list.has(name(k)) || hold.has(name(k))) && twice(e))
            return true;
        if (PICTURES.has(binding.get_name()) && !again(e))
            host.emit('keys.picture');
        // `external` looks after these: it need not take the keyboard from anybody.
        if (binding.get_name().startsWith('external-grab'))
            return false;
        if (hold.has(name(k))) {
            seize('alt');
            return true;
        }
        if (!list.has(name(k)))
            return false;
        seize('once', e.get_key_code());
        tell(e);
        return true;
    }
    // Keys that programs have asked for, such as those for the volume, and the ones we have added.
    function external(_display, _window, e, _binding) {
        const down = e.type() === Type.KEY_PRESS;
        const k = keyOf(e);
        const action = display.get_keybinding_action(e.get_key_code(), e.get_state());
        const ours = Main.actionMode === Shell.ActionMode.NORMAL;
        if (ours && hold.has(name(k))) {
            if (down) {
                seize('alt');
                tell(e);
            }
        } else if (ours && list.has(name(k))) {
            if (down)
                tell(e);
        } else if (ours && spare.has(name(k)) && [...added.values()].includes(action)) {
            if (down)
                tell(e);
        } else {
            // What Mutter does by itself.
            display.emit(down ? 'accelerator-activated' : 'accelerator-deactivated', action, e.get_source_device(), e.get_time());
        }
    }

    // With no window in front Mutter asks nobody about the keys that belong to one, such as Alt+Space for its menu. They
    // come to the stage then. That is so in a panel of ours as well, and the key that opened it closes it.
    function bare(e) {
        if (held || e.type() !== Type.KEY_PRESS || display.focus_window || Main.actionMode !== Shell.ActionMode.NORMAL)
            return Clutter.EVENT_PROPAGATE;
        if (!list.has(name(keyOf(e))) || twice(e))
            return Clutter.EVENT_PROPAGATE;
        seize('once', e.get_key_code());
        tell(e);
        return Clutter.EVENT_STOP;
    }

    // Super on its own. In the overview, where nothing of Smooth's is to be seen, it is GNOME's.
    let quiet = null;
    function overlay() {
        const want = on && (alone || record) && !Main.overview.visible;
        if (want && !quiet) {
            // GNOME is the first who listens for it.
            const theirs = GObject.signal_handler_find(display, {signalId: 'overlay-key'});
            if (theirs)
                GObject.signal_handler_block(display, theirs);
            const ours = display.connect('overlay-key', () => {
                if (Main.actionMode === Shell.ActionMode.NORMAL && !record)
                    host.emit('keys.win');
            });
            quiet = {theirs, ours};
        } else if (!want && quiet) {
            display.disconnect(quiet.ours);
            if (quiet.theirs)
                GObject.signal_handler_unblock(display, quiet.theirs);
            quiet = null;
        }
    }

    function add() {
        const want = new Set(on ? [...list.values(), ...hold.values(), ...spare.values()].map(accelerator) : []);
        for (const [keys, action] of added) {
            if (want.has(keys))
                continue;
            Main.wm.allowKeybinding(Meta.external_binding_name_for_action(action), Shell.ActionMode.NONE);
            display.ungrab_accelerator(action);
            added.delete(keys);
        }
        for (const keys of want) {
            if (added.has(keys))
                continue;
            // It is ours until it is up again, so no window hears that end of it either.
            const action = display.grab_accelerator(keys, Meta.KeyBindingFlags.TRIGGER_RELEASE);
            // Somebody has it already: `filter` or `external` will see it.
            if (action === Meta.KeyBindingAction.NONE)
                continue;
            Main.wm.allowKeybinding(Meta.external_binding_name_for_action(action), Shell.ActionMode.NORMAL);
            added.set(keys, action);
        }
    }

    let asked = 0;
    let bares = 0;
    function take(p) {
        const was = on;
        const want = !trial && p.on === true;
        const all = [p.list, p.hold, p.spare].map(keys => new Map((want ? keys : []).map(k => [name(k), k])));
        // Nothing is changed before all of it could be read.
        all.forEach(keys => keys.forEach(accelerator));
        on = want;
        alone = on && p.alone;
        const recorded = record;
        record = on && p.record === true;
        [list, hold, spare] = all;
        if (on && !was) {
            asked = global.window_manager.connect('filter-keybinding', filter);
            bares = stage.connect('captured-event', (_s, e) => bare(e));
            Meta.keybindings_set_custom_handler('external-grab', external);
        } else if (!on && was) {
            global.window_manager.disconnect(asked);
            stage.disconnect(bares);
            // Without one of ours it is Mutter's own again.
            Meta.keybindings_set_custom_handler('external-grab', null);
            free();
        }
        if (record && !recorded)
            seize('record');
        else if (!record && held?.until === 'record')
            free();
        add();
        overlay();
    }

    // An Enter that chose something in a panel is still down when the other window gets the keyboard, and programs
    // for X11 would hear it as one of theirs. So the keyboard only goes over once it is up.
    let enter = false;
    let listening = 0;
    function focusMoved() {
        const ours = [...host.windows.values()].some(w => w.page === stage.key_focus);
        if (ours && !listening) {
            listening = stage.connect('captured-event', (_s, e) => {
                const type = e.type();
                if ((type === Type.KEY_PRESS || type === Type.KEY_RELEASE) && ENTERS.has(e.get_key_symbol()))
                    enter = type === Type.KEY_PRESS;
                return Clutter.EVENT_PROPAGATE;
            });
        } else if (!ours && listening) {
            stage.disconnect(listening);
            listening = 0;
            if (enter && !held)
                seize('enter');
            enter = false;
        }
    }
    const focus = stage.connect('notify::key-focus', focusMoved);
    Main.overview.connectObject('showing', overlay, 'hidden', overlay, added);

    // Pasting

    let keyboard = null;
    // Which key types a v is something only Mutter knows. No keyboard has Mod3, so asking takes nothing from anybody.
    function keyFor(letter) {
        const action = display.grab_accelerator(`<Mod3>${letter}`, Meta.KeyBindingFlags.NONE);
        if (action === Meta.KeyBindingAction.NONE)
            return 0;
        const code = [...LATIN.keys()].find(c => display.get_keybinding_action(c, Mod.MOD3_MASK) === action) ?? 0;
        display.ungrab_accelerator(action);
        return code;
    }
    // Terminals keep Ctrl+V for the program in them and paste with Shift.
    function isTerminal(w) {
        const app = w && Shell.WindowTracker.get_default().get_window_app(w);
        return (app?.get_app_info()?.get_categories() ?? '').split(';').includes('TerminalEmulator');
    }
    function paste() {
        const v = keyFor('v');
        if (!v)
            return false;
        keyboard ??= Clutter.get_default_backend().get_default_seat().create_virtual_device(Clutter.InputDeviceType.KEYBOARD_DEVICE);
        const keys = [29 /* Ctrl */, ...isTerminal(display.focus_window) ? [42 /* Shift */] : [], v - 8];
        const press = (k, state) => keyboard.notify_key(Clutter.CURRENT_TIME, k, state);
        keys.forEach(k => press(k, Clutter.KeyState.PRESSED));
        keys.reverse().forEach(k => press(k, Clutter.KeyState.RELEASED));
        return true;
    }

    const nothing = {on: false, alone: false, list: [], hold: [], spare: []};
    return {
        methods: {
            'keys.take': take,
            // The switcher was closed while Alt is still down, and maybe the key that did it.
            'keys.free': () => {
                if (held?.until === 'alt')
                    seize('enter');
            },
            'keys.paste': paste,
            'keys.busy': () => held !== null || modsOf(global.get_pointer()[2]) !== 0,
        },
        greeted(who) {
            trial = who.trial !== false;
        },
        gone() {
            take(nothing);
            free();
            trial = true;
        },
        destroy() {
            this.gone();
            if (listening)
                stage.disconnect(listening);
            stage.disconnect(focus);
            Main.overview.disconnectObject(added);
            keyboard = null;
        },
    };
}
