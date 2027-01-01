// The end of the line that is inside GNOME Shell: a socket, frames, and who answers what.
// See docs/PROTOCOL.md. One program at a time; when it goes, for whatever reason, everything it changed is undone.
import Gio from 'gi://Gio';
import GLib from 'gi://GLib';

const TEXT = 0;
const PIXELS = 1;
// More than any screen has.
const MOST = 256 << 20;
// So much is read at once, when it is not one large frame.
const ROOM = 64 << 10;
// The line may take so much of each turn before it waits for everybody else, in microseconds.
const [TURN, WORK] = [100000, 12000];
// A program that does not read any more has stopped. Its events must not pile up in here for ever.
const UNREAD = 32 << 20;
// So many mistakes of one program are written down.
const WRONG = 50;

export class Host {
    // `fingerprint` tells which version of the extension this is; the program writes it into `metadata.json`.
    constructor(fingerprint) {
        this._fingerprint = fingerprint;
        // Windows of Smooth's own: number → {page, kind}. `input.js` keeps it, the scene hangs itself in there.
        this.windows = new Map();
        this._methods = new Map();
        this._parts = [];
        this._pixels = null;
        this._line = null;
        this._decoder = new TextDecoder();
        this._encoder = new TextEncoder();
    }

    // A part of the extension: `methods` answer calls, `greeted(who)` runs when a program has come,
    // `gone()` when it has left and everything must be as it was before.
    add(part) {
        this._parts.push(part);
        for (const [name, f] of Object.entries(part.methods ?? {}))
            this._methods.set(name, f);
    }

    // Who takes the pixels of surfaces: (id, w, h, Uint8Array). If it throws, the line ends.
    takePixels(f) {
        this._pixels = f;
    }

    // Something the program did wrong. That is said, but not without end: the log belongs to the whole computer.
    complain(e, what) {
        if (this._line && this._line.wrong++ < WRONG)
            console.error(e, `smooth: ${what}`);
    }

    get connected() {
        return this._line !== null;
    }

    // The number of the process at the other end, by which GNOME knows the windows it has; 0 without one.
    get pid() {
        return this._line?.connection.get_socket().get_credentials().get_unix_pid() ?? 0;
    }

    listen() {
        const given = GLib.getenv('SMOOTH_SOCKET');
        const path = given ?? GLib.build_filenamev([GLib.get_user_runtime_dir(), 'smooth', 'host.sock']);
        GLib.mkdir_with_parents(GLib.path_get_dirname(path), 0o700);
        GLib.unlink(path);
        this._path = path;
        this._service = new Gio.SocketService();
        this._service.add_address(Gio.UnixSocketAddress.new(path), Gio.SocketType.STREAM, Gio.SocketProtocol.DEFAULT, null);
        this._service.connect('incoming', (_s, connection) => {
            if (this._line) {
                // The one before may have died without a word, or a second copy is asking.
                connection.close_async(GLib.PRIORITY_DEFAULT, null, null);
                return true;
            }
            this._open(connection);
            return true;
        });
        this._service.start();
    }

    close() {
        this._drop();
        this._service?.stop();
        this._service?.close();
        this._service = null;
        if (this._path) {
            GLib.unlink(this._path);
            // Only goes if nothing is left in it: when Smooth is removed, GNOME closes this after the program has tidied up.
            GLib.rmdir(GLib.path_get_dirname(this._path));
        }
    }

    // Tell the program that something happened.
    emit(name, p = null) {
        if (this._line)
            this._send({ev: name, p});
    }

    _open(connection) {
        const line = {connection, input: Gio.BufferedInputStream.new_sized(connection.get_input_stream(), ROOM), output: connection.get_output_stream(), cancel: new Gio.Cancellable(), queue: [], unread: 0, deaf: false, writing: false, since: 0, work: 0, wrong: 0};
        this._line = line;
        this._read(line).catch(e => {
            // A program that was killed ends the line like this. Anything else is one that talks nonsense.
            const {CANCELLED, CONNECTION_CLOSED} = Gio.IOErrorEnum;
            if (![CANCELLED, CONNECTION_CLOSED].some(code => e.matches?.(Gio.IOErrorEnum, code)))
                console.error(e, 'smooth: the line broke');
        }).finally(() => {
            if (this._line === line)
                this._drop();
        });
    }

    _drop() {
        const line = this._line;
        if (!line)
            return;
        this._line = null;
        line.cancel.cancel();
        try {
            line.connection.close(null);
        } catch {
            // It is gone either way.
        }
        // The last to come goes first.
        for (const part of [...this._parts].reverse()) {
            try {
                part.gone?.();
            } catch (e) {
                console.error(e, 'smooth: cannot undo a part');
            }
        }
    }

