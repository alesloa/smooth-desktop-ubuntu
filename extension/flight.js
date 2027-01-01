// Windows that run into the bar when they are put away or closed, and come out of it again. And the one somebody only
// points at: it is shown whole, while it stays where it is.
//
// GNOME has an animation of its own for that. While ours is wanted its handlers are blocked, and what we do not do goes
// to them by hand. So all it knows about windows stays right, and when we are gone it is as it was.
import Clutter from 'gi://Clutter';
import Cogl from 'gi://Cogl';
import GObject from 'gi://GObject';
import Meta from 'gi://Meta';
import Mtk from 'gi://Mtk';
import Shell from 'gi://Shell';
import St from 'gi://St';
import * as Main from 'resource:///org/gnome/shell/ui/main.js';
import {screenByIndex, toStage} from './space.js';
import {windowById} from './windows.js';

const NAME = 'smooth-flow';
// How long a window takes to the bar, in milliseconds.
const WAY = 360;
// How long and how thick a line of it is when it arrives.
const END = [10, 2];
// The next window counts for so long, in milliseconds: some programs take their time.
const PATIENCE = 12000;
// To put away all windows at once is no moment for a show.
const MOST = 2;
// X11 windows have their shadow around what belongs to them, all others inside.
const SHADOW = 32;
// The shell makes the picture an effect gets a little larger than the actor; the same in `scene/pictures.js`.
const MORE = 3;

// Everything is seen from the bar: along it, and towards it. All lines of the window go there at the same pace, slowly
// first, then fast, then slowly. They get narrow on the way, and the ones next to the bar do that first. Every point of
// the screen asks back which point of the window has come there.
const FLOW = `
    vec2 p = cogl_tex_coord_in[0].xy * from.zw - from.xy;
    vec2 g = goal.xy;
    vec4 b = place;
    if (upright > 0.5) {
        p = p.yx;
        g = g.yx;
        b = b.yxwz;
    }
    float k = goal.z;
    float deep = mix(b.w, ${END[1].toFixed(1)}, k);
    float u = (p.y - mix(b.y, g.y, k)) / deep;
    float s = clamp(k + k * (1.0 - k) * ((goal.w > 0.5 ? u : 1.0 - u) - 0.5), 0.0, 1.0);
    float wide = mix(b.z, ${END[0].toFixed(1)}, s);
    float t = (p.x - mix(b.x, g.x - ${(END[0] / 2).toFixed(1)}, s)) / wide;
    vec2 q = b.xy + vec2(t, u) * b.zw;
    // What is squeezed is mixed from several points, or thin lines would flicker.
    vec2 far = max(b.zw / vec2(wide, deep) - 1.0, 0.0);
    vec4 c = vec4(0.0);
    for (int i = 0; i < 4; i++) {
        vec2 o = q + far * (vec2(float(i), i < 2 ? float(i) * 2.0 : float(i) * 2.0 - 3.0) / 3.0 - 0.5) * vec2(1.0, 0.75);
        o = clamp(o, b.xy + 0.5, b.xy + b.zw - 0.5);
        c += texture2D(cogl_sampler0, ((upright > 0.5 ? o.yx : o) + from.xy) / from.zw) * 0.25;
    }
    cogl_color_out = c * clamp(min(t, 1.0 - t) * wide + 0.5, 0.0, 1.0) * clamp(min(u, 1.0 - u) * deep + 0.5, 0.0, 1.0);`;

const Flow = GObject.registerClass({
    Properties: {
        // 0: the window is at its place. 1: it is in the bar.
        'at': GObject.ParamSpec.double('at', null, null, GObject.ParamFlags.READWRITE, 0, 1, 0),
    },
}, class SmoothFlow extends Shell.GLSLEffect {
    _init(flight) {
        super._init();
        this._flight = flight;
        this._at = 0;
        this._uniforms = ['from', 'place', 'goal', 'upright'].map(n => this.get_uniform_location(n));
    }

    get at() {
        return this._at;
    }
    set at(v) {
        this._at = v;
        this._flight.lay();
        // It melts into the bar, and does not stay there as a line.
        this.actor?.set_opacity(Math.round(Math.min((1 - v) / 0.25, 1) * 255));
        this.queue_repaint();
        this.notify('at');
    }

    vfunc_build_pipeline() {
        this.add_glsl_snippet(Cogl.SnippetHook.FRAGMENT, 'uniform vec4 from; uniform vec4 place; uniform vec4 goal; uniform float upright;', `${FLOW}
            cogl_color_out *= cogl_color_in.a;`, true);
    }

    vfunc_paint_target(node, context) {
        const {width: w, height: h} = this.actor;
        const {place, goal, edge} = this._flight;
        const [from, where, to, upright] = this._uniforms;
        this.set_uniform_float(from, 4, [MORE - 1, MORE - 1, w + MORE, h + MORE]);
        this.set_uniform_float(where, 4, place);
        this.set_uniform_float(to, 4, [...goal, this._at * this._at * (3 - 2 * this._at), edge === 'bottom' || edge === 'right' ? 1 : 0]);
        this.set_uniform_float(upright, 1, [edge === 'left' || edge === 'right' ? 1 : 0]);
        super.vfunc_paint_target(node, context);
    }
});

