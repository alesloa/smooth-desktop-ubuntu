// Windows of other programs: which there are, and what can be done with them. `platform/wins.rs` keeps the list, so
// that it can answer from memory; here it is gathered, at most once per turn of the main loop, and sent when something
// in it has changed.
import Gio from 'gi://Gio';
import GLib from 'gi://GLib';
import Meta from 'gi://Meta';
import Mtk from 'gi://Mtk';
import Shell from 'gi://Shell';
import * as Main from 'resource:///org/gnome/shell/ui/main.js';
import {boxToPixels, screenById, screens, toStage} from './space.js';
import {idOf, windowById} from './windows.js';

const T = Meta.WindowType;
const ORDINARY = [T.NORMAL, T.DIALOG, T.MODAL_DIALOG];
const MENUS = [T.MENU, T.DROPDOWN_MENU, T.POPUP_MENU, T.COMBO];
// What of a window is in the list. Its place is, too, but that changes with every step of the mouse.
const TOLD = [
    'title', 'minimized', 'maximized-horizontally', 'maximized-vertically', 'fullscreen', 'demands-attention', 'urgent', 'skip-taskbar',
    'on-all-workspaces', 'wm-class', 'gtk-application-id', 'window-type', 'resizeable', 'is-alive',
].map(p => `notify::${p}`);
// While a window is dragged this often is enough, in milliseconds.
const MOVES = 30;
// How long whoever wants to come to the front may do so, in milliseconds.
const FORWARD = 5000;
// No window goes further, in units of GNOME.
const FAR = 1e5;
// GNOME itself has the keyboard: its overview, one of its menus, a question of its own.
const SHELL = -1;

const now = () => global.display.get_current_time_roundtrip();

// The window itself, or the dialog of it that was used last.
function latest(w) {
    let best = w;
    w.foreach_transient(t => {
        if (ORDINARY.includes(t.get_window_type()) && t.get_user_time() > best.get_user_time())
            best = t;
        return true;
    });
    return best;
}

// Whether the desktop knows it for a game: by its menu entry, or because Steam started it.
function isGame(w, app) {
    const kinds = app?.get_app_info()?.get_categories?.() ?? '';
    return kinds.split(';').includes('Game') || /^steam_app_\d+$/.test(w.get_wm_class() ?? '');
}

