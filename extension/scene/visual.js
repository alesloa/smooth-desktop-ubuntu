// How the things look: one actor for each visual, which paints itself. Actors have no size of their own and nothing
// is ever laid out; where they are is only a transformation, which costs little to change with every frame.
import Clutter from 'gi://Clutter';
import Cogl from 'gi://Cogl';
import GObject from 'gi://GObject';
import Graphene from 'gi://Graphene';
import St from 'gi://St';
import {Brush, Haze, away} from './paint.js';

const spot = new Graphene.Point3D();

// `part` has `extent()`, a box [x0, y0, x1, y1] in its own pixels or null, and `paint(framebuffer, context)`.
export const Look = GObject.registerClass(class SmoothLook extends Clutter.Actor {
    _init(part) {
        super._init();
        this.set_no_layout(true);
        this._part = part;
    }

    vfunc_paint_node(_root, context) {
        this._try(() => this._part?.paint(context.get_framebuffer(), context));
    }

    // What fails once fails with every frame. It is said once, and nothing is shown until something about it is new.
    _try(f) {
        if (this._part?.broken)
            return null;
        try {
            return f();
        } catch (e) {
            console.error(e, `smooth: ${this._part.t.id} cannot be painted`);
            this._part.broken = true;
            return null;
        }
    }

    vfunc_get_paint_volume(volume) {
        const b = this._try(() => this._part?.extent());
        spot.init(b ? b[0] : 0, b ? b[1] : 0, 0);
        volume.set_origin(spot);
        volume.set_width(b ? b[2] - b[0] : 0);
        volume.set_height(b ? b[3] - b[1] : 0);
        return true;
    }

    // Nothing will ask for it any more.
    drop() {
        this._part = null;
        this.get_parent()?.remove_child(this);
        this.destroy();
    }
});

const union = (a, b) => !a ? b : !b ? a : [Math.min(a[0], b[0]), Math.min(a[1], b[1]), Math.max(a[2], b[2]), Math.max(a[3], b[3])];
const cut = (a, b) => {
    if (!a || !b)
        return null;
    const c = [Math.max(a[0], b[0]), Math.max(a[1], b[1]), Math.min(a[2], b[2]), Math.min(a[3], b[3])];
    return c[2] > c[0] && c[3] > c[1] ? c : null;
};
const box = n => [n['Offset.X'], n['Offset.Y'], n['Offset.X'] + n['Size.X'], n['Offset.Y'] + n['Size.Y']];
const PLACE = new Set(['Offset.X', 'Offset.Y', 'Scale.X', 'Scale.Y', 'CenterPoint.X', 'CenterPoint.Y', 'RotationAngleInDegrees']);
const NONE = new Set(['Offset.Z', 'Scale.Z', 'CenterPoint.Z']);
// Three times the spread is what Windows calls the radius of a shadow.
const SOFT = 3;
// No shadow is wider, in pixels.
const SOFTEST = 400;

class Part {
    constructor(t) {
        this.t = t;
        this.actor = new Look(this);
        // Local to parent: x * sx + tx.
        this.sx = this.sy = 1;
        this.tx = this.ty = 0;
        this.turn = 0;
        this.box = undefined;
        this.brushes = new Map();
        // Runs before anything of it is painted.
        this.before = null;
    }

    place() {
        const {n} = this.t;
        const [sx, sy, cx, cy, turn] = [n['Scale.X'], n['Scale.Y'], n['CenterPoint.X'], n['CenterPoint.Y'], n.RotationAngleInDegrees];
        let [ox, oy] = [sx * cx, sy * cy];
        if (turn !== 0) {
            const [s, c] = [Math.sin(turn * Math.PI / 180), Math.cos(turn * Math.PI / 180)];
            [ox, oy] = [ox * c - oy * s, ox * s + oy * c];
        }
        const [tx, ty] = [n['Offset.X'] + cx - ox, n['Offset.Y'] + cy - oy];
        if (tx !== this.tx || ty !== this.ty)
            this.actor.set_translation(tx, ty, 0);
        if (sx !== this.sx || sy !== this.sy)
            this.actor.set_scale(sx, sy);
        if (turn !== this.turn)
            this.actor.rotation_angle_z = turn;
        Object.assign(this, {sx, sy, tx, ty, turn});
    }

