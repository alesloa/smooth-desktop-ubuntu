// Two ways to say where something is. GNOME counts in logical units: a screen at 150 % is smaller there than its
// pixels. Smooth counts in pixels, so that what it paints is sharp. A screen keeps its pixels, and its corner lies
// at the logical one times the largest scale of all screens; that way no two screens overlap.
//
// Everything that goes over the line is in Smooth's pixels. Only this file converts.
import * as Main from 'resource:///org/gnome/shell/ui/main.js';

const largest = () => Math.max(1, ...Main.layoutManager.monitors.map(m => m.geometry_scale ?? 1), ...Main.layoutManager.monitors.map(m => scaleOf(m.index)));

export function scaleOf(index) {
    return global.display.get_monitor_scale(index);
}

// All screens: `id` is what Smooth calls them, `index` what GNOME does; x, y, w, h in pixels, `l` the logical box.
export function screens() {
    const k = largest();
    const manager = global.backend.get_monitor_manager();
    const names = new Map();
    for (const m of manager.get_logical_monitors())
        names.set(m.get_number(), m.get_monitors()[0]?.get_connector() ?? `${m.get_number()}`);
    return Main.layoutManager.monitors.map(m => {
        const scale = scaleOf(m.index);
        const name = names.get(m.index) ?? `${m.index}`;
        return {
            id: idOf(name), index: m.index, name, scale,
            x: Math.round(m.x * k), y: Math.round(m.y * k), w: Math.round(m.width * scale), h: Math.round(m.height * scale),
            primary: m.index === Main.layoutManager.primaryIndex,
            l: {x: m.x, y: m.y, w: m.width, h: m.height},
        };
    });
}

// The same connector has the same number, whatever else is plugged in. Never 0, which means no screen.
function idOf(name) {
    let h = 7;
    for (const c of name)
        h = (h * 31 + c.codePointAt(0)) % 0x3fffffff;
    return h + 1;
}

const away = (x, y, b) => Math.hypot(Math.max(b.x - x, x - (b.x + b.w - 1), 0), Math.max(b.y - y, y - (b.y + b.h - 1), 0));
const nearest = (list, x, y, box) => list.reduce((best, s) => away(x, y, box(s)) < away(x, y, box(best)) ? s : best, list[0]);

export function screenById(id) {
    return screens().find(s => s.id === id) ?? null;
}
export function screenByIndex(index) {
    return screens().find(s => s.index === index) ?? null;
}

// A point of the stage in pixels of Smooth.
export function toPixels(x, y, list = screens()) {
    const s = nearest(list, x, y, q => q.l);
    return s ? [Math.round(s.x + (x - s.l.x) * s.scale), Math.round(s.y + (y - s.l.y) * s.scale)] : [0, 0];
}
// A point in pixels of Smooth on the stage.
export function toStage(x, y, list = screens()) {
    const s = nearest(list, x, y, q => q);
    return s ? [s.l.x + (x - s.x) / s.scale, s.l.y + (y - s.y) / s.scale] : [0, 0];
}
// A box of the stage ({x, y, width, height}) as [x, y, w, h] in pixels, by the screen most of it is on.
export function boxToPixels(b, index = global.display.get_monitor_index_for_rect(b)) {
    const s = screenByIndex(index) ?? screens()[0];
    return s ? [Math.round(s.x + (b.x - s.l.x) * s.scale), Math.round(s.y + (b.y - s.l.y) * s.scale), Math.round(b.width * s.scale), Math.round(b.height * s.scale)] : [0, 0, 0, 0];
}
