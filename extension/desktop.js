// Screens, the pointer, and starting things: what `platform/util.rs` asks for.
import Clutter from 'gi://Clutter';
import Gio from 'gi://Gio';
import * as Main from 'resource:///org/gnome/shell/ui/main.js';
import {showScreenshotUI} from 'resource:///org/gnome/shell/ui/screenshot.js';
import {screens, toPixels} from './space.js';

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
        destroy() {
            Main.layoutManager.disconnect(signal);
        },
    };
}
