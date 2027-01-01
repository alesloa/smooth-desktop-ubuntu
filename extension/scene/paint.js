// Pipelines for everything the scene shows, and the blur. Colours are premultiplied, places are pixels of the
// visual that is painted. Everything is one rectangle with one shader: rounded corners, masks, gradients and the
// clip of the glass are worked out in it, so nothing has to go through a picture of its own first.
import Cogl from 'gi://Cogl';

const context = () => global.stage.context.get_backend().get_cogl_context();

const ROUND = `
float away(vec2 p, vec2 size, float r) {
    vec2 q = abs(p - size * 0.5) - size * 0.5 + r;
    return length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - r;
}`;
const BLEND = `
uniform vec4 way;
uniform float stops[4];
uniform vec4 tones[4];
vec4 blend(float t) {
    vec4 c = tones[0];
    for (int i = 1; i < 4; i++)
        c = mix(c, tones[i], clamp((t - stops[i - 1]) / max(stops[i] - stops[i - 1], 0.00001), 0.0, 1.0));
    return c;
}`;
const LINEAR = 'blend(dot(at - way.xy, way.zw))';

// What fills it: declarations, and code that sets `c`.
const PAINTS = {
    flat: ['uniform vec4 tone;', 'c = tone;'],
    picture: ['uniform vec4 look;', `
        vec2 uv = at * look.xy + look.zw;
        c = texture2D(cogl_sampler0, uv) * step(0.0, uv.x) * step(uv.x, 1.0) * step(0.0, uv.y) * step(uv.y, 1.0);`],
    // The corners keep their size, or are `grow` times as large; what is between them is the middle of the picture.
    nine: ['uniform vec4 look; uniform float grow;', `
        vec2 far = look.xy - (look.zw - at) / grow;
        vec2 uv = mix(min(at / grow, look.xy * 0.5), max(far, look.xy * 0.5), step(look.zw * 0.5, at));
        c = texture2D(cogl_sampler0, uv / look.xy);`],
    linear: [BLEND, `c = ${LINEAR};`],
    radial: [BLEND, 'c = blend(length((at - way.xy) * way.zw));'],
    glass: ['uniform vec4 look; uniform vec2 rim; uniform float vivid;', `
        c = vec4(texture2D(cogl_sampler0, clamp(at * look.xy + look.zw, vec2(0.0), rim)).rgb, 1.0);
        c.rgb = clamp(mix(vec3(dot(c.rgb, vec3(0.213, 0.715, 0.072))), c.rgb, vivid), 0.0, 1.0);`],
    // Only how dense it is, in black.
    shade: ['uniform vec4 look; uniform vec2 rim;', `
        c = vec4(0.0, 0.0, 0.0, texture2D(cogl_sampler0, clamp(at * look.xy + look.zw, vec2(0.0), rim)).a);`],
};
const MASKS = {
    '': ['', ''],
    picture: ['uniform vec4 look1;', `
        vec2 uv1 = at * look1.xy + look1.zw;
        c *= texture2D(cogl_sampler1, uv1).a * step(0.0, uv1.x) * step(uv1.x, 1.0) * step(0.0, uv1.y) * step(uv1.y, 1.0);`],
    linear: [BLEND, `c *= ${LINEAR}.a;`],
};
// `pen`: radius, half the thickness of the line, how many of its pixels are one on the screen.
const SHAPES = {
    '': ['', ''],
    fill: ['uniform vec4 box; uniform vec3 pen;', 'c *= clamp(0.5 - away(at - box.xy, box.zw, pen.x) / pen.z, 0.0, 1.0);'],
    line: ['uniform vec4 box; uniform vec3 pen;', 'c *= clamp(0.5 + (pen.y - abs(away(at - box.xy, box.zw, pen.x))) / pen.z, 0.0, 1.0);'],
};