    async _read(line) {
        while (this._line === line) {
            const head = await this._exactly(line, 5);
            if (!head)
                return;
            const n = new DataView(head.buffer, head.byteOffset, 4).getUint32(0, true);
            if (n < 1 || n > MOST)
                throw new Error(`a frame of ${n} bytes`);
            const body = n > 1 ? await this._exactly(line, n - 1) : new Uint8Array();
            if (!body)
                return;
            const begin = GLib.get_monotonic_time();
            if (head[4] === TEXT)
                this._hear(JSON.parse(this._decoder.decode(body)));
            else if (head[4] === PIXELS)
                this._take(body);
            await this._breathe(line, begin);
        }
    }

    // As many bytes as asked for; null at the end of the line.
    async _exactly(line, n) {
        const {input} = line;
        if (input.get_buffer_size() < n)
            input.set_buffer_size(n);
        while (input.get_available() < n) {
            const got = await new Promise((resolve, reject) => {
                input.fill_async(-1, GLib.PRIORITY_DEFAULT, line.cancel, (_i, r) => {
                    try {
                        resolve(input.fill_finish(r));
                    } catch (e) {
                        reject(e);
                    }
                });
            });
            if (got <= 0)
                return null;
        }
        if (n <= ROOM)
            return input.read_bytes(n, null).toArray();
        // In an array of JavaScript, which knows how much that is and cleans up in time. It does not see the size of
        // what GLib holds, and pictures would pile up. The room for a large one is not kept.
        const all = input.peek_buffer();
        input.skip(n, null);
        input.set_buffer_size(ROOM);
        return all;
    }

    // Who talks without a break has to let the screen, the pointer and all other programs have their turn.
    async _breathe(line, begin) {
        const now = GLib.get_monotonic_time();
        if (now - line.since > TURN)
            [line.since, line.work] = [now, 0];
        line.work += now - begin;
        if (line.work > WORK) {
            await new Promise(resolve => GLib.idle_add_once(GLib.PRIORITY_LOW, resolve));
            line.since = 0;
        }
    }

    _take(body) {
        if (body.length < 12)
            throw new Error('pixels without a head');
        const v = new DataView(body.buffer, body.byteOffset, 12);
        const [id, w, h] = [v.getUint32(0, true), v.getUint32(4, true), v.getUint32(8, true)];
        if (w * h * 4 + 12 !== body.length)
            throw new Error(`surface ${id}: ${w}×${h} does not fit ${body.length} bytes`);
        this._pixels?.(id, w, h, body.subarray(12));
    }

    _hear(said) {
        const {id, m, p} = said ?? {};
        const answer = r => id !== undefined && this._line && this._send({id, ...r});
        try {
            if (m === 'hello') {
                for (const part of this._parts)
                    part.greeted?.(p ?? {});
                answer({ok: {version: 1, fingerprint: this._fingerprint}});
                return;
            }
            const f = this._methods.get(m);
            if (!f)
                throw new Error(`nobody answers ${m}`);
            const r = f(p);
            if (r instanceof Promise)
                r.then(v => answer({ok: v ?? null}), e => answer({err: `${e.message ?? e}`}));
            else
                answer({ok: r ?? null});
        } catch (e) {
            this.complain(e, m);
            answer({err: `${e.message ?? e}`});
        }
    }

    _send(o) {
        const line = this._line;
        const body = this._encoder.encode(JSON.stringify(o));
        const b = new Uint8Array(body.length + 5);
        new DataView(b.buffer).setUint32(0, body.length + 1, true);
        b[4] = TEXT;
        b.set(body, 5);
        if (line.unread > UNREAD) {
            // Not at once: whoever tells something is in the middle of it.
            if (!line.deaf)
                Promise.resolve().then(() => this._line === line && this._drop());
            line.deaf = true;
            return;
        }
        line.queue.push(b);
        line.unread += b.length;
        this._write(line);
    }

    // One write at a time, everything that has gathered in it. The shell never waits for the program.
    _write(line) {
        if (line.writing || line.queue.length === 0 || this._line !== line)
            return;
        line.writing = true;
        const all = line.queue.splice(0);
        const b = new Uint8Array(all.reduce((n, x) => n + x.length, 0));
        let at = 0;
        for (const x of all) {
            b.set(x, at);
            at += x.length;
        }
        line.output.write_all_async(b, GLib.PRIORITY_DEFAULT, line.cancel, (s, r) => {
            line.writing = false;
            line.unread -= b.length;
            try {
                s.write_all_finish(r);
            } catch {
                if (this._line === line)
                    this._drop();
                return;
            }
            this._write(line);
        });
    }
}