    // Where something of it can be seen. A parent is asked for it before its children are painted, so what
    // is not in here does not appear.
    extent() {
        if (this.box !== undefined)
            return this.box;
        const {n, kind, given, kids} = this.t;
        const own = [0, 0, n['Size.X'], n['Size.Y']];
        let b = null;
        if (kind === 'sprite' && given.Brush)
            b = cut(own, own);
        if (given.Shadow) {
            const {n: s} = given.Shadow;
            const room = Math.min(s.BlurRadius, SOFTEST);
            b = union(b, [s['Offset.X'] - room, s['Offset.Y'] - room, own[2] + s['Offset.X'] + room, own[3] + s['Offset.Y'] + room]);
        }
        for (const kid of kids) {
            if (kid.visual)
                b = union(b, kid.part.outside());
            else if (kid.given.Geometry)
                b = union(b, figure(kid));
        }
        if (kind === 'shapes')
            b = cut(b, own);
        const clip = given.Clip;
        if (clip)
            b = cut(b, clip.kind === 'clip' ? box(clip.given.Geometry.n) : own);
        return this.box = b;
    }
    // The same in the parent's pixels.
    outside() {
        const b = this.t.n.IsVisible ? this.extent() : null;
        if (!b)
            return null;
        if (this.turn === 0) {
            const [x0, y0, x1, y1] = [b[0] * this.sx + this.tx, b[1] * this.sy + this.ty, b[2] * this.sx + this.tx, b[3] * this.sy + this.ty];
            return [Math.min(x0, x1), Math.min(y0, y1), Math.max(x0, x1), Math.max(y0, y1)];
        }
        const [s, c] = [Math.sin(this.turn * Math.PI / 180), Math.cos(this.turn * Math.PI / 180)];
        const all = [[b[0], b[1]], [b[2], b[1]], [b[0], b[3]], [b[2], b[3]]]
            .map(([x, y]) => [x * this.sx * c - y * this.sy * s + this.tx, x * this.sx * s + y * this.sy * c + this.ty]);
        const [xs, ys] = [all.map(p => p[0]), all.map(p => p[1])];
        return [Math.min(...xs), Math.min(...ys), Math.max(...xs), Math.max(...ys)];
    }

    paint(fb) {
        this.before?.(fb);
        const {t} = this;
        if (t.kind === 'container')
            return;
        const fade = this.actor.get_paint_opacity() / 255;
        const {n, given} = t;
        const own = {x: 0, y: 0, w: n['Size.X'], h: n['Size.Y']};
        if (t.kind === 'shapes') {
            t.kids.forEach((kid, i) => this._figure(fb, kid, i, own, fade));
            return;
        }
        if (given.Shadow)
            this._shadow(fb, given.Shadow, own, fade);
        if (given.Brush)
            this._cover(fb, 'own', given.Brush, own, own, fade);
    }

    _figure(fb, {n, given}, i, own, fade) {
        const {n: g} = given.Geometry;
        const it = {x: g['Offset.X'], y: g['Offset.Y'], w: g['Size.X'], h: g['Size.Y'], r: Math.min(g['CornerRadius.X'], g['Size.X'] / 2, g['Size.Y'] / 2)};
        if (it.w <= 0 || it.h <= 0)
            return;
        const wide = (d, half) => {
            const b = cut([it.x - d, it.y - d, it.x + it.w + d, it.y + it.h + d], [0, 0, own.w, own.h]);
            return b && [{x: b[0], y: b[1], w: b[2] - b[0], h: b[3] - b[1]}, {...it, half}];
        };
        if (given.FillBrush) {
            const at = wide(1, 0);
            if (at)
                this._cover(fb, `fill${i}`, given.FillBrush, at[0], it, fade, 'fill', at[1]);
        }
        if (given.StrokeBrush) {
            const half = n.StrokeThickness / 2;
            const at = wide(half + 1, half);
            if (at)
                this._cover(fb, `line${i}`, given.StrokeBrush, at[0], it, fade, 'line', at[1]);
        }
    }

