// Dragging between Smooth and other programs, and picking a colour from the screen.
//
// What is dragged goes from one Wayland client to another, and an actor of the shell is none. So the program has
// windows without looks (`drop.rs`), which are there only for as long as something is dragged. They are known by the
// process they belong to and by a word in their titles that only the program knows; here they get their places, are
// kept out of every list, never get the keys, and lie above all other windows.
//
// - In: when another program begins to drag, the windows of Smooth that take things step aside for the pointer, and
//   the ones without looks take it in their place, in the same boxes. A program for X11 looks at whole windows only,
//   so there is one for every group of boxes that touch.
// - Out: the button went down on an actor, but only a client under the pointer may begin a drag, and it has to name a
//   press. So its window is put under the pointer, the actor loses its hold on the button, and a second button that
//   no program knows is pressed and let go. The finger of the user stays where it is, and letting go ends the drag.
import Clutter from 'gi://Clutter';
import GLib from 'gi://GLib';
import GObject from 'gi://GObject';
import Meta from 'gi://Meta';
import * as Main from 'resource:///org/gnome/shell/ui/main.js';
import {PickPixel} from 'resource:///org/gnome/shell/ui/screenshot.js';
import Shell from 'gi://Shell';
import {screens, toPixels} from './space.js';

const {BUTTON1_MASK: LEFT, BUTTON2_MASK: MIDDLE, BUTTON3_MASK: RIGHT} = Clutter.ModifierType;
// The last of the numbers a mouse button may have. It is in no mask of pressed buttons.
const NOBODYS = 12;
// How long the window for dragging out may take to come, in milliseconds.
const PATIENCE = 1000;
// The name of the window for dragging out.
const OUT = 'out';

const pressed = mask => (global.get_pointer()[2] & mask) !== 0;

// GNOME's own way to pick a colour, which also says what it sees on the way.
const Loupe = GObject.registerClass(class SmoothLoupe extends PickPixel {
    _init(tell) {
        super._init(new Shell.Screenshot());
        this._tell = tell;
        this._last = null;
        this._watch = global.stage.connect('after-update', () => {
            // What is under a resting pointer may change as well.
            const [x, y] = global.get_pointer();
            this._pickColor(x, y);
        });
        this.connect('captured-event', (_a, e) => {
            if (e.type() !== Clutter.EventType.BUTTON_PRESS || e.get_button() === Clutter.BUTTON_PRIMARY)
                return Clutter.EVENT_PROPAGATE;
            this._grabHelper.ungrab();
            return Clutter.EVENT_STOP;
        });
        this.connect('destroy', () => this.rest());
    }

    rest() {
        if (this._watch)
            global.stage.disconnect(this._watch);
        this._watch = 0;
    }

    // One look at a time. Of the places the pointer went to in the meantime, only the last counts.
    _pickColor(x, y) {
        this._next = [Math.floor(x), Math.floor(y)];
        this._looking ??= this._look().finally(() => (this._looking = null));
        return this._looking;
    }

    async _look() {
        while (this._next && this._watch) {
            const [x, y] = this._next;
            this._next = null;
            // GNOME gives the glass a new position, which counts from the next frame on: until then it sees itself.
            Object.assign(this._previewCursor, {translation_x: x, translation_y: y});
            const [c] = await this._screenshot.pick_color(x, y);
            const seen = c && {at: toPixels(x, y), rgb: c.red << 16 | c.green << 8 | c.blue};
            const text = JSON.stringify(seen);
            if (!seen || text === this._last || !this._watch)
                continue;
            this._last = text;
            this._color = c;
            this._recolorEffect.color = c;
            this._previewCursor.show();
            this._seen = seen;
            this._tell({...seen, taken: false});
        }
    }

    get seen() {
        return this._seen;
    }
});

