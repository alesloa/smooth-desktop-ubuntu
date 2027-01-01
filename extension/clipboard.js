// The clipboard: what is on it, who put it there, and putting something there ourselves. Which form is read, and what
// becomes of it, is up to the program. The middle mouse button has a clipboard of its own, which stays out of this.
import Gio from 'gi://Gio';
import GioUnix from 'gi://GioUnix';
import GLib from 'gi://GLib';
import Meta from 'gi://Meta';

const CLIPBOARD = Meta.SelectionType.SELECTION_CLIPBOARD;
// Password managers and private windows add this, with the word `secret` in it. Those made with GTK 4 cannot hand over
// a type without a slash in its name, and nothing comes.
const HINT = 'x-kde-passwordManagerHint';

// Turns the usual pair of `_async` and `_finish` into a promise.
const later = (start, finish) => new Promise((resolve, reject) => start((_o, r) => {
    try {
        resolve(finish(r));
    } catch (e) {
        reject(e);
    }
}));
const close = stream => later(f => stream.close_async(GLib.PRIORITY_DEFAULT, null, f), r => stream.close_finish(r));

export function make(host) {
    const selection = global.display.get_selection();
    const own = new Gio.Credentials().get_unix_pid();
    const several = new Several(selection);
    // Readings under way, by their ticket.
    const reads = new Map();
    let mine = false;
    let count = 1;
    let told = count;
    let owners = 0;
    let idle = 0;
    // `n` counts the copies. `left` is the one whose program has just ended.
    let now = {n: count, types: selection.get_mimetypes(CLIPBOARD), own: false, pid: 0, secret: false};
    let left = null;

    const transfer = (type, most, out, stop) =>
        later(f => selection.transfer_async(CLIPBOARD, type, most, out, stop, f), r => selection.transfer_finish(r));

    // The program may leave before it has answered. Then nobody knows, and it counts as a secret.
    async function isSecret() {
        try {
            const out = Gio.MemoryOutputStream.new_resizable();
            await transfer(HINT, 64, out, null);
            out.close(null);
            return ['secret', ''].includes(new TextDecoder().decode(out.steal_as_bytes().toArray()).trim());
        } catch {
            return true;
        }
    }

    function changed(_s, type, owner) {
        if (type !== CLIPBOARD)
            return;
        owners++;
        const types = selection.get_mimetypes(CLIPBOARD);
        const kept = owner instanceof Meta.SelectionSourceMemory;
        if (left && kept && !mine) {
            // A program has ended, and GNOME puts back what it had kept of its copy. That is no new one, and if it was
            // a secret, it still is.
            now = {...left, types};
            left = null;
            return;
        }
        // GNOME does it before anything else can happen.
        left = owner ? null : now;
        Promise.resolve().then(() => (left = null));
        // Only the program with the keyboard may copy; what lies in the memory of GNOME Shell comes from there.
        const pid = kept ? own : global.display.focus_window?.get_pid() ?? 0;
        now = {n: ++count, types, own: mine || several.owns(owner), pid, secret: types.includes(HINT) ? isSecret() : false};
        // Not at once: GNOME may be about to put something back.
        idle ||= GLib.idle_add(GLib.PRIORITY_DEFAULT, () => {
            idle = 0;
            if (now.n !== told) {
                told = now.n;
                reads.forEach(stop => stop.cancel());
                host.emit('clip.changed', {n: told});
            }
            return GLib.SOURCE_REMOVE;
        });
    }
    const signal = selection.connect('owner-changed', changed);

    // A program that ends in the middle of it leaves a part, but GNOME may have kept the whole.
    async function read(p, stop) {
        for (;;) {
            const from = owners;
            if (now.n !== p.n || await now.secret)
                throw new Error('that is no longer there');
            const text = await readOnce(p, stop).catch(e => {
                if (from === owners)
                    throw e;
            });
            if (from === owners)
                return text;
        }
    }
    // Large things go into a file, whose name the program has chosen.
    async function readOnce({type, most, file}, stop) {
        const f = file ? Gio.File.new_for_path(file) : null;
        const out = f
            ? await later(done => f.replace_async(null, false, Gio.FileCreateFlags.PRIVATE, GLib.PRIORITY_DEFAULT, stop, done), r => f.replace_finish(r))
            : Gio.MemoryOutputStream.new_resizable();
        try {
            await transfer(type, most, out, stop);
        } finally {
            if (!out.is_closed())
                await close(out);
        }
        return f ? null : new TextDecoder().decode(out.steal_as_bytes().toArray());
    }

    return {
        methods: {
            'clip.now': async () => {
                const {n, types, own: ours, pid, secret} = now;
                return {n, types, own: ours, pid, secret: await secret};
            },
            // The answer is an event, because a program may take longer to hand over a picture than an answer may.
            'clip.read': async p => {
                const stop = new Gio.Cancellable();
                reads.set(p.ticket, stop);
                try {
                    host.emit('clip.read', {ticket: p.ticket, text: await read(p, stop)});
                } catch (e) {
                    host.emit('clip.read', {ticket: p.ticket, err: `${e.message ?? e}`});
                } finally {
                    reads.delete(p.ticket);
                }
            },
            'clip.forget': ticket => reads.get(ticket)?.cancel(),
            // `{types: {type: text}}`, or `{type, file}`.
            'clip.write': async ({types, type, file}) => {
                if (types && Object.keys(types).length > 1) {
                    await several.put(types);
                    return true;
                }
                let bytes;
                if (file) {
                    const f = Gio.File.new_for_path(file);
                    [bytes] = await later(done => f.load_bytes_async(null, done), r => f.load_bytes_finish(r));
                } else {
                    [[type, bytes]] = Object.entries(types);
                    bytes = new GLib.Bytes(new TextEncoder().encode(bytes));
                }
                mine = true;
                try {
                    selection.set_owner(CLIPBOARD, Meta.SelectionSourceMemory.new(type, bytes));
                } finally {
                    mine = false;
                }
                return true;
            },
        },
        // What was copied stays on the clipboard.
        gone() {
            reads.forEach(stop => stop.cancel());
        },
        destroy() {
            selection.disconnect(signal);
            if (idle)
                GLib.source_remove(idle);
            several.destroy();
        },
    };
}