// The same as in the shaders: how far a point is outside of a rounded box, negative inside.
export function away(x, y, w, h, r) {
    const [qx, qy] = [Math.abs(x - w / 2) - w / 2 + r, Math.abs(y - h / 2) - h / 2 + r];
    return Math.hypot(Math.max(qx, 0), Math.max(qy, 0)) + Math.min(Math.max(qx, qy), 0) - r;
}

const templates = new Map();
const places = new Map();

function template(paint, mask, shape, clips) {
    const key = `${paint}|${mask}|${shape}|${clips}`;
    let p = templates.get(key);
    if (p)
        return p;
    const parts = [PAINTS[paint], MASKS[mask], SHAPES[shape]];
    let declare = `uniform vec4 quad;\nuniform float fade;\n${ROUND}\n${parts.map(x => x[0]).join('\n')}\n`;
    let code = `vec2 at = cogl_tex_coord0_in.xy * quad.zw + quad.xy;\nvec4 c;\n${parts.map(x => x[1]).join('\n')}\n`;
    for (let i = 0; i < clips; i++) {
        declare += `uniform vec4 clip${i};\nuniform vec4 cut${i};\n`;
        code += `c *= clamp(0.5 - away(at * clip${i}.xy + clip${i}.zw, cut${i}.xy, cut${i}.z) / cut${i}.w, 0.0, 1.0);\n`;
    }
    p = plain();
    if (mask === 'picture')
        second(p);
    const s = Cogl.Snippet.new(Cogl.SnippetHook.FRAGMENT, declare, null);
    s.set_replace(`${code}cogl_color_out = c * fade;`);
    p.add_snippet(s);
    templates.set(key, p);
    return p;
}

let white = null;
// The first layer is always there, because the place in the rectangle comes with it.
function plain() {
    const p = Cogl.Pipeline.new(context());
    white ??= Cogl.Texture2D.new_from_data(context(), 1, 1, Cogl.PixelFormat.BGRA_8888_PRE, 4, new Uint8Array([255, 255, 255, 255]));
    p.set_layer_texture(0, white);
    edge(p, 0);
    return p;
}
function second(p) {
    p.set_layer_texture(1, white);
    edge(p, 1);
}
function edge(p, layer) {
    p.set_layer_wrap_mode(layer, Cogl.PipelineWrapMode.CLAMP_TO_EDGE);
    p.set_layer_filters(layer, Cogl.PipelineFilter.LINEAR, Cogl.PipelineFilter.LINEAR);
}

const same = (a, b) => {
    for (let i = 0; i < b.length; i++) {
        if (a[i] !== b[i])
            return false;
    }
    return true;
};

// A pipeline that remembers what it was told, so that only what has changed goes to the driver.
export class Brush {
    constructor(paint, mask, shape, clips) {
        this._p = template(paint, mask, shape, clips).copy();
        this._told = new Map();
        this._textures = [null, null];
    }

    texture(layer, t) {
        if (this._textures[layer] !== t) {
            this._textures[layer] = t;
            this._p.set_layer_texture(layer, t);
        }
    }

    // `values` may be used again by the caller. `parts`: how many numbers belong together.
    tell(name, values, parts = values.length) {
        const was = this._told.get(name);
        if (was && was.length === values.length && same(was, values))
            return;
        this._told.set(name, values.slice());
        let at = places.get(name);
        if (at === undefined)
            places.set(name, at = this._p.get_uniform_location(name));
        this._p.set_uniform_float(at, parts, values.length / parts, values);
    }

    draw(fb, x, y, w, h) {
        fb.draw_rectangle(this._p, x, y, x + w, y + h);
    }
}

// A picture to paint into, which grows in steps and not with every pixel. The memory is on the graphics card, where
// the garbage collector does not see how much it is, so what is given back is used again.
const pool = [];
const MOST = 8;