    // The mask of a shadow, soft and black.
    _shadow(fb, shadow, own, fade) {
        const {n, given} = shadow;
        const tex = given.Mask?.given.Surface?.picture?.tex;
        if (!tex)
            return;
        const room = Math.ceil(Math.min(Math.max(n.BlurRadius, 0), SOFTEST));
        shadow.haze ??= new Haze();
        if (shadow.stale !== false) {
            shadow.haze.soften(tex, tex.get_width(), tex.get_height(), room, room === 0 ? 0 : Math.min(n.BlurRadius, SOFTEST) / SOFT);
            shadow.stale = false;
        }
        const [x, y] = [n['Offset.X'], n['Offset.Y']];
        const quad = {x: x - room, y: y - room, w: own.w + room * 2, h: own.h + room * 2};
        const at = this._brush('shadow', 'shade', '', '', quad);
        this._haze(at.brush, shadow.haze, 1, 1, -x, -y);
        at.brush.tell('fade', [fade * n.Opacity]);
        at.brush.draw(fb, quad.x, quad.y, quad.w, quad.h);
    }

    // From here to the page: x * sx + tx.
    way() {
        const w = {sx: 1, sy: 1, tx: 0, ty: 0};
        for (let t = this.t; t; t = t.parent) {
            const p = t.part;
            w.sx *= p.sx;
            w.sy *= p.sy;
            w.tx = w.tx * p.sx + p.tx;
            w.ty = w.ty * p.sy + p.ty;
        }
        return w;
    }

    // The rounded clips around `quad` that cut something off it.
    _clips(quad) {
        const all = [];
        const w = {sx: 1, sy: 1, tx: 0, ty: 0};
        for (let t = this.t; t; t = t.parent) {
            const clip = t.given.Clip;
            if (clip?.kind === 'clip') {
                const {n: g} = clip.given.Geometry;
                const [x, y] = [w.tx - g['Offset.X'], w.ty - g['Offset.Y']];
                const [W, H] = [g['Size.X'], g['Size.Y']];
                const r = Math.min(g['CornerRadius.X'], W / 2, H / 2);
                const out = (px, py) => away(px * w.sx + x, py * w.sy + y, W, H, r) > -0.5;
                if (out(quad.x, quad.y) || out(quad.x + quad.w, quad.y) || out(quad.x, quad.y + quad.h) || out(quad.x + quad.w, quad.y + quad.h))
                    all.push([[w.sx, w.sy, x, y], [W, H, r, 1], w.sx]);
            }
            const p = t.part;
            w.sx *= p.sx;
            w.sy *= p.sy;
            w.tx = w.tx * p.sx + p.tx;
            w.ty = w.ty * p.sy + p.ty;
        }
        // How much of a clip's own measure one pixel on the screen is.
        for (const c of all)
            c[1][3] = Math.abs(c[2] / w.sx) || 1;
        return {clips: all.slice(0, 2), way: w};
    }

    _brush(slot, paint, mask, shape, quad) {
        const {clips, way} = this._clips(quad);
        const key = `${paint}|${mask}|${shape}|${clips.length}`;
        let b = this.brushes.get(slot);
        if (b?.key !== key)
            this.brushes.set(slot, b = {key, brush: new Brush(paint, mask, shape, clips.length)});
        b.brush.tell('quad', [quad.x, quad.y, quad.w, quad.h]);
        clips.forEach(([place, size], i) => {
            b.brush.tell(`clip${i}`, place);
            b.brush.tell(`cut${i}`, size);
        });
        return {brush: b.brush, way};
    }
    _haze(brush, haze, sx, sy, tx, ty) {
        brush.texture(0, haze.tex);
        brush.tell('look', [sx * haze.kx, sy * haze.ky, (tx - haze.x) * haze.kx, (ty - haze.y) * haze.ky]);
        brush.tell('rim', [haze.rx, haze.ry]);
    }

