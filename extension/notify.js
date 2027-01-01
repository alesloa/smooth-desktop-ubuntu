// Notifications. The message tray of GNOME gathers them from everywhere, and it keeps them, so nothing is lost when
// Smooth ends. The program gets a copy of the list whenever it changes, and which of it is new.
import Gio from 'gi://Gio';
import GLib from 'gi://GLib';
import Shell from 'gi://Shell';
import St from 'gi://St';
import * as Main from 'resource:///org/gnome/shell/ui/main.js';
import * as MessageTray from 'resource:///org/gnome/shell/ui/messageTray.js';

// So many seconds the pill shows one at most. GNOME drops those that are only worth a banner when the banner goes.
const LONGEST = 60;
// So many characters of a text are passed on, tags and all. The program shows far fewer, and with every change it gets
// all texts again.
const MUCH = 100000;
// GNOME's own messages about screenshots come from no app. The program has to know them, as it tells about those itself.
const CAPTURE = 'org.gnome.Shell.Screenshot';

export function make(host) {
    const tray = Main.messageTray;
    const theme = new St.IconTheme();
    const me = {};
    // What we know of a notification: {id, fresh, quiet, told, icon, face, ours, timer}. `face` is undefined while it is made.
    const notes = new Map();
    let next = 1;
    // The folder for pictures, while somebody listens.
    let folder = null;
    let trial = false;
    let banners = false;
    let hushed = false;
    let idle = 0;
    let queue = 0;
    let telling = false;
    let again = false;

    const appOf = source => source.app ?? source._app ?? null;
    const later = f => GLib.idle_add_once(GLib.PRIORITY_DEFAULT, f);
    // The cut may go through the middle of a character, and half of one is nothing the program can read.
    const some = text => (text ?? '').slice(0, MUCH).toWellFormed();

    // Whether GNOME would show a banner for it: never while it is told not to disturb, unless it is urgent.
    function shows(n) {
        const app = appOf(n.source);
        const looking = n.resident && app && Shell.WindowTracker.get_default().focus_app === app;
        const {LOW, CRITICAL} = MessageTray.Urgency;
        return !looking && n.urgency !== LOW && (n.source.policy.showBanners || n.urgency === CRITICAL);
    }

    // The picture beside the words, as a file. Only those that came as data have to be written.
    async function picture(n, note) {
        const icon = note.icon;
        if (icon instanceof Gio.ThemedIcon) {
            const info = theme.lookup_by_gicon(icon, 48, St.IconLookupFlags.FORCE_SIZE);
            return info && !info.is_symbolic() ? info.get_filename() : null;
        }
        if (icon instanceof Gio.FileIcon)
            return icon.get_file().get_path();
        if (!(icon instanceof Gio.LoadableIcon))
            return null;
        const file = Gio.File.new_for_path(GLib.build_filenamev([folder, `face-${next++}`]));
        const step = (start, finish) => new Promise((resolve, reject) => start((o, r) => {
            try {
                resolve(finish(o, r));
            } catch (e) {
                reject(e);
            }
        }));
        const input = await step(f => icon.load_async(256, null, f), (_o, r) => icon.load_finish(r)[0]);
        note.ours = file;
        const output = await step(f => file.replace_async(null, false, Gio.FileCreateFlags.PRIVATE, GLib.PRIORITY_DEFAULT, null, f), (o, r) => o.replace_finish(r));
        const {CLOSE_SOURCE, CLOSE_TARGET} = Gio.OutputStreamSpliceFlags;
        await step(f => output.splice_async(input, CLOSE_SOURCE | CLOSE_TARGET, GLib.PRIORITY_DEFAULT, null, f), (o, r) => o.splice_finish(r));
        return file.get_path();
    }
    function forgetPicture(note) {
        note.ours?.delete_async(GLib.PRIORITY_LOW, null, null);
        note.ours = null;
    }
    async function look(n, note) {
        // An app has an icon of its own, which the program knows.
        const icon = n.gicon ?? (appOf(n.source) ? null : n.source.icon) ?? null;
        if (note.face !== undefined && note.icon === icon)
            return;
        forgetPicture(note);
        note.icon = icon;
        note.face = undefined;
        const face = await picture(n, note).catch(e => {
            console.warn(`smooth: the picture of a notification: ${e.message}`);
            return null;
        });
        note.face = face;
        // It has gone while its picture was made.
        if (notes.get(n) !== note)
            forgetPicture(note);
    }

    function list() {
        const all = [], fresh = [];
        for (const source of tray.getSources()) {
            for (const n of source.notifications) {
                const note = notes.get(n);
                if (!note || note.face === undefined)
                    continue;
                if (note.fresh) {
                    fresh.push(note.id);
                    note.quiet = !shows(n);
                    // Nobody else ends them while there are no banners.
                    if (n.isTransient && hushed && !note.quiet) {
                        note.timer ||= GLib.timeout_add_seconds_once(GLib.PRIORITY_DEFAULT, LONGEST, () => {
                            note.timer = 0;
                            n.destroy(MessageTray.NotificationDestroyedReason.EXPIRED);
                        });
                    }
                }
                note.fresh = false;
                note.told = true;
                const app = appOf(source);
                all.push({
                    id: note.id, name: some(source.title), app: app?.get_id() ?? (source.icon?.names?.includes('screenshooter-symbolic') ? CAPTURE : ''),
                    title: some(n.title), body: some(n.body), markup: n.useBodyMarkup, at: n.datetime.to_unix(), face: note.face, quiet: note.quiet,
                });
            }
        }
        return {all, fresh};
    }
    async function tell() {
        telling = true;
        try {
            while (again && folder) {
                again = false;
                await Promise.all([...notes].map(([n, note]) => look(n, note)));
                if (folder)
                    host.emit('notify.list', list());
            }
        } finally {
            telling = false;
        }
    }
    // Several things change at once, and some of them only after we have heard of it.
    function changed() {
        again = true;
        if (!telling && !idle) {
            idle = later(() => {
                idle = 0;
                tell().catch(e => console.error(e, 'smooth: notifications'));
            });
        }
    }

    function add(n) {
        if (notes.has(n))
            return notes.get(n);
        const note = {id: next++, fresh: false, quiet: false, told: false, icon: null, face: undefined, ours: null, timer: 0};
        notes.set(n, note);
        n.connectObject('notify', (_n, p) => p.name !== 'acknowledged' && changed(), me);
        changed();
        return note;
    }
    function drop(n) {
        const note = notes.get(n);
        if (!note)
            return;
        notes.delete(n);
        n.disconnectObject(me);
        if (note.timer)
            GLib.source_remove(note.timer);
        forgetPicture(note);
        changed();
    }
    function watch(source) {
        source.connectObject(
            'notification-added', (_s, n) => add(n),
            'notification-removed', (_s, n) => drop(n),
            // Also when one is replaced by something newer, which is as good as a new one.
            'notification-request-banner', (_s, n) => {
                const note = add(n);
                if (note.told)
                    [note.id, note.told] = [next++, false];
                note.fresh = true;
                changed();
            }, me);
        source.notifications.forEach(add);
    }
    function leave(source) {
        source.disconnectObject(me);
        source.notifications.forEach(drop);
    }

    // While the pill shows them, GNOME does everything as always, sounds included, only without a banner.
    function hush() {
        const want = folder !== null && !trial && !banners;
        if (want === hushed)
            return;
        hushed = want;
        if (!want) {
            delete tray._showNotification;
            return;
        }
        tray._showNotification = () => {
            const n = tray._notificationQueue.shift();
            tray.emit('queue-changed');
            n.acknowledged = true;
            n.playSound();
            // It waits for the end of a banner before it takes the next one.
            if (tray.queueCount > 0) {
                queue ||= later(() => {
                    queue = 0;
                    tray._updateState();
                });
            }
        };
        tray._expireNotification();
    }

    function stop() {
        if (!folder)
            return;
        // Those that are only worth a banner have had theirs.
        const over = [...notes].filter(([, note]) => note.timer).map(([n]) => n);
        tray.disconnectObject(me);
        tray.getSources().forEach(leave);
        folder = null;
        hush();
        over.forEach(n => n.destroy(MessageTray.NotificationDestroyedReason.EXPIRED));
        for (const id of [idle, queue])
            id && GLib.source_remove(id);
        idle = queue = 0;
    }
    const byId = id => [...notes].find(([, note]) => note.id === id)?.[0];

    return {
        methods: {
            'notify.start': where => {
                stop();
                if (typeof where !== 'string')
                    throw new Error('no folder for pictures');
                folder = where;
                tray.connectObject('source-added', (_t, s) => watch(s), 'source-removed', (_t, s) => leave(s), me);
                tray.getSources().forEach(watch);
                hush();
                changed();
            },
            'notify.stop': stop,
            'notify.look': changed,
            'notify.banners': on => {
                banners = on;
                hush();
            },
            'notify.remove': ids => ids.forEach(id => byId(id)?.destroy()),
            // Does what a click on the banner would: what the sender wants, or the app comes to the front.
            'notify.open': id => {
                byId(id)?.activate();
                changed();
            },
        },
        greeted(who) {
            trial = who.trial === true;
        },
        gone() {
            stop();
            trial = banners = false;
        },
        destroy: stop,
    };
}
