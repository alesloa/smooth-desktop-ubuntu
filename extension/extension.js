// Smooth inside GNOME Shell. Every part lives in a file of its own and exports `make(host)`, which returns
// `{methods, greeted, gone, destroy}`; see host.js for what they are.
import {Extension} from 'resource:///org/gnome/shell/extensions/extension.js';
import * as Main from 'resource:///org/gnome/shell/ui/main.js';
import {Host} from './host.js';

// In this order they come; they go the other way round.
const PARTS = ['scene', 'wins', 'input', 'keys', 'layout', 'taskbar', 'flight', 'clipboard', 'notify', 'apps', 'light', 'drag', 'desktop'];

export default class Smooth extends Extension {
    async enable() {
        const host = new Host(this.metadata.fingerprint);
        this._host = host;
        this._parts = [];
        // At the end of the session GNOME takes its actors down and then goes on for a while. We have to be gone by then.
        this._end = Main.layoutManager.uiGroup.connect('destroy', () => this.disable());
        for (const name of PARTS) {
            try {
                const {make} = await import(`./${name}.js`);
                // It may have been switched off in the meantime.
                if (this._host !== host)
                    return;
                const part = make(host);
                this._parts.push(part);
                host.add(part);
            } catch (e) {
                console.error(e, `smooth: ${name}`);
            }
        }
        try {
            host.listen();
            console.log('smooth: ready');
        } catch (e) {
            // GNOME would not switch off again what did not come up.
            console.error(e, 'smooth: no program can reach us');
        }
    }

    disable() {
        if (!this._host)
            return;
        Main.layoutManager.uiGroup.disconnect(this._end);
        this._host.close();
        this._host = null;
        for (const part of this._parts.reverse()) {
            // Whatever goes wrong with one, the others are undone.
            try {
                part.destroy?.();
            } catch (e) {
                console.error(e, 'smooth: cannot take a part down');
            }
        }
        this._parts = [];
    }
}