export class Sheet {
    // Whether what was in it is still there.
    fit(w, h) {
        [w, h] = [Math.max(1, w), Math.max(1, h)];
        if (this.fb && w <= this.w && h <= this.h && w * h * 6 > this.w * this.h)
            return true;
        this.free();
        const [W, H] = [Math.ceil(w / 64) * 64, Math.ceil(h / 64) * 64];
        const i = pool.findIndex(p => p.w >= W && p.h >= H && p.w * p.h <= W * H * 2);
        Object.assign(this, i < 0 ? sheet(W, H) : pool.splice(i, 1)[0]);
        return false;
    }

    free() {
        if (this.fb && pool.push({tex: this.tex, fb: this.fb, w: this.w, h: this.h}) > MOST)
            pool.shift();
        this.fb = this.tex = null;
    }
}
function sheet(w, h) {
    const tex = Cogl.Texture2D.new_with_size(context(), w, h);
    const fb = Cogl.Offscreen.new_with_texture(tex);
    fb.orthographic(0, 0, w, h, 0, 1);
    return {tex, fb, w, h};
}

// The blur works on a quarter of the size.
const LESS = 4;
// Every width has a shader of its own, which looks at more places the wider it is. A very long one takes the graphics
// driver down, and so many of them are only there if a width moves.
const WIDEST = 200;
const WIDTHS = 60;
const passes = new Map();

function pass(key, declare, code, layers = 1) {
    let p = passes.get(key);
    if (!p) {
        p = plain();
        if (layers > 1)
            second(p);
        p.set_blend('RGBA = ADD(SRC_COLOR, 0)');
        const s = Cogl.Snippet.new(Cogl.SnippetHook.FRAGMENT, `uniform vec2 texel; uniform vec2 rim;\n${declare}`, null);
        s.set_replace(`vec2 uv = cogl_tex_coord0_in.xy;\n${code}`);
        p.add_snippet(s);
        passes.set(key, p);
    }
    return p;
}
const shrink = () => pass('shrink', '', `
    vec4 c = vec4(0.0);
    for (int i = 0; i < 4; i++)
        c += texture2D(cogl_sampler0, min(uv + texel * vec2(i < 2 ? -1.0 : 1.0, i == 0 || i == 2 ? -1.0 : 1.0), rim));
    cogl_color_out = c * 0.25;`);
// A bell curve, two neighbours with each look.
function smear(sigma, across) {
    const key = `${sigma.toFixed(2)}${across}`;
    if (passes.has(key))
        return passes.get(key);
    if (passes.size > WIDTHS)
        passes.clear();
    const reach = Math.max(1, Math.ceil(sigma * 2.7));
    const g = i => Math.exp(-i * i / (2 * sigma * sigma));
    let all = 1;
    const looks = [];
    for (let i = 1; i <= reach; i += 2) {
        const [a, b] = [g(i), g(i + 1)];
        looks.push([i + b / (a + b), a + b]);
        all += 2 * (a + b);
    }
    const way = across ? 'vec2(texel.x, 0.0)' : 'vec2(0.0, texel.y)';
    const code = looks.map(([at, k]) => `
    c += (texture2D(cogl_sampler0, min(uv + way * ${at.toFixed(5)}, rim)) + texture2D(cogl_sampler0, max(uv - way * ${at.toFixed(5)}, texel * 0.5))) * ${(k / all).toFixed(6)};`).join('');
    return pass(key, '', `
    vec2 way = ${way};
    vec4 c = texture2D(cogl_sampler0, min(uv, rim)) * ${(1 / all).toFixed(6)};${code}
    cogl_color_out = c;`);
}