    // Fill `quad` with a brush, as if it filled `whole`.
    _cover(fb, slot, b, quad, whole, fade, shape = '', it = null) {
        if (quad.w <= 0 || quad.h <= 0 || whole.w <= 0 || whole.h <= 0)
            return;
        let mask = '';
        let over = null;
        if (b.kind === 'mask') {
            over = b.given.Mask;
            mask = over?.kind === 'surface' ? 'picture' : over?.kind ?? '';
            b = b.given.Source;
        }
        let vivid = 1;
        let live = null;
        if (b?.kind === 'effect' || b?.kind === 'host' || b?.kind === 'below') {
            live = this.live?.haze;
            // There is nothing to show before the first look at what is behind.
            if (!live?.ready)
                return;
            vivid = b.kind === 'effect' ? b.n.Saturation : 1;
        }
        const paint = {color: 'flat', surface: 'picture', nine: 'nine', linear: 'linear', radial: 'radial', effect: 'glass', host: 'glass', below: 'glass'}[b?.kind];
        const source = b?.kind === 'nine' ? b.given.Source : b;
        const tex = source?.given.Surface?.picture?.tex;
        const maskTex = over?.given.Surface?.picture?.tex;
        if (!paint || (paint === 'picture' || paint === 'nine') && !tex || mask === 'picture' && !maskTex)
            return;
        const {brush, way} = this._brush(slot, paint, mask, shape, quad);
        switch (paint) {
        case 'flat':
            brush.tell('tone', tone(b.n));
            break;
        case 'picture':
            brush.texture(0, tex);
            brush.tell('look', onto(b.n, tex, whole));
            break;
        case 'nine':
            brush.texture(0, tex);
            brush.tell('look', [tex.get_width(), tex.get_height(), whole.w, whole.h]);
            brush.tell('grow', [Math.max(b.n.InsetScale, 0.01)]);
            break;
        case 'glass':
            this._haze(brush, live, way.sx, way.sy, way.tx, way.ty);
            brush.tell('vivid', [vivid]);
            break;
        default:
            gradient(brush, b, whole);
        }
        if (mask === 'picture') {
            brush.texture(1, maskTex);
            brush.tell('look1', onto(over.n, maskTex, whole));
        } else if (mask) {
            gradient(brush, over, whole);
        }
        if (shape) {
            brush.tell('box', [it.x, it.y, it.w, it.h]);
            brush.tell('pen', [it.r, it.half, 1 / Math.abs(way.sx) || 1]);
        }
        brush.tell('fade', [fade]);
        brush.draw(fb, quad.x, quad.y, quad.w, quad.h);
    }

    drop() {
        this.actor.drop();
        this.brushes.clear();
    }
}

