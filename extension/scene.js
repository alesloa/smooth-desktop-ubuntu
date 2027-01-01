// The scene: what the program paints, and everything that moves. The program says what there is and where it should
// go; from then on it runs here, at the rate of the screen and without asking back. See docs/PROTOCOL.md.
import GLib from 'gi://GLib';
import {Glass} from './scene/glass.js';
import {forget, rest} from './scene/paint.js';
import {Pictures} from './scene/pictures.js';
import {Things} from './scene/things.js';
import {Looks} from './scene/visual.js';

const seconds = () => GLib.get_monotonic_time() / 1e6;
// No timer of GLib goes further, in milliseconds.
const LONG = 1e9;
// So many bytes of pixels may wait for their batch. More than all screens together have.
const MOST = 256 << 20;

// Calls `step(now)` before each frame for as long as it wants to. It returns when it wants to be called next, in
// seconds; between two frames nothing runs, and nothing at all while everything rests.
class Clock {
    constructor(step) {
        this._step = step;
        this._signal = 0;
        this._timer = 0;
    }

    run() {
        this._sleep();
        this._signal ||= global.stage.connect('before-update', (_s, view) => this._frame(view));
        this._time = null;
        global.stage.schedule_update();
    }

    _frame(view) {
        const now = this._even(view);
        let next = Infinity;
        try {
            next = this._step(now);
        } catch (e) {
            // With the next frame it would come again.
            console.error(e, 'smooth: a frame');
        }
        if (next <= now + 0.02) {
            global.stage.schedule_update();
            return;
        }
        this.stop();
        if (next < Infinity)
            this._timer = GLib.timeout_add(GLib.PRIORITY_HIGH, Math.min(Math.max(1, Math.floor((next - seconds()) * 1000)), LONG), () => {
                this._timer = 0;
                this.run();
                return GLib.SOURCE_REMOVE;
            });
    }

    // Frames are shown at even distances, but this is not called at even distances. What moves by the clock on the
    // wall would tremble, so time goes on by one frame at a time and only leans towards the clock.
    _even(view) {
        const now = seconds();
        const frame = 1 / (view?.get_refresh_rate() || 60);
        const even = this._time === null || view !== this._view ? now : this._time + frame;
        this._view = view;
        this._time = Math.abs(now - even) > frame * 0.9 ? now : even + (now - even) * 0.1;
        return this._time;
    }

    _sleep() {
        if (this._timer)
            GLib.source_remove(this._timer);
        this._timer = 0;
    }
    stop() {
        this._sleep();
        if (this._signal)
            global.stage.disconnect(this._signal);
        this._signal = 0;
        this._view = null;
    }
}

export function make(host) {
    const pageOf = win => host.windows.get(win)?.page ?? null;
    // The root of a tree → the window it hangs in.
    const roots = new Map();
    // A page that comes and goes → what tells us so. Glass is there only while its page is.
    const watched = new Map();
    const pictures = new Pictures();
    const glass = new Glass(id => things.find(id), top => pageOf(roots.get(top)));
    const looks = new Looks(glass, hang);
    const things = new Things(looks);
    const clock = new Clock(now => {
        const next = Math.min(things.step(now), pictures.step(now));
        show();
        return next;
    });
    // Pixels wait for the batch that belongs to them.
    let waiting = new Map();
    let heavy = 0;
    host.takePixels((id, w, h, bytes) => {
        heavy += w * h * 4;
        if (heavy > MOST)
            throw new Error('pixels come and no batch');
        waiting.set(id, [w, h, bytes]);
    });

    function hang(target) {
        const root = target.given.Root;
        const page = pageOf(target.n.Window);
        if (!root || !page)
            return;
        roots.set(root, target.n.Window);
        root.part.actor.get_parent()?.remove_child(root.part.actor);
        // Pictures of windows stay on top.
        page.insert_child_at_index(root.part.actor, 0);
        if (!watched.has(page))
            watched.set(page, [page.connect('notify::visible', show), page.connect('destroy', () => leave(page, target.n.Window))]);
    }
    function leave(page, win) {
        watched.delete(page);
        pictures.show(win, null, 0, [], {}, seconds());
    }
    function show() {
        things.settle();
        glass.aim();
    }
    function upload() {
        const all = waiting;
        waiting = new Map();
        heavy = 0;
        for (const [id, picture] of all) {
            const t = things.find(id);
            if (!t)
                continue;
            try {
                looks.pixels(t, ...picture);
                things.touch(t);
            } catch (e) {
                // Too large for the graphics card, for one.
                host.complain(e, `the pixels of ${id}`);
            }
        }
    }
    function batch(ops) {
        const now = seconds();
        for (const op of ops) {
            try {
                if (op[0] === 'pictures')
                    pictures.show(op[1], pageOf(op[1]), op[2], op[3], op[4], now);
                else
                    things.apply(op, now);
                if (op[0] === 'free')
                    roots.forEach((_w, root) => root.id === op[1] && roots.delete(root));
            } catch (e) {
                host.complain(e, `${JSON.stringify(op)}`.slice(0, 300));
            }
        }
        upload();
        show();
        if (things.moving.size > 0 || pictures.moving)
            clock.run();
    }
    function clear() {
        clock.stop();
        pictures.clear();
        glass.clear();
        things.clear();
        roots.clear();
        watched.forEach((ids, page) => ids.forEach(id => page.disconnect(id)));
        watched.clear();
        waiting.clear();
        heavy = 0;
        rest();
    }

    return {
        methods: {'scene.batch': batch},
        gone: clear,
        destroy() {
            clear();
            forget();
            host.takePixels(null);
        },
    };
}