export function make(host) {
    const {display, workspace_manager: spaces, stage} = global;
    const tracker = Shell.WindowTracker.get_default();
    const self = new Gio.Credentials().get_unix_pid();
    // Whose signals are ours.
    const mine = {};
    let source = 0;
    let last = '';
    let follow = false;
    // The one somebody moves or sizes right now.
    let dragging = null;
    let forward = 0;

    const describe = (w, all) => {
        const app = tracker.get_window_app(w);
        const b = w.get_frame_rect();
        const home = w.get_monitor();
        const at = all.filter(({index, l}) => index === home || b.x < l.x + l.w && b.x + b.width > l.x && b.y < l.y + l.h && b.y + b.height > l.y);
        // First the screen it belongs to, then those it reaches into.
        at.sort((p, q) => (q.index === home) - (p.index === home));
        const type = w.get_window_type();
        return {
            id: idOf(w), title: w.get_title() ?? '', app: app?.get_id() ?? '', pid: Math.max(0, w.get_pid()),
            main: idOf(w.find_root_ancestor()),
            screen: all.find(s => s.index === home)?.id ?? 0,
            at: at.map(s => [s.id, ...boxToPixels(b, s.index)]),
            // What a taskbar shows, and whether it is on the workspace that is open.
            task: ORDINARY.includes(type) && !w.is_skip_taskbar() && !w.get_transient_for(),
            here: w.located_on_workspace(spaces.get_active_workspace()),
            desktop: type === T.DESKTOP,
            min: w.minimized, max: w.is_maximized(), full: w.is_fullscreen(),
            sized: w.resizeable, moves: w.allows_move(), up: w.can_maximize(), down: w.can_minimize(),
            attention: w.demands_attention || w.urgent,
            game: isGame(w, app), alive: w.is_alive,
            // What X calls it, for windows that come through Xwayland.
            x: w.get_client_type() === Meta.WindowClientType.X11 ? parseInt(w.get_description(), 16) : 0,
        };
    };
    const read = () => {
        const all = screens();
        const windows = display.list_all_windows().filter(w => !MENUS.includes(w.get_window_type()) && w.get_window_type() !== T.TOOLTIP);
        // In the order of use, those that were put away last.
        const order = new Map(display.get_tab_list(Meta.TabList.NORMAL_ALL, spaces.get_active_workspace()).map((w, i) => [w, i]));
        const place = w => order.get(w) ?? order.size;
        windows.sort((a, b) => place(a) - place(b));
        const list = windows.map(w => describe(w, all));
        const open = global.get_window_actors().filter(a => a.visible && MENUS.includes(a.meta_window?.get_window_type())).map(a => a.meta_window.get_pid());
        const busy = ![Shell.ActionMode.NONE, Shell.ActionMode.NORMAL].includes(Main.actionMode);
        return {
            // One of Smooth's own comes first; `input.js` knows which.
            active: host.focused || (busy ? SHELL : idOf(display.focus_window)),
            // Who draws the desktop: GNOME Shell, and whoever puts the icons on it.
            shell: [self, ...list.filter(w => w.desktop).map(w => w.pid)],
            menus: [...new Set(open)].sort((a, b) => a - b),
            drag: idOf(dragging),
            screens: all.map(s => {
                const {x, y, width, height} = Main.layoutManager.getWorkAreaForMonitor(s.index);
                return {id: s.id, scale: s.scale, box: [s.x, s.y, s.w, s.h], work: boxToPixels({x, y, width, height}, s.index)};
            }),
            all: list,
        };
    };

    const send = () => {
        source = 0;
        const list = read();
        const text = JSON.stringify(list);
        if (text !== last) {
            last = text;
            host.emit('wins.changed', list);
        }
        return GLib.SOURCE_REMOVE;
    };
    const changed = () => {
        if (!source && host.connected)
            source = GLib.idle_add(GLib.PRIORITY_DEFAULT, send);
    };
    // A window that is being dragged is only followed when somebody wants to know; at the end it is looked at anyway.
    const moved = () => {
        if (!dragging)
            changed();
        else if (follow && !source && host.connected)
            source = GLib.timeout_add(GLib.PRIORITY_DEFAULT, MOVES, send);
    };
    const forget = () => {
        if (source)
            GLib.source_remove(source);
        source = 0;
        [last, follow, forward] = ['', false, 0];
    };

    const watch = w => {
        w.connectObject(...TOLD.flatMap(s => [s, changed]), 'workspace-changed', changed, 'shown', changed,
            'position-changed', moved, 'size-changed', moved, 'notify::minimized', () => shrinkTo(w), 'unmanaged', () => {
                told.delete(w);
                // GNOME's list of who listens to whom would keep the window for ever.
                w.disconnectObject(mine);
                changed();
            }, mine);
        changed();
    };
    const activate = w => {
        forward = 0;
        Main.activateWindow(latest(w), now());
    };

    display.list_all_windows().forEach(watch);
    display.connectObject(
        'window-created', (_d, w) => watch(w),
        'notify::focus-window', changed, 'restacked', changed, 'in-fullscreen-changed', changed, 'workareas-changed', changed,
        'window-entered-monitor', changed, 'window-left-monitor', changed,
        'grab-op-begin', (_d, w) => {
            dragging = w;
            changed();
        },
        'grab-op-end', () => {
            dragging = null;
            changed();
        },
        'window-demands-attention', (_d, w) => {
            if (GLib.get_monotonic_time() < forward)
                activate(w);
        }, mine);
    spaces.connectObject('active-workspace-changed', changed, mine);
    tracker.connectObject('tracked-windows-changed', changed, mine);
    stage.connectObject('notify::is-grabbed', changed, 'notify::key-focus', () => {
        // The program has already put down who has the keys, so it is told even if that is who had them before.
        last = '';
        changed();
    }, mine);
    Main.layoutManager.connectObject('monitors-changed', changed, mine);

    // GNOME says “… is ready” when a window asks for attention. With Smooth its icon hops instead.
    const crier = Main.windowAttentionHandler;
    let quiet = false;
    const hush = yes => {
        if (yes === quiet)
            return;
        quiet = yes;
        if (yes) {
            display.disconnectObject(crier);
        } else {
            const cry = crier._onWindowDemandsAttention.bind(crier);
            display.connectObject('window-demands-attention', cry, 'window-marked-urgent', cry, crier);
        }
    };

    // Where windows shrink to when they are put away, and grow from again. Without it GNOME takes the corner of the
    // screen. Window → its place `at`, what GNOME was told last `set`, and what somebody else had told it `before`.
    const told = new Map();
    host.homeOf = w => told.get(w)?.at ?? null;
    const homes = list => {
        const all = screens();
        const places = new Map((list ?? []).map(([id, ...rest]) => [id, rest]));
        for (const w of display.list_all_windows()) {
            const [screen, x, y, width, height] = places.get(idOf(w)) ?? [];
            const s = all.find(q => q.id === screen);
            const at = s ? [...toStage(x, y, [s]), width / s.scale, height / s.scale].map(Math.round) : [];
            if (at.length && at.every(v => Math.abs(v) < FAR) && at[2] > 0 && at[3] > 0) {
                const place = new Mtk.Rectangle({x: at[0], y: at[1], width: at[2], height: at[3]});
                told.set(w, {before: null, set: null, ...told.get(w), at: place});
                shrinkTo(w);
            } else if (told.has(w)) {
                notice(w);
                w.set_icon_geometry(told.get(w).before);
                told.delete(w);
            }
        }
    };
    // A dock that is out of sight goes on telling GNOME where its own icons are. That is what it gets back in the end.
    const notice = w => {
        const t = told.get(w);
        const [has, now] = w.get_icon_geometry();
        if (!has || !t.set || !now.equal(t.set))
            t.before = has ? now : null;
    };
    // For the same reason it is said again right before it is needed.
    const shrinkTo = w => {
        const t = told.get(w);
        if (!t)
            return;
        notice(w);
        w.set_icon_geometry(t.at);
        t.set = t.at;
    };

    // Does something with a window, if it is still there.
    const on = f => p => {
        const w = windowById(p?.w ?? p);
        if (w)
            f(w, p);
    };
    return {
        methods: {
            'wins.list': read,
            'wins.follow': yes => (follow = yes),
            'wins.let_forward': () => (forward = GLib.get_monotonic_time() + FORWARD * 1000),
            'wins.homes': homes,
            'wins.activate': on(activate),
            'wins.minimize': on(w => w.minimize()),
            'wins.maximize': on(w => w.maximize()),
            'wins.restore': on(w => w.unmaximize()),
            'wins.close': on(w => w.delete(now())),
            // To a box of pixels on a screen; without a box it goes there as it is, maximised or full-screen.
            'wins.move': on((w, {screen, box}) => {
                const s = screenById(screen);
                if (!s)
                    return;
                if (w.minimized)
                    w.unminimize();
                if (!box) {
                    w.move_to_monitor(s.index);
                    return;
                }
                if (w.get_maximize_flags())
                    w.set_unmaximize_flags(Meta.MaximizeFlags.BOTH);
                const [x, y] = toStage(box[0], box[1], [s]);
                const at = [x, y, box[2] / s.scale, box[3] / s.scale].map(Math.round);
                if (at.every(v => Math.abs(v) < FAR) && at[2] > 0 && at[3] > 0)
                    w.move_resize_frame(true, ...at);
            }),
        },
        greeted({trial}) {
            forget();
            hush(!trial);
            changed();
        },
        gone() {
            forget();
            homes([]);
            hush(false);
        },
        destroy() {
            this.gone();
            for (const o of [display, spaces, tracker, stage, Main.layoutManager, Main.layoutManager.panelBox, ...display.list_all_windows()])
                o.disconnectObject(mine);
        },
    };
}