export function make(host) {
    const dnd = global.backend.get_dnd();
    const bar = Main.layoutManager.panelBox;
    // Windows of Smooth's own that take what is dropped on them, by their numbers.
    const takers = new Set();
    let token = null;
    // The windows without looks that are here, and where they and those to come belong, by their names.
    const covers = new Map();
    const places = new Map();
    // Pages the pointer has to reach through for now.
    const dull = new Set();
    // The last thing told about the boxes; null while nothing comes in.
    let told = null;
    // Something of ours: the window it begins in, and whether it has begun.
    let out = null;
    let loupe = null;
    let device = null;

    // Windows without looks

    const screenAt = (x, y) => screens().find(({l}) => x >= l.x && x < l.x + l.w && y >= l.y && y < l.y + l.h) ?? screens()[0];
    // What the program has to know about one: its corner in pixels, the rest in the units of the stage.
    function cover(name, s, {l, t, r, b}, boxes) {
        places.set(name, [l, t]);
        const [x, y] = toPixels(l, t);
        return {name, x, y, scale: s.scale, w: r - l, h: b - t, boxes: boxes.map(q => [q.l - l, q.t - t, q.r - q.l, q.b - q.t])};
    }
    // Moved as if by the user: whatever else moves a window like these keeps it clear of the top bar.
    function put(name) {
        const w = covers.get(name);
        const at = places.get(name);
        const r = w?.mapped && at && w.get_frame_rect();
        if (r && (r.x !== at[0] || r.y !== at[1]))
            w.move_frame(true, ...at);
    }
    function came(w) {
        if (!token || w.get_client_type() !== Meta.WindowClientType.WAYLAND || w.get_pid() !== host.pid)
            return;
        // This kind is in no list, stays on every workspace, and gets the keys neither when it comes nor by a click.
        w.set_type(Meta.WindowType.DOCK);
        w.hide_from_window_list();
        let name = null;
        w.connectObject('notify::title', () => {
            const [word, what] = (w.get_title() ?? '').split(' ');
            if (word !== token || !places.has(what))
                return;
            name = what;
            covers.set(name, w);
            // Drags from programs for X11 pass over docks, but not over these. They are never clicked.
            if (name !== OUT)
                w.set_type(Meta.WindowType.SPLASHSCREEN);
        }, 'shown', () => {
            if (name) {
                put(name);
                w.make_above();
            }
        // A new size makes GNOME think about the place again.
        }, 'position-changed', () => put(name), 'unmanaged', () => {
            if (covers.get(name) === w)
                covers.delete(name);
            w.disconnectObject(places);
        }, places);
    }

    // For the pointer our own pages are not there.
    function aside(page) {
        if (page.reactive) {
            dull.add(page);
            page.reactive = false;
        }
    }
    function back() {
        for (const page of dull) {
            if ([...host.windows.values()].some(w => w.page === page))
                page.reactive = true;
        }
        dull.clear();
        Shell.util_set_hidden_from_pick(bar, false);
    }

    // In

    // In whole units, because that is what Wayland has.
    function boxesOf(page) {
        const [x, y] = page.get_transformed_position();
        const k = page.scale_x;
        return page._boxes.map(b => ({l: Math.floor(x + b.x1 * k), t: Math.floor(y + b.y1 * k), r: Math.ceil(x + b.x2 * k), b: Math.ceil(y + b.y2 * k)}));
    }
    // Boxes that touch belong together: `l, t, r, b` around them, and themselves.
    function groups(boxes) {
        const all = [];
        for (const box of boxes) {
            let one = {...box, boxes: [box]};
            for (let i; (i = all.findIndex(o => o.l <= one.r && one.l <= o.r && o.t <= one.b && one.t <= o.b)) >= 0;) {
                const [o] = all.splice(i, 1);
                one = {l: Math.min(o.l, one.l), t: Math.min(o.t, one.t), r: Math.max(o.r, one.r), b: Math.max(o.b, one.b), boxes: [...o.boxes, ...one.boxes]};
            }
            all.push(one);
        }
        return all;
    }
    // Tell where things may be dropped, if that has changed.
    function look() {
        const list = [];
        const all = [];
        places.clear();
        for (const id of takers) {
            const page = host.windows.get(id)?.page;
            if (!page?.mapped)
                continue;
            aside(page);
            for (const [i, g] of groups(boxesOf(page)).entries()) {
                all.push(g);
                list.push({win: id, ...cover(`${id}.${i}`, screenAt((g.l + g.r) / 2, (g.t + g.b) / 2), g, g.boxes)});
            }
        }
        const now = JSON.stringify(list);
        if (now !== told) {
            told = now;
            host.emit('drag.over', list);
            // Smooth's pages lie above GNOME's bar, but windows do not.
            const [l, t] = bar.get_transformed_position();
            Shell.util_set_hidden_from_pick(bar, all.some(g => g.l < l + bar.width && g.r > l && g.t < t + bar.height && g.b > t));
            for (const name of covers.keys()) {
                if (places.has(name))
                    put(name);
            }
        }
    }

    // Out

    function give() {
        if (!pressed(LEFT))
            return false;
        forget();
        const s = screenAt(...global.get_pointer());
        const all = {l: s.l.x, t: s.l.y, r: s.l.x + s.l.w, b: s.l.y + s.l.h};
        out = {going: false, timer: GLib.timeout_add_once(GLib.PRIORITY_DEFAULT, PATIENCE, () => {
            out.timer = 0;
            fail();
        })};
        out.watch = global.stage.connect('after-update', reach);
        return cover(OUT, s, all, [all]);
    }
    function forget() {
        if (out?.timer)
            GLib.source_remove(out.timer);
        if (out?.watch)
            global.stage.disconnect(out.watch);
        out = null;
        back();
    }
    function fail() {
        forget();
        host.emit('drag.stop');
    }
    // As soon as the window is under the pointer, the press goes to it.
    function reach() {
        const w = covers.get(OUT);
        if (!w?.mapped || out.going)
            return;
        if (!pressed(LEFT)) {
            fail();
            return;
        }
        for (const {page} of host.windows.values())
            aside(page);
        if (!w.has_pointer()) {
            global.stage.queue_redraw();
            return;
        }
        global.stage.disconnect(out.watch);
        out.watch = 0;
        // Whoever grabs the stage takes the button from the actor it went down on.
        global.stage.grab(Main.layoutManager.dummyCursor).dismiss();
        device ??= global.stage.context.get_backend().get_default_seat().create_virtual_device(Clutter.InputDeviceType.POINTER_DEVICE);
        const now = GLib.get_monotonic_time();
        device.notify_button(now, NOBODYS, Clutter.ButtonState.PRESSED);
        device.notify_button(now, NOBODYS, Clutter.ButtonState.RELEASED);
    }

    const signals = [
        dnd.connect('dnd-enter', () => {
            if (out) {
                out.going = true;
                if (out.timer)
                    GLib.source_remove(out.timer);
                out.timer = 0;
                back();
            } else if (takers.size && host.connected) {
                look();
            }
        }),
        dnd.connect('dnd-position-change', () => {
            if (out?.going) {
                // Any other button means "never mind".
                host.emit(pressed(MIDDLE | RIGHT) ? 'drag.stop' : 'drag.moved');
            } else if (told !== null) {
                look();
            }
        }),
        dnd.connect('dnd-leave', () => {
            if (out)
                forget();
            else
                stop();
        }),
    ];
    // A panel that opens under the pointer takes things too, even if the pointer rests.
    const drawn = global.stage.connect('after-update', () => told !== null && look());
    const created = global.display.connect('window-created', (_d, w) => came(w));

    function stop() {
        if (told === null)
            return;
        told = null;
        back();
        host.emit('drag.over', []);
    }

    async function colour() {
        loupe = new Loupe(seen => host.emit('pick.colour', seen));
        const mine = loupe;
        try {
            const taken = await mine.pickAsync();
            // `seen` is what was told last, and that is what was looked at when it was clicked.
            host.emit('pick.colour', taken && mine.seen ? {...mine.seen, taken: true} : null);
        } catch (e) {
            console.error(e, 'smooth: the colour');
            host.emit('pick.colour', null);
        } finally {
            mine.rest();
            loupe = null;
        }
    }

    return {
        methods: {
            'drag.token': word => (token = word) !== null,
            'drag.accept': id => takers.add(id) !== null,
            'drag.refuse': id => takers.delete(id),
            'drag.out': give,
            // False if somebody is at it already.
            'pick.colour': () => {
                if (loupe)
                    return false;
                colour();
                return true;
            },
        },
        gone() {
            takers.clear();
            token = null;
            forget();
            stop();
            // If the program is still there, it takes them away.
            covers.forEach(w => w.delete(global.display.get_current_time_roundtrip()));
            loupe?._grabHelper.ungrab();
        },
        destroy() {
            this.gone();
            signals.forEach(s => dnd.disconnect(s));
            global.stage.disconnect(drawn);
            global.display.disconnect(created);
            global.display.list_all_windows().forEach(w => w.disconnectObject(places));
            device = null;
        },
    };
}
