// The place of GNOME's top bar and of the dock: out of sight while Smooth has its own bar, and back when it leaves.
//
// Both stay switched on and go on working where they are, only that nobody sees them and the pointer goes through
// them. So nothing has to be built again when they come back.
import Clutter from 'gi://Clutter';
import Meta from 'gi://Meta';
import Shell from 'gi://Shell';
import {Dash} from 'resource:///org/gnome/shell/ui/dash.js';
import * as Main from 'resource:///org/gnome/shell/ui/main.js';
import {screenById, toStage} from './space.js';

// What both Ubuntu's dock and Dash to Dock, which it is made from, call theirs.
const DOCK = 'dashtodockContainer';

export function make(host) {
    const layout = Main.layoutManager;
    let trial = true;
    let wanted = false;
    let hidden = false;
    // actor → how to put it back.
    const away = new Map();

    // Keep `actor` at a value, whoever else would like another, until the returned function gives it a new one.
    function pin(actor, property, value) {
        const set = () => {
            if (actor[property] === value)
                return;
            actor.remove_transition(property);
            actor[property] = value;
        };
        set();
        const signal = actor.connect(`notify::${property}`, set);
        return next => {
            actor.disconnect(signal);
            actor[property] = next;
        };
    }
    function putAway(actor) {
        const data = layout._trackedActors[layout._findActor(actor)];
        if (away.has(actor) || !data)
            return;
        const struts = data.affectsStruts;
        data.affectsStruts = false;
        const back = pin(actor, 'opacity', 0);
        Shell.util_set_hidden_from_pick(actor, true);
        const signal = actor.connect('destroy', () => away.delete(actor));
        away.set(actor, () => {
            actor.disconnect(signal);
            data.affectsStruts = struts;
            Shell.util_set_hidden_from_pick(actor, false);
            // Not what it was: the dock may have been in the middle of fading in.
            back(255);
        });
    }
    // GNOME's own, at the bottom of the overview where there is no dock. The dock puts its own in the place of
    // `Main.overview.dash`, so it is looked for.
    const dash = Main.overview._overview.controls.get_children().find(a => a instanceof Dash);
    const docks = () => layout.uiGroup.get_children().filter(a => a.name === DOCK);
    function hide() {
        if (hidden)
            return;
        hidden = true;
        [layout.panelBox, ...docks()].forEach(putAway);
        if (dash) {
            const used = dash.visible || docks().length > 0;
            const back = pin(dash, 'visible', false);
            // GNOME goes on filling it, and asks for the size of an icon that was never drawn, because the dash is out of
            // sight. It would stop there, and the dash would be empty when it comes back.
            dash._adjustIconSize = () => {
                [...dash._box.get_children(), dash._showAppsIcon].forEach(a => a.child?._delegate?.icon?.ensure_style());
                Dash.prototype._adjustIconSize.call(dash);
            };
            away.set(dash, () => {
                delete dash._adjustIconSize;
                // A dock may have been switched on or off in the meantime.
                back(used && docks().length === 0);
            });
        }
        // It keeps the pointer in the corner of a bar that is not there.
        layout._destroyPanelBarrier();
        layout._queueUpdateRegions();
    }
    function show() {
        if (!hidden)
            return;
        hidden = false;
        [...away.values()].forEach(back => back());
        away.clear();
        layout._updatePanelBarrier();
        layout._queueUpdateRegions();
    }
    // The lock screen has nothing of Smooth's, and the menu to switch off and the keyboard layout are in the top bar.
    const look = () => (wanted && !Main.sessionMode.isLocked ? hide : show)();
    const lock = Main.sessionMode.connect('updated', look);
    function want(on) {
        wanted = on && !trial;
        look();
    }
    // The dock builds itself anew when a screen comes or one of its settings changes. GNOME hears of the space it
    // wants only after it is there.
    const signal = layout.uiGroup.connect('child-added', (_g, actor) => {
        if (hidden && actor.name === DOCK)
            Promise.resolve().then(() => hidden && docks().includes(actor) && (putAway(actor), layout._queueUpdateRegions()));
    });

    // Room for the bar of Smooth: an actor nobody sees, which GNOME keeps maximised windows off.
    const strips = new Map();
    function strip({id, screen, top, height}) {
        const s = screenById(screen);
        if (trial || !s)
            return;
        let actor = strips.get(id);
        if (!actor) {
            actor = new Clutter.Actor({name: 'smooth-strip'});
            strips.set(id, actor);
            layout.addChrome(actor, {affectsStruts: true});
        }
        // Rather a point too much than a bar that covers a line of a window.
        const h = Math.min(Math.max(Math.ceil(height / s.scale - 0.01) || 0, 0), Math.floor(s.l.h / 2));
        actor.set_position(s.l.x, top ? s.l.y : s.l.y + s.l.h - h);
        actor.set_size(s.l.w, h);
    }
    function forget(id) {
        const actor = strips.get(id);
        if (!strips.delete(id))
            return;
        layout.removeChrome(actor);
        actor.destroy();
    }

    // Windows put away for the desktop, the one in front last.
    let put = [];
    function toggleDesktop() {
        const all = global.display.get_tab_list(Meta.TabList.NORMAL_ALL, global.workspace_manager.get_active_workspace());
        const shown = global.display.sort_windows_by_stacking(all.filter(w => !w.minimized && w.can_minimize()));
        if (shown.length > 0) {
            put = [...put.filter(w => all.includes(w) && w.minimized), ...shown];
            shown.forEach(w => w.minimize());
            return true;
        }
        const back = put.filter(w => all.includes(w) && w.minimized);
        put = [];
        back.forEach(w => w.unminimize());
        back.at(-1)?.activate(global.get_current_time());
        return true;
    }

    // The bubble for volume and brightness. It shows, and the program says whether its own does the job.
    const {osdWindowManager: osd} = Main;
    const showOne = osd._showOsdWindow;
    osd._showOsdWindow = function (...args) {
        showOne.apply(this, args);
        // Once, however many screens it is on.
        if (args[0] === this._osdWindows.findIndex(w => w.visible))
            host.emit('bar.bubble');
    };

    return {
        methods: {
            'bar.hide': () => want(true),
            'bar.show': () => want(false),
            'bar.hidden': () => wanted,
            'bar.strip': strip,
            'bar.forget': forget,
            'bar.desktop': toggleDesktop,
            'bar.run': () => {
                if (!Main.sessionMode.hasRunDialog)
                    return false;
                Main.openRunDialog();
                return true;
            },
            'bar.hide_bubble': () => osd.hideAll(),
        },
        greeted(who) {
            trial = who.trial !== false;
        },
        gone() {
            want(false);
            [...strips.keys()].forEach(forget);
            put = [];
            trial = true;
        },
        destroy() {
            this.gone();
            Main.sessionMode.disconnect(lock);
            layout.uiGroup.disconnect(signal);
            // The one of the class shows through again.
            delete osd._showOsdWindow;
        },
    };
}
