// What the program has made: a number for each, their properties as plain numbers (`Offset.X`), who uses whom, and
// what moves them. How they look is in visual.js.
import {Keys, Spring, formula} from './motion.js';

const point = (name, x = 0, y = x, z = undefined) => ({[`${name}.X`]: x, [`${name}.Y`]: y, ...z === undefined ? {} : {[`${name}.Z`]: z}});
const visual = () => ({
    ...point('Offset', 0, 0, 0), ...point('Size'), ...point('Scale', 1, 1, 1), ...point('CenterPoint', 0, 0, 0),
    RotationAngleInDegrees: 0, Opacity: 1, IsVisible: 1,
});
const tone = () => ({'Color.R': 0, 'Color.G': 0, 'Color.B': 0, 'Color.A': 0});
// What everything is before anybody says otherwise, as on Windows.
const FRESH = {
    props: () => ({}),
    container: visual,
    sprite: visual,
    shapes: visual,
    round: () => ({...point('Offset'), ...point('Size'), ...point('CornerRadius')}),
    figure: () => ({StrokeThickness: 1}),
    clip: () => ({}),
    inset: () => ({}),
    color: tone,
    linear: () => ({Absolute: 0, ...point('Offset'), ...point('StartPoint'), ...point('EndPoint', 1, 0)}),
    radial: () => ({Absolute: 0, ...point('Offset')}),
    stop: () => ({Offset: 0, ...tone()}),
    surface: () => ({Fill: 0, ...point('Offset')}),
    pixels: () => ({}),
    nine: () => ({Inset: 0, InsetScale: 1}),
    mask: () => ({}),
    effect: () => ({Saturation: 1, Sigma: 0}),
    host: () => ({}),
    below: () => ({Visual: 0}),
    shadow: () => ({BlurRadius: 9, Opacity: 1, ...point('Offset', 0, 0, 0)}),
    target: () => ({Window: 0}),
};
const VISUAL = new Set(['container', 'sprite', 'shapes']);
// What may be used for what.
const FILL = new Set(['color', 'linear', 'radial', 'surface', 'nine', 'mask', 'effect', 'host', 'below']);
const GIVEN = {
    Brush: FILL, FillBrush: FILL, StrokeBrush: FILL, Source: FILL, Mask: FILL,
    Root: VISUAL, Clip: new Set(['clip', 'inset']), Shadow: new Set(['shadow']), Geometry: new Set(['round']), Surface: new Set(['pixels']),
};
const uses = (t, o) => t === o || Object.values(t.given).some(g => uses(g, o));
const AXES = ['.X', '.Y', '.Z'];
const TONES = ['.R', '.G', '.B', '.A'];
// Numbers beyond that are no places on a screen, and GNOME counts pixels in whole numbers that run over.
const FAR = 1e6;
// How many visuals may lie in one another. GNOME goes down into them to paint, and too deep takes it down.
const DEEP = 100;

const height = t => t.kids.reduce((n, kid) => Math.max(n, height(kid) + 1), 1);

class Thing {
    constructor(id, kind) {
        if (!FRESH[kind])
            throw new Error(`nobody knows what a ${kind} is`);
        this.id = id;
        this.kind = kind;
        this.visual = VISUAL.has(kind);
        this.n = FRESH[kind]();
        // The names under which it uses others, and who uses it.
        this.given = {};
        this.users = new Set();
        this.parent = null;
        this.kids = [];
        // Property → movement or formula, and which formulas read which property.
        this.moves = new Map();
        this.formulas = new Map();
        this.readers = new Map();
    }
}

export class Things {
    // `look` is told what has changed: see `Looks` in visual.js.
    constructor(look) {
        this._look = look;
        this._all = new Map();
        this.moving = new Set();
        this._due = new Set();
        this._touched = new Set();
    }

    get(id) {
        const t = this._all.get(id);
        if (!t)
            throw new Error(`there is no ${id}`);
        return t;
    }
    find(id) {
        return this._all.get(id);
    }
    get size() {
        return this._all.size;
    }

    // One operation of a batch. `now` in seconds.
    apply([op, ...p], now) {
        this[`_${op}`](...p, now);
    }

