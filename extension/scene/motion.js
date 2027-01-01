// How numbers move: springs, key frames and formulas. Nothing of GNOME in here, so it can be tried on its own.
// Times are seconds since the start of a movement.

// The exact solution, the same as in `crates/motion`. `p` is what Windows calls the period: 1/ω.
export class Spring {
    constructor({z, p, to}, from, v) {
        // One that is not slowed down would never end.
        if (!(z > 0 && p > 0) || ![z, p, to, from, v].every(Number.isFinite))
            throw new Error('no such spring');
        const w = 1 / p;
        const d = from - to;
        this.to = to;
        this._z = z;
        this._w = w;
        this._d = d;
        this._v = v;
        const decay = z <= 1 ? z * w : w * (z - Math.sqrt(z * z - 1));
        // Nobody can see what is left of the way after that.
        this.end = d === 0 && v === 0 ? 0 : -Math.log(1e-4) / decay;
        this.speed = v;
    }

    at(t) {
        const {_z: z, _w: w, _d: d, _v: v, to} = this;
        if (t >= this.end) {
            this.speed = 0;
            return to;
        }
        if (t <= 0) {
            this.speed = v;
            return to + d;
        }
        if (Math.abs(z - 1) < 1e-3) {
            const c = v + w * d;
            const e = Math.exp(-w * t);
            this.speed = (c - w * (d + c * t)) * e;
            return to + (d + c * t) * e;
        }
        if (z < 1) {
            const wd = w * Math.sqrt(1 - z * z);
            const e = Math.exp(-z * w * t);
            const b = (v + z * w * d) / wd;
            const s = Math.sin(wd * t), c = Math.cos(wd * t);
            const x = e * (d * c + b * s);
            this.speed = -z * w * x + e * wd * (b * c - d * s);
            return to + x;
        }
        const q = w * Math.sqrt(z * z - 1);
        const r1 = -z * w + q, r2 = -z * w - q;
        const c2 = (v - r1 * d) / (r2 - r1), c1 = d - c2;
        const e1 = Math.exp(r1 * t), e2 = Math.exp(r2 * t);
        this.speed = c1 * r1 * e1 + c2 * r2 * e2;
        return to + c1 * e1 + c2 * e2;
    }

    // From when on it changes again.
    next(t) {
        return t;
    }
}

export function bezier(x1, y1, x2, y2) {
    const f = (a, b, s) => ((1 - 3 * b + 3 * a) * s + (3 * b - 6 * a)) * s * s + 3 * a * s;
    return x => {
        if (x <= 0 || x >= 1)
            return x <= 0 ? 0 : 1;
        // The curve goes to the right all the time, so halving finds the place for sure.
        let lo = 0, hi = 1, s = x;
        for (let i = 0; i < 8; i++) {
            const e = f(x1, x2, s) - x;
            if (Math.abs(e) < 1e-6)
                return f(y1, y2, s);
            if (e > 0)
                hi = s;
            else
                lo = s;
            const slope = 3 * (1 - 3 * x2 + 3 * x1) * s * s + 2 * (3 * x2 - 6 * x1) * s + 3 * x1;
            const n = s - e / slope;
            s = n > lo && n < hi ? n : (lo + hi) / 2;
        }
        while (hi - lo > 1e-6) {
            s = (lo + hi) / 2;
            if (f(x1, x2, s) > x)
                hi = s;
            else
                lo = s;
        }
        return f(y1, y2, s);
    };
}

const linear = u => u;
function curve(c) {
    if (Array.isArray(c))
        return bezier(...c);
    if (typeof c === 'number') {
        const f = u => Math.min(1, Math.floor(u * c) / c);
        f.steps = c;
        return f;
    }
    return linear;
}

export class Keys {
    // `from`: where it is now, for those that do not say where they begin.
    constructor({k, d, forever}, from) {
        this._keys = k.map(([at, v, c]) => ({at, v, curve: curve(c)})).sort((a, b) => a.at - b.at);
        if (this._keys[0].at > 0)
            this._keys.unshift({at: 0, v: from, curve: linear});
        this._time = Math.max(d, 1e-3);
        if (!Number.isFinite(this._time) || !this._keys.every(q => Number.isFinite(q.at) && Number.isFinite(q.v)))
            throw new Error('no such key frames');
        this.end = forever ? Infinity : this._time;
        this.to = this._keys.at(-1).v;
        this.speed = 0;
    }

    _segment(u) {
        const keys = this._keys;
        let i = 1;
        while (i < keys.length - 1 && u >= keys[i].at)
            i++;
        return i;
    }

    _value(u) {
        const keys = this._keys;
        if (keys.length === 1)
            return keys[0].v;
        const i = this._segment(u);
        const a = keys[i - 1], b = keys[i];
        const x = b.at > a.at ? Math.min(1, (u - a.at) / (b.at - a.at)) : 1;
        return a.v + (b.v - a.v) * b.curve(x);
    }

