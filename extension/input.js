// Windows of Smooth's own, the pointer over them and the keys they get.
//
// They are actors, not windows of GNOME: nothing lists them, and none of them counts as full screen. One kind only
// shows; the other has no looks and takes the pointer in its rounded boxes. Whatever is beside those boxes reaches
// the programs below. What happened goes to the program, which decides what it means.
import Clutter from 'gi://Clutter';
import GLib from 'gi://GLib';
import GObject from 'gi://GObject';
import Graphene from 'gi://Graphene';
import * as Main from 'resource:///org/gnome/shell/ui/main.js';
import {screens, toPixels, toStage} from './space.js';

const {ModifierType: Mod, EventType: Type} = Clutter;
const [SHIFT, CONTROL, ALT, WIN] = [1, 2, 4, 8];
// The keys that hold something down, by keysym.
const HOLDS = new Map([
    [0xffe1, SHIFT], [0xffe2, SHIFT], [0xffe3, CONTROL], [0xffe4, CONTROL], [0xffe9, ALT], [0xffea, ALT],
    [0xffe7, ALT], [0xffe8, ALT], [0xffeb, WIN], [0xffec, WIN],
]);
// What the keys have on them where the letters are Latin, by their place on the keyboard (evdev). With another layout
// shortcuts go by that.
const LATIN = new Map([[2, '1234567890-='], [16, 'qwertyuiop[]'], [30, "asdfghjkl;'`"], [43, '\\zxcvbnm,./']]
    .flatMap(([first, row]) => [...row].map((c, i) => [first + i, c.charCodeAt(0)])));
// A step of the wheel, as Windows counts it.
const STEP = 120;
// What fingers on a touchpad count for, by the same measure: a list then follows them as in other programs here.
const FINGERS = 32;
// What a program may ask for at the most: pixels from the corner of the desktop, boxes, steps of a corner.
const [FAR, BOXES, STEPS] = [1e5, 200, 60];
const sane = v => Number.isFinite(v) ? Math.min(Math.max(v, -FAR), FAR) : 0;

// Takes the pointer in rounded boxes only.
const Page = GObject.registerClass(class SmoothPage extends Clutter.Actor {
    _init(params) {
        super._init(params);
        this._boxes = [];
    }

    // `[left, top, right, bottom, radius]` each. A corner becomes steps, fine enough for a pointer.
    setBoxes(boxes) {
        this._boxes = boxes.slice(0, BOXES).map(box => box.map(sane)).flatMap(([l, t, r, b, q]) => {
            const round = Math.max(0, Math.min(q, (r - l) / 2, (b - t) / 2));
            const v = [new Clutter.ActorBox({x1: l, y1: t + round, x2: r, y2: b - round})];
            const n = Math.min(Math.ceil(round / 2), STEPS);
            for (let i = 0; i < n; i++) {
                const [y0, y1] = [round * i / n, round * (i + 1) / n];
                const inset = round - Math.sqrt(round * round - (round - y1) ** 2);
                v.push(new Clutter.ActorBox({x1: l + inset, y1: t + y0, x2: r - inset, y2: t + y1}));
                v.push(new Clutter.ActorBox({x1: l + inset, y1: b - y1, x2: r - inset, y2: b - y0}));
            }
            return v;
        }).filter(b => b.x2 > b.x1 && b.y2 > b.y1);
        // So that the pointer notices what has come under it, or gone.
        this.queue_relayout();
    }

    vfunc_pick(context) {
        if (this.should_pick(context))
            this._boxes.forEach(b => this.pick_box(context, b));
    }
});

// Speaks with the input methods, such as those for Chinese and Japanese.
const Writing = GObject.registerClass(class SmoothWriting extends Clutter.InputFocus {
    _init(tell) {
        super._init();
        this._tell = tell;
        this._composing = false;
    }

    vfunc_focus_out() {
        this._end();
        super.vfunc_focus_out();
    }

    vfunc_commit_text(text) {
        this._tell({commit: text});
        this._end();
    }

    vfunc_set_preedit_text(text, cursor, _anchor) {
        if (!text) {
            this._end();
            return;
        }
        this._composing = true;
        this._tell({preedit: text, cursor});
    }

    // The program does not say what is around the caret, so there is nothing to answer or to delete.
    vfunc_request_surrounding() {
    }

    vfunc_delete_surrounding(_offset, _length) {
    }

    cancel() {
        if (this.is_focused())
            this.reset();
        this._end();
    }

    _end() {
        if (this._composing)
            this._tell({end: true});
        this._composing = false;
    }
});