// `fw`×`fh` pixels of one sheet onto `w`×`h` of the other.
const pair = [0, 0];
function run(p, from, to, w, h, fw, fh) {
    p.set_layer_texture(0, from.tex);
    pair[0] = 1 / from.w;
    pair[1] = 1 / from.h;
    p.set_uniform_float(p.get_uniform_location('texel'), 2, 1, pair);
    // Half a pixel before the end, or what lies behind it would creep in.
    pair[0] = (fw - 0.5) / from.w;
    pair[1] = (fh - 0.5) / from.h;
    p.set_uniform_float(p.get_uniform_location('rim'), 2, 1, pair);
    to.fb.draw_textured_rectangle(p, 0, 0, w, h, 0, 0, fw / from.w, fh / from.h);
    // The next one uses the same sheets again, so this must have happened before.
    to.fb.flush();
}

const half = new Sheet();
const spare = new Sheet();

// A blurred picture. `x`, `y`, `w`, `h` say which part of its owner's space is in it, `kx`, `ky` how that becomes
// places in the texture.
export class Haze {
    constructor() {
        this._sheet = new Sheet();
        this.ready = false;
    }

    get tex() {
        return this._sheet.tex;
    }

    // `pw`×`ph` pixels of a sheet, which show `box`.
    blur(from, pw, ph, box, sigma) {
        sigma = Math.min(Math.max(sigma, 1), WIDEST);
        const [sw, sh] = [Math.ceil(pw / LESS), Math.ceil(ph / LESS)];
        half.fit(sw, sh);
        this._sheet.fit(sw, sh);
        const s = this._sheet;
        run(shrink(), from, s, sw, sh, pw, ph);
        run(smear(sigma / LESS, true), s, half, sw, sh, sw, sh);
        run(smear(sigma / LESS, false), half, s, sw, sh, sw, sh);
        const {x, y, w, h} = box;
        Object.assign(this, {x, y, w, h, kx: sw / (w * s.w), ky: sh / (h * s.h), rx: (sw - 0.5) / s.w, ry: (sh - 0.5) / s.h, ready: true});
    }

    // A texture with `room` around it for what spreads.
    soften(tex, w, h, room, sigma) {
        const [W, H] = [w + room * 2, h + room * 2];
        spare.fit(W, H);
        spare.fb.clear4f(Cogl.BufferBit.COLOR, 0, 0, 0, 0);
        const p = pass('copy', '', 'cogl_color_out = texture2D(cogl_sampler0, uv);');
        p.set_layer_texture(0, tex);
        spare.fb.draw_rectangle(p, room, room, room + w, room + h);
        spare.fb.flush();
        this.blur(spare, W, H, {x: -room, y: -room, w: W, h: H}, sigma);
    }

    free() {
        this._sheet.free();
        this.ready = false;
    }
}

// What of `after` was not there in `before`, dense where they differ.
export function added(before, after, w, h) {
    const p = pass('added', '', `
    vec4 now = texture2D(cogl_sampler0, uv);
    vec3 d = abs(now.rgb - texture2D(cogl_sampler1, uv).rgb);
    float there = smoothstep(0.002, 0.008, max(d.r, max(d.g, d.b)));
    cogl_color_out = vec4(now.rgb * there, there);`, 2);
    spare.fit(w, h);
    p.set_layer_texture(1, before.tex);
    run(p, after, spare, w, h, w, h);
    return spare;
}

// Without a program no picture stays. The shaders do: they take long to make, and there are only a few.
export function rest() {
    spare.free();
    half.free();
    pool.length = 0;
    for (const p of passes.values()) {
        p.set_layer_texture(0, white);
        if (p.get_n_layers() > 1)
            p.set_layer_texture(1, white);
    }
}

// Nothing stays when the extension goes.
export function forget() {
    rest();
    templates.clear();
    places.clear();
    passes.clear();
    white = null;
}

// Where a page is in the framebuffer: its pixels are `x * k` from `x`, `y` there. The viewport is the whole stage, whatever part
// of it the framebuffer shows, so this is right for screens and for screenshots.
export function sight(fb, page) {
    const k = fb.get_viewport_width() / global.stage.width;
    return {k: page.scale_x * k, x: fb.get_viewport_x() + page.x * k, y: fb.get_viewport_y() + page.y * k};
}