    _new(id, kind) {
        if (this._all.has(id))
            throw new Error(`there is a ${id} already`);
        const t = new Thing(id, kind);
        this._all.set(id, t);
        this._look.made(t);
    }
    _free(id) {
        const t = this.get(id);
        for (const kid of [...t.kids])
            this._part(kid);
        this._part(t);
        for (const o of Object.values(t.given))
            o.users.delete(t);
        for (const m of t.moves.values())
            this.moving.delete(m);
        for (const f of t.formulas.values())
            this._forget(f);
        this._all.delete(id);
        this._touched.delete(t);
        this._look.gone(t);
    }
    _part(kid) {
        const up = kid.parent;
        if (!up)
            return;
        up.kids.splice(up.kids.indexOf(kid), 1);
        kid.parent = null;
        this._look.parted(up, kid);
        this._touch(up);
    }
    _put(parent, id, next) {
        const [up, kid] = [this.get(parent), this.get(id)];
        if (kid.parent || kid.visual && !up.visual)
            throw new Error(`${id} cannot be put into ${parent}`);
        let deep = height(kid);
        for (let t = up; t; t = t.parent) {
            if (t === kid || ++deep > DEEP)
                throw new Error(`${id} would lie in itself, or too deep`);
        }
        const i = next === null ? up.kids.length : up.kids.indexOf(this.get(next));
        if (i < 0)
            throw new Error(`${next} is not in ${parent}`);
        up.kids.splice(i, 0, kid);
        kid.parent = up;
        this._look.joined(up, kid, next === null ? null : this.get(next));
        this._touch(up);
    }
    _take(id) {
        this._part(this.get(id));
    }
    _give(id, name, other) {
        const [t, o] = [this.get(id), this.get(other)];
        if (!GIVEN[name]?.has(o.kind) || uses(o, t))
            throw new Error(`a ${o.kind} is no ${name}, or it would use itself`);
        const was = t.given[name];
        t.given[name] = o;
        if (was && !Object.values(t.given).includes(was))
            was.users.delete(t);
        o.users.add(t);
        this._look.given(t, name);
        this._touch(t);
    }
    _set(id, name, v) {
        const t = this.get(id);
        this._still(t, name);
        if (Array.isArray(v)) {
            const parts = v.length === 4 ? TONES : AXES;
            v.forEach((x, i) => this._write(t, name + parts[i], x));
        } else {
            this._write(t, name, Number(v));
        }
        if (t.kind === 'target')
            this._look.given(t, name);
    }
    _stop(id, name) {
        this._still(this.get(id), name);
    }
    _start(id, name, recipe, now) {
        const t = this.get(id);
        if (recipe.t === 'formula') {
            this._still(t, name);
            this._formula(t, name, recipe);
            return;
        }
        if (!(name in t.n))
            throw new Error(`a ${t.kind} has no ${name}`);
        const first = recipe.t === 'keys' ? recipe.k[0][0] === 0 ? recipe.k[0][1] : undefined : recipe.from;
        // What replaces a movement goes on as fast as that one was.
        const speed = t.moves.get(name)?.run?.speed ?? 0;
        this._still(t, name);
        const m = {t, name, recipe, speed, begin: now + (Number(recipe.after) || 0), run: null};
        t.moves.set(name, m);
        this.moving.add(m);
        if (first !== undefined && (recipe.early || !recipe.after))
            this._write(t, name, first);
    }

    // Whatever moves this property, or a part of it, lets go.
    _still(t, name) {
        const whole = name.replace(/\.[XYZRGBA]$/, '');
        for (const [key, m] of t.moves) {
            if (key === name || key.startsWith(`${name}.`)) {
                this.moving.delete(m);
                t.moves.delete(key);
            }
        }
        for (const [key, f] of t.formulas) {
            if (key === name || key === whole || key.startsWith(`${name}.`)) {
                this._forget(f);
                t.formulas.delete(key);
            }
        }
    }
    _forget(f) {
        for (const [o, key] of f.about)
            o.readers.get(key)?.delete(f);
        this._due.delete(f);
    }
    _formula(t, name, {f: text, o, n}) {
        const things = {};
        for (const [k, id] of Object.entries(o))
            things[k] = this.get(id);
        const f = formula(text, things, n, t);
        const keys = f.parts.length === 1 && name in t.n ? [name] : f.parts.map((_, i) => name + AXES[i]);
        if (keys.some(k => !(k in t.n)))
            throw new Error(`a ${t.kind} has no ${name} like ${text}`);
        const one = {t, keys, ...f};
        for (const [thing, key] of f.about) {
            if (!thing.readers.has(key))
                thing.readers.set(key, new Set());
            thing.readers.get(key).add(one);
        }
        t.formulas.set(name, one);
        this._due.add(one);
    }

    _write(t, key, v) {
        // What is no number, as after a division by nothing, changes nothing.
        if (t.n[key] === v || !Number.isFinite(v))
            return;
        v = Math.min(Math.max(v, -FAR), FAR);
        t.n[key] = v;
        for (const f of t.readers.get(key) ?? [])
            this._due.add(f);
        this._touch(t, key);
    }
    // Pixels came for it, or something about it is new.
    touch(t) {
        this._touch(t);
    }
    // Everything somebody sees this in has to know.
    _touch(t, key = null) {
        if (t.visual) {
            this._look.changed(t, key);
            this._touched.add(t);
            return;
        }
        if (t.parent)
            this._touch(t.parent);
        for (const u of t.users)
            this._touch(u);
    }

    // Move everything to where it is at that time. Returns when there is something to do again.
    step(now) {
        let next = Infinity;
        for (const m of this.moving) {
            const time = now - m.begin;
            if (time < 0) {
                next = Math.min(next, m.begin);
                continue;
            }
            const {t, name, recipe} = m;
            try {
                m.run ??= recipe.t === 'spring'
                    ? new Spring(recipe, recipe.from ?? t.n[name], recipe.v ?? m.speed)
                    : new Keys(recipe, t.n[name]);
                this._write(t, name, m.run.at(time));
            } catch (e) {
                // It would stop all others with every frame.
                console.error(e, `smooth: ${name} of ${t.id} cannot move`);
                this.moving.delete(m);
                t.moves.delete(name);
                continue;
            }
            if (time >= m.run.end) {
                this.moving.delete(m);
                t.moves.delete(name);
            } else {
                next = Math.min(next, now + m.run.next(time) - time);
            }
        }
        return next;
    }

    // Work out what follows from it and show it.
    settle() {
        // One formula may go by what another gives. Ones that go in a circle are left where they are.
        for (let i = 0; i < 8 && this._due.size > 0; i++) {
            const due = [...this._due];
            this._due.clear();
            for (const f of due)
                f.keys.forEach((key, j) => this._write(f.t, key, f.parts[j]()));
        }
        this._due.clear();
        const touched = this._touched;
        this._touched = new Set();
        for (const t of touched) {
            try {
                this._look.show(t);
            } catch (e) {
                console.error(e, `smooth: ${t.id} cannot be shown`);
            }
        }
    }

    clear() {
        for (const t of [...this._all.values()]) {
            try {
                this._free(t.id);
            } catch (e) {
                console.error(e, `smooth: ${t.id} does not go`);
            }
        }
        this._all.clear();
        this.moving.clear();
        this._due.clear();
        this._touched.clear();
    }
}
