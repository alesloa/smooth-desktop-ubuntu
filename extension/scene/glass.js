// What is behind the glass, blurred while it changes.
//
// At the very bottom of a page lies something nobody sees, which copies what the screen shows at that moment: the
// desktop and the windows, nothing of ours. GNOME repaints only what has changed, and outside of that the screen
// still shows our glass from the last time. So only the repainted part is copied, the rest is kept from before.
import GLib from 'gi://GLib';
import Mtk from 'gi://Mtk';
import {Haze, Sheet, added, sight} from './paint.js';
import {Look} from './visual.js';

// How far the system's own glass spreads what is behind, in pixels at 100 %: the acrylic of Windows.
const SPREAD = 30;
// What a bell curve still takes from.
const REACH = 2.7;
// The place of the copy moves in steps, so that a small movement needs no new one and nothing shimmers.
const STEP = 64;

const rectangle = new Mtk.Rectangle();
const LIVE = new Set(['effect', 'host', 'below']);
const source = b => b?.kind === 'effect' ? b.given.Source : b;

// One visual with a live brush.
class Behind {
    constructor(t, page, later) {
        this.t = t;
        this.page = page;
        this._later = later;
        this.haze = new Haze();
        this._desk = new Sheet();
        // The same with what is ours below it, for glass that lies on glass.
        this._ours = null;
        this._full = false;
        this.box = null;
        this.actor = new Look(this);
        page.insert_child_at_index(this.actor, 0);
        const brush = t.given.Brush;
        const below = source(brush);
        this._root = below.kind === 'below' ? below.n.Visual : 0;
        this._sigma = this._root ? brush.n.Sigma : SPREAD;
    }

    extent() {
        const b = this.box;
        return b && [b.x, b.y, b.x + b.w, b.y + b.h];
    }

    // Look at the place where the visual is now.
    aim(rect, root) {
        this.rect = rect;
        if (!this._root)
            this._sigma = SPREAD / this.page.scale_x;
        const reach = Math.ceil(this._sigma * REACH);
        const down = (v, most) => Math.min(Math.max(Math.floor((v - reach) / STEP) * STEP, 0), most);
        const up = (v, most) => Math.min(Math.max(Math.ceil((v + reach) / STEP) * STEP, 0), most);
        // Behind what reaches beyond all screens there is nothing to see.
        const {x: px, y: py, scale_x: k} = this.page;
        const width = Math.min(this.page.width, Math.floor((global.stage.width - px) / k));
        const height = Math.min(this.page.height, Math.floor((global.stage.height - py) / k));
        const [x, y] = [down(rect[0], width), down(rect[1], height)];
        const box = {x, y, w: up(rect[2], width) - x, h: up(rect[3], height) - y};
        if (box.w <= 0 || box.h <= 0)
            return;
        if (this._root)
            root.part.before = fb => this._over(fb);
        const was = this.box;
        if (was && was.x === box.x && was.y === box.y && was.w === box.w && was.h === box.h)
            return;
        this.box = box;
        this._full = this.broken = false;
        this.actor.invalidate_paint_volume();
        this.actor.queue_redraw();
    }

    // At the bottom of the page.
    paint(fb, context) {
        const {box} = this;
        if (!box)
            return;
        const s = sight(fb, this.page);
        const [w, h] = [Math.round(box.w * s.k), Math.round(box.h * s.k)];
        if (!this._desk.fit(w, h) || this._w !== w || this._h !== h)
            this._full = false;
        [this._w, this._h] = [w, h];
        const region = context.get_redraw_clip();
        const whole = this._covers(region, [box.x, box.y, box.x + box.w, box.y + box.h]);
        this._full ||= whole;
        if (!this._full) {
            this._later(this, true);
            return;
        }
        this._parts = this._fresh(region, s, w, h);
        this._copy(fb, s, this._desk);
        if (this._root) {
            if (!whole)
                this._later(this, true);
            return;
        }
        this.haze.blur(this._desk, w, h, box, this._sigma * s.k);
        // What has changed spreads further than what is repainted.
        if (!whole && !this._covers(region, this.rect))
            this._later(this, false);
    }

    // Below the visual that has the glass, above everything of ours that it lies on.
    _over(fb) {
        const {box, _w: w, _h: h} = this;
        if (!box || !this._parts || !this._full)
            return;
        const s = sight(fb, this.page);
        this._ours ??= new Sheet();
        if (!this._ours.fit(w, h))
            this._parts = [[0, 0, w, h]];
        this._copy(fb, s, this._ours);
        this._parts = null;
        this.haze.blur(added(this._desk, this._ours, w, h), w, h, box, this._sigma * s.k);
    }

    _copy(fb, s, to) {
        const [x, y] = [Math.round(this.box.x * s.k + s.x), Math.round(this.box.y * s.k + s.y)];
        // What was painted so far may still wait for its turn.
        fb.flush();
        for (const [x0, y0, x1, y1] of this._parts)
            fb.blit(to.fb, x + x0, y + y0, x0, y0, x1 - x0, y1 - y0);
    }