// A window on its way: a live copy of it, while the window itself is out of sight. So GNOME may be done with it at once,
// and it can turn round at any time.
class Flight {
    constructor(actor, {at, edge}, from, over) {
        this._source = actor;
        this._over = over;
        this._end = at;
        this.edge = edge;
        this._clone = new Clutter.Clone({source: actor});
        this._show = new Clutter.Actor({clip_to_allocation: true});
        this._show.add_child(this._clone);
        this._gone = actor.connect('destroy', () => this.stop());
        global.window_group.insert_child_above(this._show, actor);
        actor.set_opacity(0);
        this.lay();
        this._flow = new Flow(this);
        this._show.add_effect_with_name(NAME, this._flow);
        this._flow.at = from;
    }

    // The copy reaches from the place of the window to the bar. The window may still change its place.
    lay() {
        const w = this._source?.meta_window;
        if (!w)
            return;
        const more = w.get_client_type() === Meta.WindowClientType.X11 ? SHADOW : 0;
        const b = w.get_buffer_rect();
        const [x, y, width, height] = [b.x - more, b.y - more, b.width + more * 2, b.height + more * 2];
        const [gx, gy] = this._end;
        const [l, t] = [Math.floor(Math.min(x, gx - END[0])), Math.floor(Math.min(y, gy - END[0]))];
        const [r, d] = [Math.ceil(Math.max(x + width, gx + END[0])), Math.ceil(Math.max(y + height, gy + END[0]))];
        this._show.set_position(l, t);
        this._show.set_size(r - l, d - t);
        this._clone.set_position(b.x - l, b.y - t);
        this.place = [x - l, y - t, width, height];
        this.goal = [gx - l, gy - t];
    }

    // To 0 or 1, from wherever it is.
    go(to) {
        this.to = to;
        const show = this._show;
        show.remove_transition(`@effects.${NAME}.at`);
        show.ease_property(`@effects.${NAME}.at`, to, {
            duration: WAY * Math.max(Math.abs(to - this._flow.at), 0.05),
            mode: Clutter.AnimationMode.LINEAR,
            onComplete: () => this.stop(),
        });
    }

    stop() {
        const source = this._source;
        if (!source)
            return;
        this._source = null;
        source.disconnect(this._gone);
        source.set_opacity(255);
        this._show.destroy();
        this._over();
    }
}

