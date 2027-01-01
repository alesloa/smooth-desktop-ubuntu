// How bright the screens are, for `platform/power.rs`. GNOME can change that for the panel of a laptop and for screens
// that show HDR. It keeps a number of its own for each, which the keys for brightness count from, so whoever changes it
// has to go through here.
import * as Main from 'resource:///org/gnome/shell/ui/main.js';
import {screenById, screens} from './space.js';

export function make(host) {
    const manager = Main.brightnessManager;
    // While the program sets one itself, it knows.
    let own = false;
    const signals = ['user-update', 'changed'].map(name => manager.connect(name, () => own || host.emit('light.changed')));
    const scaleAt = index => manager.scales.find(s => s.monitor.get_number() === index);
    return {
        methods: {
            // `level` is null where GNOME cannot do it.
            'light.list': () => {
                const all = global.backend.get_monitor_manager().get_logical_monitors();
                return screens().map(({id, index}) => ({
                    id,
                    level: scaleAt(index)?.value ?? null,
                    cables: all.find(l => l.get_number() === index)?.get_monitors().map(m => m.get_connector()) ?? [],
                }));
            },
            'light.set': ({id, level}) => {
                const scale = scaleAt(screenById(id)?.index);
                if (!scale || !Number.isFinite(level))
                    return false;
                // Whoever drags a slider needs no bubble about it.
                manager._showOSD = () => {};
                own = true;
                try {
                    scale.value = level;
                } finally {
                    delete manager._showOSD;
                    own = false;
                }
                return true;
            },
        },
        destroy() {
            signals.forEach(id => manager.disconnect(id));
        },
    };
}
