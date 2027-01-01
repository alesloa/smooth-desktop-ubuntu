// Live pictures of windows of other programs, on top of everything in a page. The shell paints them from what the
// programs draw anyway, so they are always up to date, and a hidden window shows what it had last.
import Clutter from 'gi://Clutter';
import Cogl from 'gi://Cogl';
import GObject from 'gi://GObject';
import Shell from 'gi://Shell';
import {windowById} from '../windows.js';
import {bezier} from './motion.js';

// The shell makes the picture this effect gets a little larger than the actor, always in the same way.
const MORE = 3;
// Below half its size a window is painted from a smaller copy, or thin lines and letters break. But inside an actor
// with an effect the shell looks only at the scale of that actor. So this one is larger than it looks, and scaled down.
const HALF = 0.49;

const Corners = GObject.registerClass(class SmoothCorners extends Shell.GLSLEffect {
    _init(radius) {
        super._init();
        this._radius = radius;
        this._size = this.get_uniform_location('size');
        this._from = this.get_uniform_location('from');
    }

    vfunc_build_pipeline() {
        this.add_glsl_snippet(Cogl.SnippetHook.FRAGMENT, 'uniform vec4 size; uniform vec4 from;', `
            vec2 p = cogl_tex_coord_in[0].xy * from.zw - from.xy;
            vec2 q = abs(p - size.xy * 0.5) - size.xy * 0.5 + size.z;
            float d = length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - size.z;
            cogl_color_out *= clamp(0.5 - d / size.w, 0.0, 1.0);`, false);
    }

    vfunc_paint_target(node, context) {
        const {width: w, height: h, scale_x: k} = this.actor;
        const px = w / this.actor.get_transformed_extents().size.width / this.actor.get_resource_scale();
        this.set_uniform_float(this._size, 4, [w, h, this._radius / k, px]);
        this.set_uniform_float(this._from, 4, [MORE - 1, MORE - 1, w + MORE, h + MORE]);
        super.vfunc_paint_target(node, context);
    }
});

// How far the glass has got at a part of its time; the same curve as `glass::ease`.
const eased = bezier(0.16, 1, 0.3, 1);
const part = (now, begin, time) => now < begin ? 0 : time > 0 ? eased((now - begin) / time) : 1;

// How large a window is shown. One with nearly the shape of its place fills it and loses a little at the edges, so that
// no strips stay empty beside it. Any other is shown whole, and none is larger than it is.
export function size(w, h, W, H) {
    const fit = Math.min(W / w, H / h), fill = Math.max(W / w, H / h);
    return fill <= 1 && fill <= fit * 1.3 ? fill : Math.min(fit, 1);
}

// Where something is between places with a speed each, `[seconds, x, y, vx, vy]`; at its goal after the last.
export function along(steps, t) {
    const i = steps.findIndex(s => s[0] > t);
    if (i < 1)
        return i === 0 ? steps[0].slice(1, 3) : [0, 0];
    const [a, b] = [steps[i - 1], steps[i]];
    const h = b[0] - a[0], u = (t - a[0]) / h;
    return [1, 2].map(k => {
        const [p, q, v, w] = [a[k], b[k], a[k + 2] * h, b[k + 2] * h];
        return p + u * (v + u * (3 * (q - p) - 2 * v - w + u * (v + w - 2 * (q - p))));
    });
}

class Picture {
    constructor(page, id, at, radius, scale) {
        this.id = id;
        this.at = at;
        const win = windowById(id);
        const source = win?.get_compositor_private();
        const frame = win?.get_frame_rect();
        if (!source || frame.width <= 0 || frame.height <= 0)
            return;
        // In the middle of its place, on whole pixels; what is larger than that is cut off on both sides.
        const [w, h] = [frame.width * scale, frame.height * scale];
        const k = size(w, h, at[2], at[3]);
        const [W, H] = [Math.round(Math.min(w * k, at[2])), Math.round(Math.min(h * k, at[3]))];
        this._inside = [Math.round(at[0] + (at[2] - W) / 2) - at[0], Math.round(at[1] + (at[3] - H) / 2) - at[1]];
        const less = Math.min(k / HALF, 1);
        const [L, M] = [Math.ceil(W / k / scale * less), Math.ceil(H / k / scale * less)];
        this.actor = new Clutter.Actor({width: L, height: M, clip_to_allocation: true});
        this._small = [W / L, H / M];
        this._clone = new Clutter.Clone({source});
        // Its shadow and the invisible edges for the pointer stay outside.
        const buffer = win.get_buffer_rect();
        const [x, y] = [(frame.width - W / k / scale) / 2, (frame.height - H / k / scale) / 2];
        this._clone.set_scale(less, less);
        this._clone.set_position((buffer.x - frame.x - x) * less, (buffer.y - frame.y - y) * less);
        this.actor.add_child(this._clone);
        if (radius > 0)
            this.actor.add_effect(new Corners(radius));
        this._source = source;
        this._gone = source.connect('destroy', () => {
            this._source = null;
            this.drop();
        });
        page.add_child(this.actor);
    }

