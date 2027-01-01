// The keyboard layouts and input methods somebody has chosen in GNOME: which one is on, and the next one. GNOME
// changes them; its own menu and shortcut go on working beside this.
import {getInputSourceManager} from 'resource:///org/gnome/shell/ui/status/keyboard.js';

export function make(host) {
    const manager = getInputSourceManager();
    // Kept by number, not as a list.
    const sources = () => Object.values(manager.inputSources);
    const nameOf = s => `${s.type}:${s.id}`;
    const now = () => {
        const all = sources();
        const {currentSource: on} = manager;
        return {
            at: on ? Math.max(all.findIndex(s => nameOf(s) === nameOf(on)), 0) : 0,
            all: all.map(s => ({id: nameOf(s), code: s.shortName, name: s.displayName})),
        };
    };
    let last = '';
    const tell = () => {
        const it = now();
        const text = JSON.stringify(it);
        if (text !== last)
            host.emit('layout.changed', it);
        last = text;
    };
    const signals = ['current-source-changed', 'sources-changed'].map(name => manager.connect(name, tell));
    return {
        methods: {
            'layout.now': now,
            'layout.next': back => {
                const all = sources();
                if (all.length > 1)
                    all[(now().at + (back === true ? all.length - 1 : 1)) % all.length].activate(true);
                return now();
            },
        },
        greeted() {
            last = JSON.stringify(now());
        },
        destroy() {
            signals.forEach(id => manager.disconnect(id));
        },
    };
}