const figure = ({n, given}) => {
    const b = box(given.Geometry.n);
    const d = 1 + (given.StrokeBrush ? n.StrokeThickness / 2 : 0);
    return b[2] > b[0] && b[3] > b[1] ? [b[0] - d, b[1] - d, b[2] + d, b[3] + d] : null;
};
const tone = n => {
    const a = n['Color.A'] / 255;
    return [n['Color.R'] / 255 * a, n['Color.G'] / 255 * a, n['Color.B'] / 255 * a, a];
};
// A picture stretched over all of it, or pixel for pixel from its corner.
function onto(n, tex, whole) {
    const [w, h] = n.Fill ? [whole.w, whole.h] : [tex.get_width(), tex.get_height()];
    return [1 / w, 1 / h, -(whole.x + n['Offset.X']) / w, -(whole.y + n['Offset.Y']) / h];
}
function gradient(brush, {kind, n, kids}, whole) {
    const [kx, ky, x, y] = n.Absolute ? [1, 1, whole.x + n['Offset.X'], whole.y + n['Offset.Y']]
        : [whole.w, whole.h, whole.x + n['Offset.X'] * whole.w, whole.y + n['Offset.Y'] * whole.h];
    if (kind === 'linear') {
        const [sx, sy] = [n['StartPoint.X'] * kx, n['StartPoint.Y'] * ky];
        const [dx, dy] = [n['EndPoint.X'] * kx - sx, n['EndPoint.Y'] * ky - sy];
        const l = dx * dx + dy * dy || 1;
        brush.tell('way', [sx + x, sy + y, dx / l, dy / l]);
    } else {
        // From the middle to the edges.
        brush.tell('way', [x + whole.w / 2, y + whole.h / 2, 2 / whole.w, 2 / whole.h]);
    }
    const stops = [0, 1, 2, 3].map(i => kids[Math.min(i, kids.length - 1)].n);
    brush.tell('stops', stops.map(s => s.Offset), 1);
    brush.tell('tones', stops.flatMap(tone), 4);
}

// The pixels of a surface.
class Picture {
    put(w, h, bytes) {
        if (!(w > 0 && h > 0))
            throw new Error('a picture without a size');
        if (this._w !== w || this._h !== h) {
            this._content = St.ImageContent.new_with_preferred_size(w, h);
            [this._w, this._h] = [w, h];
        }
        this._content.set_bytes(global.stage.context.get_backend().get_cogl_context(), bytes, Cogl.PixelFormat.BGRA_8888_PRE, w, h, w * 4);
        this.tex = this._content.get_texture();
    }

}

// What the things tell when something about them changes.
export class Looks {
    // `glass` keeps the live brushes, see glass.js; `hang(target)` ties a tree to its window.
    constructor(glass, hang) {
        this._glass = glass;
        this._hang = hang;
    }

    made(t) {
        if (t.visual)
            t.part = new Part(t);
    }
    gone(t) {
        this._glass.forget(t);
        t.part?.drop();
        t.picture = null;
        t.haze?.free();
    }
    joined(up, kid, next) {
        if (!kid.visual)
            return;
        // Above what is below `next`, or on top of everything.
        if (next)
            up.part.actor.insert_child_below(kid.part.actor, next.part.actor);
        else
            up.part.actor.add_child(kid.part.actor);
    }
    parted(up, kid) {
        if (kid.visual)
            up.part.actor.remove_child(kid.part.actor);
    }
    given(t) {
        if (t.kind === 'target')
            this._hang(t);
        else
            this._glass.look(t);
    }
    pixels(t, w, h, bytes) {
        t.picture ??= new Picture();
        t.picture.put(w, h, bytes);
    }

    changed(t, key) {
        if (NONE.has(key) || key === 'Opacity')
            return;
        const {part, given} = t;
        // What moves as a whole is the same inside.
        if (!PLACE.has(key))
            part.stale = true;
        if (given.Shadow && !key)
            given.Shadow.stale = true;
        let up = PLACE.has(key) || key === 'IsVisible' ? t.parent : t;
        for (; up && up.part.box !== undefined; up = up.parent)
            up.part.box = undefined;
    }
    show(t) {
        const {part, n, given} = t;
        const {actor} = part;
        part.place();
        const opacity = Math.round(Math.min(Math.max(n.Opacity, 0), 1) * 255);
        if (actor.opacity !== opacity)
            actor.opacity = opacity;
        if (actor.visible !== !!n.IsVisible)
            actor.visible = !!n.IsVisible;
        if (!part.stale)
            return;
        part.stale = part.broken = false;
        if (given.Clip?.kind === 'inset')
            actor.set_clip(0, 0, n['Size.X'], n['Size.Y']);
        actor.invalidate_paint_volume();
        actor.queue_redraw();
    }
}