    at(t) {
        if (t >= this.end) {
            this.speed = 0;
            return this.to;
        }
        const u = Math.max(0, t) / this._time % 1;
        const v = this._value(u);
        const before = Math.max(0, u - 1e-3);
        this.speed = u > before ? (v - this._value(before)) / ((u - before) * this._time) : 0;
        return v;
    }

    // Between two equal keys, or before a step, there is nothing to do.
    next(t) {
        const u = Math.max(0, t) / this._time % 1;
        const i = this._segment(u);
        const a = this._keys[i - 1], b = this._keys[i];
        if (!b || a.v !== b.v && b.curve.steps !== 1)
            return t;
        return t + (b.at - u) * this._time;
    }
}

// Formulas, as Windows writes them: numbers, + - * /, functions, `name.property` and `this.Target.property`.

const CALLS = {
    Abs: Math.abs,
    Min: Math.min,
    Max: Math.max,
    Clamp: (v, lo, hi) => Math.min(Math.max(v, lo), hi),
    Lerp: (a, b, t) => a + (b - a) * t,
};

function read(text) {
    const words = text.match(/\d+\.?\d*(?:[eE][-+]?\d+)?|\.\d+|[A-Za-z_]\w*(?:\.[A-Za-z_]\w*)*|[-+*/(),]|\S/g) ?? [];
    let i = 0;
    const want = w => {
        if (words[i++] !== w)
            throw new Error(`${w} expected in ${text}`);
    };
    const list = () => {
        const all = [];
        want('(');
        do
            all.push(sum());
        while (words[i] === ',' && ++i);
        want(')');
        return all;
    };
    const atom = () => {
        const w = words[i];
        if (w === '-') {
            i++;
            return {op: '-', a: {number: 0}, b: atom()};
        }
        if (w === '(') {
            const all = list();
            if (all.length !== 1)
                throw new Error(`one value expected in ${text}`);
            return all[0];
        }
        i++;
        if (/^[.\d]/.test(w ?? ''))
            return {number: Number(w)};
        if (!/^[A-Za-z_]/.test(w ?? ''))
            throw new Error(`${w ?? 'the end'} is not expected in ${text}`);
        return words[i] === '(' ? {call: w, list: list()} : {name: w};
    };
    const chain = (ops, next) => () => {
        let a = next();
        while (ops.includes(words[i]))
            a = {op: words[i++], a, b: next()};
        return a;
    };
    const product = chain(['*', '/'], atom);
    const sum = chain(['+', '-'], product);
    const all = sum();
    if (i < words.length)
        throw new Error(`${words[i]} is not expected in ${text}`);
    return all;
}

const known = new Map();

// `things`: name → what has the numbers, as `{n: {property: number}}`; `numbers`: name → number; `self`: this.Target.
// Returns one function for each part of the value, and which numbers it goes by, as [thing, property].
export function formula(text, things, numbers, self) {
    let tree = known.get(text);
    if (!tree) {
        if (known.size > 400)
            known.clear();
        known.set(text, tree = read(text));
    }
    const about = [];
    // Parts of vectors go together; a single number goes with each of them.
    const each = (parts, f) => {
        const n = Math.max(...parts.map(p => p.length));
        return Array.from({length: n}, (_, i) => f(parts.map(p => p.length === 1 ? p[0] : p[i])));
    };
    const property = name => {
        const dot = name.indexOf('.');
        const whole = name.startsWith('this.Target.');
        const o = whole ? self : things[name.slice(0, dot)];
        const key = name.slice(whole ? 12 : dot + 1);
        if (!o || dot < 0)
            throw new Error(`${name} is unknown in ${text}`);
        const {n} = o;
        const keys = key in n ? [key] : ['.X', '.Y', '.Z'].map(s => key + s).filter(k => k in n);
        if (keys.length === 0)
            throw new Error(`${name} is unknown in ${text}`);
        return keys.map(k => {
            about.push([o, k]);
            return () => n[k];
        });
    };
    const make = t => {
        if (t.number !== undefined) {
            const v = t.number;
            return [() => v];
        }
        if (t.name) {
            if (t.name in numbers) {
                const v = numbers[t.name];
                return [() => v];
            }
            return property(t.name);
        }
        if (t.op) {
            return each([make(t.a), make(t.b)], ([a, b]) => {
                switch (t.op) {
                case '+': return () => a() + b();
                case '-': return () => a() - b();
                case '*': return () => a() * b();
                default: return () => a() / b();
                }
            });
        }
        const list = t.list.map(make);
        if (t.call === 'Vector2' || t.call === 'Vector3')
            return list.flat();
        const f = CALLS[t.call];
        if (!f)
            throw new Error(`${t.call} is unknown in ${text}`);
        return each(list, ([a, b, c]) => {
            if (!b)
                return () => f(a());
            return c ? () => f(a(), b(), c()) : () => f(a(), b());
        });
    };
    return {parts: make(tree), about};
}
