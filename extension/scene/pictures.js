// Live pictures of windows of other programs, on top of everything in a page. The shell paints them from what the
// programs draw anyway, so they are always up to date, and a hidden window shows what it had last.
import Clutter from 'gi://Clutter';
import Cogl from 'gi://Cogl';
import GObject from 'gi://GObject';
import Shell from 'gi://Shell';
import {windowById} from '../windows.js';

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

class Picture {
    constructor(page, id, at, radius, scale) {
        this.id = id;
        this.at = at;
        const win = windowById(id);
        const source = win?.get_compositor_private();
        const frame = win?.get_frame_rect();
        if (!source || frame.width <= 0 || frame.height <= 0)
            return;
        // As large as the window at the most, in the middle of its place, on whole pixels.
        const [w, h] = [frame.width * scale, frame.height * scale];
        const k = Math.min(at[2] / w, at[3] / h, 1);
        const [W, H] = [Math.round(w * k), Math.round(h * k)];
        this._inside = [Math.round(at[0] + (at[2] - W) / 2) - at[0], Math.round(at[1] + (at[3] - H) / 2) - at[1]];
        const [L, M] = [[W, frame.width], [H, frame.height]].map(([to, from]) => Math.min(Math.ceil(to / scale / HALF), from));
        this.actor = new Clutter.Actor({width: L, height: M, scale_x: W / L, scale_y: H / M, clip_to_allocation: true});
        this._clone = new Clutter.Clone({source});
        // Its shadow and the invisible edges for the pointer stay outside.
        const buffer = win.get_buffer_rect();
        this._clone.set_scale(L / frame.width, M / frame.height);
        this._clone.set_position((buffer.x - frame.x) * L / frame.width, (buffer.y - frame.y) * M / frame.height);
        this.actor.add_child(this._clone);
        if (radius > 0)
            this.actor.add_effect(new Corners(radius));
        this._source = source;
        this._gone = source.connect('destroy', () => {
            this._source = null;
            this.drop();
        });
        this.move(at);
        page.add_child(this.actor);
    }

    // Starting over would make it blink, so one that has only moved is moved.
    same(id, at) {
        return this.id === id && Math.abs(this.at[2] - at[2]) < 1.5 && Math.abs(this.at[3] - at[3]) < 1.5;
    }
    move(at) {
        this.at = at;
        this.actor?.set_position(at[0] + this._inside[0], at[1] + this._inside[1]);
    }
    drop() {
        this._source?.disconnect(this._gone);
        this._source = null;
        this.actor?.destroy();
        this.actor = null;
    }
}

export class Pictures {
    constructor() {
        this._pages = new Map();
    }

    // Exactly these windows at these places: `[window, x, y, w, h]` each.
    show(win, page, radius, list) {
        const old = this._pages.get(win) ?? [];
        this._pages.delete(win);
        list = (list ?? []).filter(p => p.length === 5 && p.every(Number.isFinite) && p[3] >= 1 && p[4] >= 1);
        if (page && list.length > 0) {
            this._pages.set(win, list.map(([id, ...at]) => {
                const i = old.findIndex(p => p.actor?.get_parent() === page && p.same(id, at));
                if (i < 0)
                    return new Picture(page, id, at, radius, 1 / page.scale_x);
                const [p] = old.splice(i, 1);
                p.move(at);
                page.set_child_above_sibling(p.actor, null);
                return p;
            }).filter(p => p.actor));
        }
        for (const p of old)
            p.drop();
    }

    clear() {
        for (const list of this._pages.values())
            list.forEach(p => p.drop());
        this._pages.clear();
    }
}