    // Whether all of a box of the page is being repainted, as far as it is on the page and on a screen.
    _covers(region, [x0, y0, x1, y1]) {
        if (!region)
            return true;
        const {x, y, scale_x: k, width, height} = this.page;
        const [l, t] = [Math.max(Math.ceil(x + Math.max(x0, 0) * k - 0.01), 0), Math.max(Math.ceil(y + Math.max(y0, 0) * k - 0.01), 0)];
        const [r, b] = [Math.min(Math.floor(x + Math.min(x1, width) * k + 0.01), global.stage.width), Math.min(Math.floor(y + Math.min(y1, height) * k + 0.01), global.stage.height)];
        if (r <= l || b <= t)
            return true;
        [rectangle.x, rectangle.y, rectangle.width, rectangle.height] = [l, t, r - l, b - t];
        return region.contains_rectangle(rectangle) === Mtk.RegionOverlap.IN;
    }

    // What is being repainted of the box, in pixels of the copy.
    _fresh(region, s, w, h) {
        if (!region)
            return [[0, 0, w, h]];
        const {x: px, y: py, scale_x: k} = this.page;
        const {box} = this;
        const all = [];
        // The only way to read a region that does not bring the shell down: rectangles that a function
        // returns by value are not for JavaScript.
        const each = new Mtk.RegionIterator();
        for (each.init(region); !each.at_end(); each.next()) {
            const r = each.rectangle;
            const [rx, ry, rw, rh] = [r.x, r.y, r.width, r.height];
            // Whole pixels only. A tiny bit is lost where numbers are not exact.
            const at = (v, page, from) => ((v - page) / k - from) * s.k;
            const x0 = Math.max(Math.ceil(at(rx, px, box.x) - 0.01), 0), y0 = Math.max(Math.ceil(at(ry, py, box.y) - 0.01), 0);
            const x1 = Math.min(Math.floor(at(rx + rw, px, box.x) + 0.01), w), y1 = Math.min(Math.floor(at(ry + rh, py, box.y) + 0.01), h);
            if (x1 > x0 && y1 > y0)
                all.push([x0, y0, x1, y1]);
        }
        return all;
    }

    drop() {
        this.actor.drop();
        this.haze.free();
        this._desk.free();
        this._ours?.free();
    }
}

export class Glass {
    // `find(id)`: the thing with that number, `page(target)`: where its tree hangs.
    constructor(find, page) {
        this._find = find;
        this._page = page;
        this._all = new Map();
        this._live = new Set();
        // Glass that needs another time → whether all that it takes from has to be painted for it.
        this._again = new Map();
        this._idle = 0;
    }

    // Something has got another brush.
    look(t) {
        const users = t.visual ? [t] : [...t.users];
        for (const u of users) {
            if (!u.visual)
                continue;
            this._leave(u);
            const b = u.given.Brush;
            if (LIVE.has(b?.kind) && source(b))
                this._live.add(u);
            else
                this._live.delete(u);
        }
    }
    forget(t) {
        this._leave(t);
        this._live.delete(t);
    }
    _leave(t) {
        const b = this._all.get(t);
        if (!b)
            return;
        this._all.delete(t);
        this._again.delete(b);
        t.part.live = null;
        const root = this._find(b._root);
        if (root?.part)
            root.part.before = null;
        b.drop();
    }

    // After everything has moved: look where the glass is now. What cannot be seen costs nothing.
    aim() {
        for (const t of this._live) {
            const {seen, top} = shown(t);
            const page = seen ? this._page(top) : null;
            const rect = page?.visible ? place(t) : null;
            let b = this._all.get(t);
            if (b && (!rect || b.page !== page || b.actor.get_parent() !== page)) {
                this._leave(t);
                b = null;
            }
            if (!rect)
                continue;
            if (!b) {
                b = new Behind(t, page, (g, all) => this._later(g, all));
                this._all.set(t, b);
                t.part.live = b;
            }
            b.aim(rect, this._find(b._root));
        }
    }

    // While it is being painted nothing can ask for another time.
    _later(behind, all) {
        this._again.set(behind, all || this._again.get(behind) === true);
        this._idle ||= GLib.idle_add(GLib.PRIORITY_HIGH_IDLE, () => {
            this._idle = 0;
            this._gather();
            for (const [b, all] of this._again)
                (all ? b.actor : b.t.part.actor).queue_redraw();
            this._again.clear();
            return GLib.SOURCE_REMOVE;
        });
    }

    // Glass takes from what lies around it. Painted one after the other, two neighbours would wake each other for
    // ever, so all that touch are painted at the same time.
    _gather() {
        for (const [b] of this._again) {
            for (const o of this._all.values()) {
                if (!this._again.has(o) && o.page === b.page && touch(o.box, b.box))
                    this._again.set(o, o._root !== 0);
            }
        }
    }

    clear() {
        for (const t of [...this._all.keys()])
            this._leave(t);
        this._live.clear();
        this._again.clear();
        if (this._idle)
            GLib.source_remove(this._idle);
        this._idle = 0;
    }
}

const touch = (a, b) => a && b && a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h;

function shown(t) {
    let top = t;
    for (let v = t; v; v = v.parent) {
        if (!v.n.IsVisible || v.n.Opacity <= 0)
            return {seen: false, top: null};
        top = v;
    }
    return {seen: true, top};
}
// The box of a visual on the page.
function place(t) {
    const w = t.part.way();
    const [W, H] = [t.n['Size.X'] * w.sx, t.n['Size.Y'] * w.sy];
    return W > 0 && H > 0 ? [w.tx, w.ty, w.tx + W, w.ty + H] : null;
}