    // Starting over would make it blink, so one that has only moved is moved.
    same(id, at) {
        return this.id === id && Math.abs(this.at[2] - at[2]) < 1.5 && Math.abs(this.at[3] - at[3]) < 1.5;
    }
    // `zoom`: `[x, y, size, seconds]`, the point out of which it opens and from which part of its size.
    come(now, {wait = 0, time = 0, zoom}) {
        this._from = now + wait;
        this._time = time;
        this._zoom = zoom;
        this._begin = now;
    }
    // It may not have come all the way yet.
    go(now, time, zoom) {
        this._seen = this._opacity;
        this._leave = now;
        this._time = time;
        this._zoom = zoom ? [...zoom, time] : null;
    }
    // Where it is at that time, `by` away from its place. Returns whether it still moves, or null when it has gone.
    step(now, by) {
        if (!this.actor)
            return null;
        const going = this._leave !== undefined;
        if (going && now >= this._leave + this._time)
            return null;
        const u = part(now, going ? this._leave : this._from, this._time);
        this._opacity = going ? this._seen * (1 - u) : u;
        const [cx, cy, k, time] = this._zoom ?? [0, 0, 1, 0];
        const v = part(now, going ? this._leave : this._begin, time);
        const z = going ? 1 + (k - 1) * v : k + (1 - k) * v;
        const [x, y] = [this.at[0] + this._inside[0], this.at[1] + this._inside[1]];
        this.actor.opacity = Math.round(this._opacity * 255);
        this.actor.set_position(by[0] + cx + (x - cx) * z, by[1] + cy + (y - cy) * z);
        this.actor.set_scale(this._small[0] * z, this._small[1] * z);
        return going || u < 1 || v < 1;
    }
    drop() {
        this._source?.disconnect(this._gone);
        this._source = null;
        this.actor?.destroy();
        this.actor = null;
    }
}

const numbers = (list, n) => Array.isArray(list) && list.length === n && list.every(Number.isFinite);

export class Pictures {
    constructor() {
        this._pages = new Map();
    }
    get moving() {
        return [...this._pages.values()].some(p => p.moving);
    }

    // Exactly these windows at these places: `[window, x, y, w, h]` each. `how` they come, and the ones before them go.
    show(win, page, radius, list, how, now) {
        const all = this._pages.get(win) ?? {shown: [], going: [], to: [0, 0], from: [0, 0], steps: [], begin: 0};
        this._pages.delete(win);
        how ??= {};
        list = (list ?? []).filter(p => numbers(p, 5) && p[3] >= 1 && p[4] >= 1);
        const old = all.shown.filter(p => p.actor && p.actor.get_parent() === page);
        all.shown.filter(p => !old.includes(p)).forEach(p => p.drop());
        if (numbers(how.zoom, 4))
            all.from = how.zoom.slice(0, 2);
        const come = {wait: how.wait, time: how.time, zoom: numbers(how.zoom, 4) ? how.zoom : null};
        all.shown = !page ? [] : list.map(([id, ...at]) => {
            const i = old.findIndex(p => p.same(id, at));
            if (i < 0) {
                const p = new Picture(page, id, at, radius, 1 / page.scale_x);
                p.come(now, come);
                return p;
            }
            const [p] = old.splice(i, 1);
            p.at = at;
            page.set_child_above_sibling(p.actor, null);
            return p;
        }).filter(p => p.actor);
        // Those on their way out travel along with the glass.
        if (numbers(how.to, 2)) {
            const by = [how.to[0] - all.to[0], how.to[1] - all.to[1]];
            for (const p of [...old, ...all.going])
                p.at = [p.at[0] + by[0], p.at[1] + by[1], p.at[2], p.at[3]];
            all.to = how.to;
            all.steps = (how.steps ?? []).filter(s => numbers(s, 5));
            all.begin = now;
        }
        const fades = page && how.out > 0;
        for (const p of old) {
            if (fades)
                p.go(now, how.out, Number.isFinite(how.size) ? [...all.from, how.size] : null);
            else
                p.drop();
        }
        if (fades) {
            all.going.push(...old);
        } else if (how.out === undefined) {
            all.going.forEach(p => p.drop());
            all.going = [];
        }
        if (all.shown.length + all.going.length > 0) {
            this._pages.set(win, all);
            this._step(win, all, now);
        }
    }

    _step(win, all, now) {
        const t = now - all.begin;
        const by = along(all.steps, t);
        all.moving = all.steps.length > 0 && t < all.steps.at(-1)[0];
        for (const p of all.shown)
            all.moving = p.step(now, by) || all.moving;
        all.going = all.going.filter(p => {
            if (p.step(now, by))
                return true;
            p.drop();
            return false;
        });
        all.moving ||= all.going.length > 0;
        if (all.shown.length + all.going.length === 0)
            this._pages.delete(win);
    }
    // Move everything to where it is at that time. Returns when there is something to do again.
    step(now) {
        for (const [win, all] of this._pages) {
            if (all.moving)
                this._step(win, all, now);
        }
        return this.moving ? now : Infinity;
    }

    clear() {
        for (const {shown, going} of this._pages.values())
            [...shown, ...going].forEach(p => p.drop());
        this._pages.clear();
    }
}