export function make(host) {
    const layer = new Clutter.Actor({name: 'smooth'});
    // Above the windows and the top bar, below menus of programs, dialogs of the system and the lock screen.
    Main.layoutManager.addChrome(layer);
    host.layer = layer;

    let list = screens();
    const focused = () => [...host.windows].find(([, w]) => w.page === global.stage.key_focus)?.[0] ?? 0;
    // The window with the keys, or 0. `windows.js` knows only those of other programs.
    Object.defineProperty(host, 'focused', {get: focused, configurable: true});

    // The pointer is held while a button is down, and for as long as that button the program may count on hearing
    // of it, wherever it goes.
    let held = null;
    let turned = 0;
    const writing = new Writing(what => {
        const id = focused();
        if (id)
            host.emit('win.ime', {id, ...what});
    });

    const mods = state => (state & Mod.SHIFT_MASK ? SHIFT : 0) | (state & Mod.CONTROL_MASK ? CONTROL : 0) |
        (state & Mod.MOD1_MASK ? ALT : 0) | (state & (Mod.MOD4_MASK | Mod.SUPER_MASK) ? WIN : 0);
    const at = e => toPixels(...e.get_coords(), list);
    const over = (id, e) => {
        const [x, y] = at(e);
        return {id, x, y, mods: mods(e.get_state())};
    };

    function letGo() {
        const h = held;
        held = null;
        if (!h)
            return;
        h.grab.disconnect(h.signal);
        h.grab.dismiss();
    }
    function lost() {
        moved();
        if (!held)
            return;
        letGo();
        host.emit('win.lost');
    }
    function hold(id) {
        const page = host.windows.get(id)?.page;
        if (!page || held?.id === id)
            return;
        letGo();
        const grab = global.stage.grab(page);
        held = {id, grab, signal: grab.connect('notify::revoked', lost)};
    }

    // Keys

    function key(id, e) {
        const sym = e.get_key_symbol();
        const down = e.type() === Type.KEY_PRESS;
        const own = HOLDS.get(sym) ?? 0;
        // An input method has the first look. What it does not want comes back, marked as seen. Nobody writes with
        // Super, and coming back late it would count as pressed on its own.
        if (!((mods(e.get_state()) | own) & WIN) && writing.is_focused() && writing.filter_event(e))
            return Clutter.EVENT_STOP;
        const now = down ? mods(e.get_state()) | own : mods(e.get_state()) & ~own;
        if (!down) {
            if (own)
                host.emit('win.mods', now);
            return Clutter.EVENT_STOP;
        }
        // Clutter counts the places of the keys from 8, as X did.
        host.emit('win.key', {id, sym, latin: LATIN.get(e.get_key_code() - 8) ?? 0, mods: now});
        const c = e.get_key_unicode();
        if (c && c !== '\0')
            host.emit('win.char', {id, text: c, mods: now});
        return Clutter.EVENT_STOP;
    }

    // The pointer

    function wheel(id, e) {
        // Fine wheels report every step a second time, for those who only know whole ones.
        if (e.get_flags() & Clutter.EventFlags.FLAG_POINTER_EMULATED)
            return;
        const way = e.get_scroll_direction();
        if (way === Clutter.ScrollDirection.SMOOTH)
            turned -= e.get_scroll_delta()[1] * (e.get_scroll_source() === Clutter.ScrollSource.WHEEL ? STEP : FINGERS);
        else if (way === Clutter.ScrollDirection.UP)
            turned += STEP;
        else if (way === Clutter.ScrollDirection.DOWN)
            turned -= STEP;
        const whole = Math.trunc(turned);
        turned -= whole;
        if (whole)
            host.emit('win.wheel', {...over(id, e), by: whole});
    }
    function pressed(id, e, button) {
        hold(id);
        host.emit('win.press', {...over(id, e), button});
    }
    function released(id, e, button, others) {
        host.emit('win.release', {...over(id, e), button});
        if (others)
            return;
        letGo();
        // It may have left the window meanwhile, and nobody says so afterwards.
        if (global.stage.get_actor_at_pos(Clutter.PickMode.REACTIVE, ...e.get_coords()) !== host.windows.get(id)?.page)
            host.emit('win.leave', id);
    }
    // Which finger is the pointer. Windows makes the first one that touches into a mouse, and so do we.
    let finger = null;
    // One that stays where it is becomes the right button, also as on Windows.
    let staying = null;
    function moved() {
        if (staying)
            GLib.source_remove(staying.timer);
        staying = null;
    }
    function stay(id, e) {
        const settings = global.stage.context.get_settings();
        const spot = over(id, e);
        const timer = GLib.timeout_add(GLib.PRIORITY_DEFAULT, settings.long_press_duration, () => {
            staying = null;
            finger = null;
            lost();
            host.emit('win.press', {...spot, button: 3});
            host.emit('win.release', {...spot, button: 3});
            host.emit('win.leave', id);
            return GLib.SOURCE_REMOVE;
        });
        staying = {timer, from: e.get_coords(), far: settings.dnd_drag_threshold};
    }
    function touched(id, e) {
        const which = e.get_event_sequence().get_slot();
        const kind = e.type();
        if (kind === Type.TOUCH_BEGIN && finger === null) {
            finger = which;
            host.emit('win.move', over(id, e));
            pressed(id, e, 1);
            stay(id, e);
            return;
        }
        if (which !== finger)
            return;
        if (kind === Type.TOUCH_UPDATE) {
            const [x, y] = e.get_coords();
            if (staying && Math.hypot(x - staying.from[0], y - staying.from[1]) > staying.far)
                moved();
            host.emit('win.move', over(id, e));
            return;
        }
        moved();
        if (kind === Type.TOUCH_END) {
            finger = null;
            host.emit('win.release', {...over(id, e), button: 1});
            letGo();
            // A finger that is up is nowhere.
            host.emit('win.leave', id);
        } else if (kind === Type.TOUCH_CANCEL) {
            finger = null;
            lost();
            host.emit('win.leave', id);
        }
    }
    const BUTTONS = Mod.BUTTON1_MASK | Mod.BUTTON2_MASK | Mod.BUTTON3_MASK;
    const MASK = {1: Mod.BUTTON1_MASK, 2: Mod.BUTTON2_MASK, 3: Mod.BUTTON3_MASK};

    function heard(id, e) {
        switch (e.type()) {
        case Type.ENTER:
            host.emit('win.move', over(id, e));
            // Clutter wants everybody to hear of these two.
            return Clutter.EVENT_PROPAGATE;
        case Type.LEAVE:
            if (!held)
                host.emit('win.leave', id);
            return Clutter.EVENT_PROPAGATE;
        case Type.MOTION:
            host.emit('win.move', over(id, e));
            break;
        case Type.BUTTON_PRESS:
            if (e.get_button() <= 3)
                pressed(id, e, e.get_button());
            break;
        case Type.BUTTON_RELEASE: {
            const b = e.get_button();
            if (b <= 3)
                released(id, e, b, e.get_state() & BUTTONS & ~MASK[b]);
            break;
        }
        case Type.SCROLL:
            wheel(id, e);
            break;
        case Type.TOUCH_BEGIN:
        case Type.TOUCH_UPDATE:
        case Type.TOUCH_END:
        case Type.TOUCH_CANCEL:
            touched(id, e);
            break;
        case Type.KEY_PRESS:
        case Type.KEY_RELEASE:
            return key(id, e);
        case Type.IM_COMMIT:
        case Type.IM_DELETE:
        case Type.IM_PREEDIT:
            writing.process_event(e);
            break;
        default:
            return Clutter.EVENT_PROPAGATE;
        }
        return Clutter.EVENT_STOP;
    }

    // The windows

    function place(page, ...box) {
        const [x, y, w, h] = [0, 1, 2, 3].map(i => sane(box[i]));
        const s = list.reduce((best, q) => x >= q.x && x < q.x + q.w && y >= q.y && y < q.y + q.h ? q : best, list[0]);
        const k = 1 / (s?.scale ?? 1);
        page.set_scale(k, k);
        page.set_position(...toStage(x, y, list));
        page.set_size(Math.max(w, 0), Math.max(h, 0));
    }
    function open({id, kind, x, y, w, h}) {
        if (!(id > 0))
            throw new Error(`${id} is no number for a window`);
        close(id);
        const input = kind === 'input';
        const page = input ? new Page({reactive: true}) : new Clutter.Actor();
        page.hide();
        place(page, x, y, w, h);
        layer.add_child(page);
        host.windows.set(id, {page, kind});
        if (input) {
            page.connect('event', (_a, e) => heard(id, e));
            page.connect('key-focus-in', () => {
                Main.inputMethod.focus_in(writing);
                watch(true);
                host.emit('win.active', [id, true]);
            });
            page.connect('key-focus-out', () => {
                if (writing.is_focused())
                    Main.inputMethod.focus_out();
                watch(false);
                host.emit('win.active', [id, false]);
            });
        }
        return true;
    }
    // A click on the empty desktop is one beside us, but no window comes to the front that would tell.
    let beside = 0;
    function watch(on) {
        if (!on && beside)
            global.stage.disconnect(beside);
        beside = on ? beside || global.stage.connect('captured-event', (_s, e) => {
            const type = e.type();
            if ((type === Clutter.EventType.BUTTON_PRESS || type === Clutter.EventType.TOUCH_BEGIN) && focused() &&
                Main.layoutManager._backgroundGroup?.contains(global.stage.get_event_actor(e)))
                giveBack();
            return Clutter.EVENT_PROPAGATE;
        }) : 0;
    }
    // Somebody has to have the keys after us.
    function giveBack() {
        global.stage.set_key_focus(null);
        global.display.focus_default_window(global.get_current_time());
    }
    function close(id) {
        const w = host.windows.get(id);
        if (!w)
            return;
        const mine = focused() === id;
        if (held?.id === id)
            letGo();
        if (mine)
            giveBack();
        host.windows.delete(id);
        empty(w.page);
    }
    // What hangs in it belongs to the scene, which takes it down itself.
    function empty(page) {
        page.remove_all_children();
        // GNOME's tool for screenshots remembers who had the keys before it, and gives them back when it closes. By then the
        // page may be gone.
        page.grab_key_focus = () => {};
        page.destroy();
    }
    function focus(id) {
        const page = host.windows.get(id)?.page;
        if (!page?.mapped || Main.modalCount > 0)
            return false;
        if (focused() !== id) {
            global.stage.set_key_focus(page);
            // The program before us is no longer the one in front, and is to see that, as it does with any other window.
            global.display.unset_input_focus(global.get_current_time());
        }
        return true;
    }

    // Neither the overview nor a locked session has us in it.
    const seen = () => {
        const on = !Main.overview.visible && !Main.sessionMode.isLocked;
        if (!on && focused())
            global.stage.set_key_focus(null);
        layer.visible = on;
    };
    Main.overview.connectObject('showing', () => {
        if (focused())
            global.stage.set_key_focus(null);
        layer.hide();
    }, 'hidden', seen, layer);
    Main.sessionMode.connectObject('updated', seen, layer);
    // A window that comes to the front has the keys. Mutter leaves them with us until we let go.
    global.display.connectObject('notify::focus-window', () => {
        if (global.display.focus_window && focused())
            global.stage.set_key_focus(null);
    }, layer);
    Main.layoutManager.connectObject('monitors-changed', () => (list = screens()), layer);
    seen();

    return {
        methods: {
            'win.open': open,
            'win.place': ({id, x, y, w, h}) => {
                const page = host.windows.get(id)?.page;
                if (page)
                    place(page, x, y, w, h);
            },
            'win.region': ({id, boxes}) => host.windows.get(id)?.page.setBoxes?.(boxes),
            'win.visible': ({id, on}) => {
                const page = host.windows.get(id)?.page;
                if (!page)
                    return;
                if (!on && focused() === id)
                    giveBack();
                page.visible = on;
            },
            'win.raise': id => {
                const page = host.windows.get(id)?.page;
                if (page)
                    layer.set_child_above_sibling(page, null);
            },
            'win.destroy': close,
            // Only while a button is down, or nothing would ever end it.
            'win.capture': id => {
                if (!id)
                    letGo();
                else if (global.get_pointer()[2] & BUTTONS)
                    hold(id);
            },
            'win.focus': focus,
            'win.focused': focused,
            'win.give_back': () => {
                if (focused())
                    giveBack();
            },
            'win.cursor': text => {
                for (const {page, kind} of host.windows.values()) {
                    if (kind === 'input')
                        page.set_cursor_type(text ? Clutter.CursorType.TEXT : Clutter.CursorType.DEFAULT);
                }
            },
            'win.caret': ({id, x, y, h}) => {
                const page = host.windows.get(id)?.page;
                if (!page || focused() !== id || !writing.is_focused())
                    return;
                const [sx, sy] = page.get_transformed_position();
                const k = page.scale_x;
                writing.set_cursor_location(new Graphene.Rect().init(sx + sane(x) * k, sy + sane(y) * k, Math.max(1, k), sane(h) * k));
            },
            'win.cancel_ime': () => writing.cancel(),
        },
        greeted() {
            list = screens();
        },
        gone() {
            const mine = focused() !== 0;
            letGo();
            moved();
            finger = null;
            turned = 0;
            if (mine)
                giveBack();
            for (const {page} of host.windows.values())
                empty(page);
            host.windows.clear();
        },
        destroy() {
            this.gone();
            watch(false);
            Main.overview.disconnectObject(layer);
            Main.sessionMode.disconnectObject(layer);
            global.display.disconnectObject(layer);
            Main.layoutManager.disconnectObject(layer);
            Main.layoutManager.removeChrome(layer);
            layer.destroy();
        },
    };
}