const REMOTE = 'org.gnome.Mutter.RemoteDesktop';
const SESSION = `${REMOTE}.Session`;
// Mutter ends a session that was never started only when whoever asked for it leaves the bus, and that is GNOME Shell
// itself. So there is one, which stays for the next time the extension is on. A promise of its path.
let path = null;

// Something in more than one form, as files need it. Mutter's own source has room for one form, and a source written
// in JavaScript cannot hand anything over. The part of Mutter that remote desktops use for their clipboard can do
// both. The session is never started, so nobody controls or sees anything through it.
class Several {
    constructor(selection) {
        this._selection = selection;
        this._data = {};
        this._waiting = false;
        this._session = null;
        this._signal = 0;
        this._over = false;
    }

    // A real remote desktop has sources of the same kind, hence the question whether we are putting something there.
    owns(owner) {
        return this._waiting && owner?.constructor.$gtype.name === 'MetaSelectionSourceRemote';
    }

    async put(types) {
        this._session ??= this._open();
        try {
            await this._session;
        } catch (e) {
            this._session = null;
            throw e;
        }
        this._data = types;
        this._waiting = true;
        try {
            await this._ask('SetSelection', new GLib.Variant('(a{sv})', [{'mime-types': new GLib.Variant('as', Object.keys(types))}]));
        } finally {
            this._waiting = false;
        }
    }

    async _open() {
        path ??= this._call('/org/gnome/Mutter/RemoteDesktop', REMOTE, 'CreateSession', null).then(async ([r]) => {
            const [made] = r.deepUnpack();
            // Once is enough: Mutter counts it as enabled for good, also after `DisableClipboard`.
            await this._call(made, SESSION, 'EnableClipboard', new GLib.Variant('(a{sv})', [{}]));
            return made;
        });
        try {
            this._path = await path;
        } catch (e) {
            path = null;
            throw e;
        }
        if (this._over)
            throw new Error('the extension is off');
        this._signal = Gio.DBus.session.signal_subscribe(null, SESSION, 'SelectionTransfer', this._path, null, Gio.DBusSignalFlags.NONE,
            (_b, _s, _p, _i, _n, v) => {
                const [type, serial] = v.deepUnpack();
                this._hand(type, serial).catch(e => console.error(e, 'smooth: cannot hand over a copy'));
            });
    }

    async _hand(type, serial) {
        const data = this._data[type];
        const [r, fds] = await this._ask('SelectionWrite', new GLib.Variant('(u)', [serial]));
        // Taken out of the list: that one would keep its end open, and who reads would wait for it.
        const out = new GioUnix.OutputStream({fd: fds.steal_fds()[r.deepUnpack()[0]], close_fd: true});
        let good = data !== undefined;
        try {
            if (good)
                await later(f => out.write_all_async(new TextEncoder().encode(data), GLib.PRIORITY_DEFAULT, null, f), x => out.write_all_finish(x));
        } catch {
            // Whoever asked has changed their mind.
            good = false;
        }
        await close(out);
        await this._ask('SelectionWriteDone', new GLib.Variant('(ub)', [serial, good]));
    }

    _ask(method, args) {
        return this._call(this._path, SESSION, method, args);
    }

    // The answer and the files that came with it. GNOME Shell asks itself here, so it must never wait.
    _call(path, face, method, args) {
        const bus = Gio.DBus.session;
        return later(f => bus.call_with_unix_fd_list(REMOTE, path, face, method, args, null, Gio.DBusCallFlags.NONE, -1, null, null, f),
            r => bus.call_with_unix_fd_list_finish(r));
    }

    destroy() {
        this._over = true;
        if (!this._signal)
            return;
        // Files that are still there stay, in the form that most programs understand.
        const list = this._data['text/uri-list'];
        const types = this._selection.get_mimetypes(CLIPBOARD);
        if (list && Object.keys(this._data).every(t => types.includes(t)))
            this._selection.set_owner(CLIPBOARD, Meta.SelectionSourceMemory.new('text/uri-list', new GLib.Bytes(new TextEncoder().encode(list))));
        Gio.DBus.session.signal_unsubscribe(this._signal);
        this._ask('DisableClipboard', null).catch(() => {});
    }
}
