// Screens, the pointer, and starting things: what `platform/util.rs` asks for.
import Clutter from 'gi://Clutter';
import Gio from 'gi://Gio';
import {BackgroundMenu} from 'resource:///org/gnome/shell/ui/backgroundMenu.js';
import * as Main from 'resource:///org/gnome/shell/ui/main.js';
import {PopupMenu, PopupSeparatorMenuItem} from 'resource:///org/gnome/shell/ui/popupMenu.js';
import {showScreenshotUI} from 'resource:///org/gnome/shell/ui/screenshot.js';
import {screens, toPixels} from './space.js';

// So many entries fit into the menu of the desktop.
const MOST = 8;

export function make(host) {
    // Buttons and either of the keys that exist twice, by the numbers Smooth has for them.
    const MASKS = {
        0x01: Clutter.ModifierType.BUTTON1_MASK, 0x04: Clutter.ModifierType.BUTTON2_MASK, 0x02: Clutter.ModifierType.BUTTON3_MASK,
        0x10: Clutter.ModifierType.SHIFT_MASK, 0x11: Clutter.ModifierType.CONTROL_MASK, 0x12: Clutter.ModifierType.MOD1_MASK,
        0x5b: Clutter.ModifierType.MOD4_MASK, 0x5c: Clutter.ModifierType.MOD4_MASK,
    };
    // Nobody has pressed anything in GNOME for these, so a start has to say that it is new. Otherwise a program that is
    // running already stays behind the others.
    const starting = () => global.create_app_launch_context(global.display.get_current_time_roundtrip(), -1);
    const signal = Main.layoutManager.connect('monitors-changed', () => host.emit('desk.monitors'));

    // Entries of ours in the menu of the empty desktop. Every screen has such a menu, and gets a new one with a new
    // picture on it, so they are put in when it opens. Menu → its entries.
    let entries = [];
    const filled = new Map();
    function fill(menu) {
        if (filled.has(menu))
            return;
        const items = entries.map(([name, text], i) => {
            const item = menu.addAction(text, () => host.emit('desk.chosen', name));
            menu.moveMenuItem(item, i);
            return item;
        });
        const line = new PopupSeparatorMenuItem();
        menu.addMenuItem(line, items.length);
        filled.set(menu, [...items, line]);
        menu.connectObject('destroy', () => filled.delete(menu), filled);
    }
    function setMenu(list) {
        entries = trial || !Array.isArray(list) ? [] : list.filter(e => Array.isArray(e) && e.length === 2 && e.every(t => typeof t === 'string' && t.length < 200)).slice(0, MOST);
        for (const [menu, items] of filled) {
            menu.disconnectObject(filled);
            items.forEach(i => i.destroy());
        }
        filled.clear();
        // The one of the class above shows through again.
        delete BackgroundMenu.prototype.open;
        if (entries.length > 0) {
            BackgroundMenu.prototype.open = function (...args) {
                fill(this);
                PopupMenu.prototype.open.apply(this, args);
            };
        }
    }
    let trial = true;
    return {
        methods: {
            'desk.monitors': () => screens().map(({id, name, x, y, w, h, scale, primary}) => ({id, name, x, y, w, h, scale, primary})),
            'desk.cursor': () => {
                const [x, y] = global.get_pointer();
                return toPixels(x, y);
            },
            'desk.pressed': key => (global.get_pointer()[2] & (MASKS[key] ?? 0)) !== 0,
            // For a program that is running already and is to come to the front.
            'desk.token': () => starting().get_startup_notify_id(null, []),
            // A sound of the sound theme, by the names freedesktop has for them.
            'desk.sound': name => global.display.get_sound_player().play_from_theme(name, 'Smooth', null),
            // What the Print key does. The picture that follows is one of the screen.
            'desk.screenshot': () => {
                host.emit('keys.picture');
                showScreenshotUI();
                return true;
            },
            'desk.menu': setMenu,
            'desk.idle': () => global.backend.get_core_idle_monitor().get_idletime(),
            // With a context of the shell's own, so the program that starts may take the keyboard.
            'desk.open': uri => Gio.AppInfo.launch_default_for_uri(uri, starting()),
            'desk.spawn': argv => {
                const launcher = new Gio.SubprocessLauncher({flags: Gio.SubprocessFlags.STDOUT_SILENCE | Gio.SubprocessFlags.STDERR_SILENCE});
                const token = starting().get_startup_notify_id(null, []);
                if (token) {
                    launcher.setenv('XDG_ACTIVATION_TOKEN', token, true);
                    launcher.setenv('DESKTOP_STARTUP_ID', token, true);
                }
                launcher.spawnv(argv);
                return true;
            },
        },
        greeted(who) {
            trial = who.trial !== false;
        },
        gone() {
            setMenu([]);
            trial = true;
        },
        destroy() {
            this.gone();
            Main.layoutManager.disconnect(signal);
        },
    };
}