export function make(host) {
    const shell = global.window_manager;
    // The actor of a window → its flight.
    const flights = new Map();
    let comes = null;

    // Where a window goes to: the middle of its home, and the edge that is at.
    function goalOf(w, box = host.homeOf(w)) {
        if (!box || !w)
            return null;
        const [x, y] = [box.x + box.width / 2, box.y + box.height / 2];
        const s = screenByIndex(global.display.get_monitor_index_for_rect(new Mtk.Rectangle(box))) ?? screenByIndex(w.get_monitor());
        if (!s)
            return null;
        const {l} = s;
        const far = {bottom: l.y + l.h - y, top: y - l.y, left: x - l.x, right: l.x + l.w - x};
        const edge = host.edgeOf(s.id) ?? Object.keys(far).reduce((a, b) => far[b] < far[a] ? b : a);
        return {at: [x, y], edge};
    }
    // Off it goes. One that is on its way already turns round where it is.
    function fly(actor, goal, to, over = () => {}) {
        let flight = flights.get(actor);
        if (!flight) {
            flight = new Flight(actor, goal, 1 - to, () => {
                flights.delete(actor);
                over();
            });
            flights.set(actor, flight);
        }
        flight.go(to);
    }
    const may = actor => St.Settings.get().enable_animations && Main.wm._shouldAnimate() && !Main.wm._skippedActors.has(actor) &&
        actor.get_texture() && (flights.has(actor) || flights.size < MOST);

    // What GNOME calls it → how it does that, and how we do. `false`: not this time.
    const EVENTS = {
        minimize: [(s, a) => Main.wm._minimizeWindow(s, a), actor => {
            const goal = goalOf(actor.meta_window);
            if (!goal)
                return false;
            fly(actor, goal, 1);
            shell.completed_minimize(actor);
            return true;
        }],
        unminimize: [(s, a) => Main.wm._unminimizeWindow(s, a), actor => {
            const goal = goalOf(actor.meta_window);
            if (!goal)
                return false;
            fly(actor, goal, 0);
            shell.completed_unminimize(actor);
            return true;
        }],
        destroy: [(s, a) => Main.wm._destroyWindow(s, a), actor => {
            const w = actor.meta_window;
            const goal = w.minimized ? null : goalOf(w);
            if (!goal)
                return false;
            flights.get(actor)?.stop();
            w.disconnectObject(actor);
            fly(actor, goal, 1, () => shell.completed_destroy(actor));
            return true;
        }],
        map: [(s, a) => Main.wm._mapWindow(s, a), actor => {
            const w = actor.meta_window;
            if (!comes || w.get_window_type() !== Meta.WindowType.NORMAL || w.get_transient_for() || w.is_skip_taskbar())
                return false;
            const {box, until} = comes;
            comes = null;
            const goal = Date.now() < until ? goalOf(w, box) : null;
            if (!goal)
                return false;
            // GNOME does with a new window what it has to, all but the show.
            Main.wm.skipNextEffect(actor);
            Main.wm._mapWindow(shell, actor);
            fly(actor, goal, 0);
            return true;
        }],
    };

    let blocked = null;
    function genie(on) {
        if (on === (blocked !== null))
            return;
        if (!on) {
            for (const [theirs, ours] of blocked) {
                shell.disconnect(ours);
                GObject.signal_handler_unblock(shell, theirs);
            }
            blocked = null;
            comes = null;
            [...flights.values()].forEach(f => f.stop());
            return;
        }
        blocked = [];
        for (const [name, [theirs, ours]] of Object.entries(EVENTS)) {
            // GNOME is the first who listens for it.
            const id = GObject.signal_handler_find(shell, {signalId: name});
            if (!id)
                continue;
            GObject.signal_handler_block(shell, id);
            blocked.push([id, shell.connect(name, (_s, actor) => {
                let done = false;
                try {
                    done = may(actor) && ours(actor);
                } catch (e) {
                    console.error(e, `smooth: ${name}`);
                }
                if (done)
                    return;
                flights.get(actor)?.stop();
                theirs(shell, actor);
            })]);
        }
    }

    // The window that is shown whole: `{id, clone, source, gone, ms}`.
    let seen = null;
    const fading = new Set();
    function peek(p) {
        const w = windowById(p?.w);
        const source = w?.get_compositor_private();
        if (seen && seen.id === p?.w)
            return;
        const ms = Number.isFinite(p?.ms) ? Math.max(p.ms, 0) : seen?.ms ?? 0;
        if (seen) {
            const {clone} = seen;
            seen = null;
            fading.add(clone);
            clone.ease({opacity: 0, duration: ms, mode: Clutter.AnimationMode.EASE_OUT_QUAD, onStopped: () => clone.destroy()});
        }
        if (!source)
            return;
        // Where it is or would come back to. One on another workspace has a place as well.
        const {x, y} = w.get_buffer_rect();
        const clone = new Clutter.Clone({source, x, y, opacity: 0});
        // The clone holds on to what it shows, but there is nothing in it once the window is gone.
        source.connectObject('destroy', () => clone.destroy(), clone);
        clone.connect('destroy', () => {
            source.disconnectObject(clone);
            fading.delete(clone);
            if (seen?.clone === clone)
                seen = null;
        });
        host.layer.insert_child_at_index(clone, 0);
        clone.ease({opacity: 255, duration: ms, mode: Clutter.AnimationMode.EASE_OUT_QUAD});
        seen = {id: p.w, clone, ms};
    }

    return {
        methods: {
            'wins.genie': on => genie(on === true),
            'wins.comes': box => {
                if (!Array.isArray(box) || box.length !== 4 || !box.every(Number.isFinite)) {
                    comes = null;
                    return;
                }
                const [[x, y], [r, b]] = [toStage(box[0], box[1]), toStage(box[0] + box[2], box[1] + box[3])];
                comes = {box: {x, y, width: r - x, height: b - y}, until: Date.now() + PATIENCE};
            },
            'wins.peek': peek,
        },
        gone() {
            genie(false);
            seen?.clone.destroy();
            [...fading].forEach(c => c.destroy());
        },
        destroy() {
            this.gone();
        },
    };
}
