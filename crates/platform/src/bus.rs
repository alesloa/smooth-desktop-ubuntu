//! Services on D-Bus: ask them, change them, hear what they have to say, and answer them.
use gio::prelude::*;
use gio::{BusType, DBusCallFlags, DBusConnection, DBusMethodInvocation, DBusNodeInfo, DBusSignalFlags, DBusSignalRef};
use glib::variant::FromVariant;
use glib::Variant;
use std::collections::HashMap;
use std::sync::OnceLock;

/// The properties of an interface.
pub type Props = HashMap<String, Variant>;
/// Everything a service has: path → interface → properties.
pub type Objects = HashMap<String, HashMap<String, Props>>;

pub const PROPERTIES: &str = "org.freedesktop.DBus.Properties";
pub const MANAGER: &str = "org.freedesktop.DBus.ObjectManager";
const BUS: &str = "org.freedesktop.DBus";
/// The services answer from memory; whoever has not answered by then is just starting.
const PATIENCE: i32 = 2000;
/// Nobody notices when the interface stands still for this long.
const SOON: i32 = 150;

/// `None` without such a bus, as in a container.
pub fn get(which: BusType) -> Option<DBusConnection> {
    let c = gio::bus_get_sync(which, gio::Cancellable::NONE).ok()?;
    // Otherwise the end of the bus would be the end of the program.
    c.set_exit_on_close(false);
    Some(c)
}

/// One object of a service.
#[derive(Clone, Copy)]
pub struct At<'a> {
    pub bus: &'a DBusConnection,
    pub name: &'a str,
    pub path: &'a str,
}
impl At<'_> {
    /// Ask without waking a service that does not run, and without a question to the user.
    pub fn ask(&self, interface: &str, method: &str, args: Option<&Variant>) -> Result<Variant, glib::Error> {
        self.bus.call_sync(Some(self.name), self.path, interface, method, args, None, DBusCallFlags::NO_AUTO_START, PATIENCE, gio::Cancellable::NONE)
    }
    /// Do what the user asked for. The system may want a password first.
    pub fn act(&self, interface: &str, method: &str, args: Option<&Variant>) -> Result<Variant, glib::Error> {
        self.bus.call_sync(Some(self.name), self.path, interface, method, args, None, DBusCallFlags::ALLOW_INTERACTIVE_AUTHORIZATION, -1, gio::Cancellable::NONE)
    }
    pub fn props(&self, interface: &str) -> Option<Props> {
        self.ask(PROPERTIES, "GetAll", Some(&(interface,).to_variant())).ok()?.try_child_get(0).ok()?
    }
    /// `props` for the interface, which cannot wait. An error only when the answer is late.
    pub fn props_soon(&self, interface: &str) -> Result<Option<Props>, glib::Error> {
        let args = (interface,).to_variant();
        match self.bus.call_sync(Some(self.name), self.path, PROPERTIES, "GetAll", Some(&args), None, DBusCallFlags::NO_AUTO_START, SOON, gio::Cancellable::NONE) {
            Err(e) if e.matches(gio::IOErrorEnum::TimedOut) => Err(e),
            r => Ok(r.ok().and_then(|v| v.try_child_get(0).ok()?)),
        }
    }
    pub fn set(&self, interface: &str, key: &str, value: impl ToVariant) -> Result<(), glib::Error> {
        self.act(PROPERTIES, "Set", Some(&(interface, key, value.to_variant()).to_variant())).map(|_| ())
    }
    pub fn objects(&self) -> Option<Objects> {
        self.ask(MANAGER, "GetManagedObjects", None).ok()?.child_value(0).get()
    }
}

/// A property, if it is there and of that type.
pub fn prop<T: FromVariant>(p: &Props, key: &str) -> Option<T> {
    p.get(key)?.get()
}

/// A signal to hear: the bus, who sends it, its interface and its name.
pub type Wish = (BusType, &'static str, &'static str, &'static str);

/// Run `f` on the thread where signals and calls arrive, and wait until it is through.
fn there(f: impl FnOnce() + Send + 'static) {
    static CONTEXT: OnceLock<glib::MainContext> = OnceLock::new();
    let context = CONTEXT.get_or_init(|| {
        let c = glib::MainContext::new();
        let own = c.clone();
        crate::util::thread("signals", move || {
            let _ = own.with_thread_default(|| loop {
                own.iteration(true);
            });
        });
        c
    });
    let (done, ready) = std::sync::mpsc::channel::<()>();
    context.invoke(move || {
        f();
        drop(done);
    });
    let _ = ready.recv();
}
/// Hear signals for as long as the program runs, and also when their sender comes or goes. `f` runs on a thread that all share:
/// write down what happened and return. What changes after this returns is not missed.
pub fn listen(wishes: &'static [Wish], f: impl Fn(&DBusSignalRef) + Send + 'static) {
    there(move || {
        let f = std::rc::Rc::new(f);
        let mut senders = vec![];
        for (which, sender, interface, name) in wishes {
            let Some(bus) = get(*which) else { continue };
            let hear = |sender: &str, interface: &str, name: &str, arg0: Option<&str>| {
                let f = f.clone();
                std::mem::forget(bus.subscribe_to_signal(Some(sender), Some(interface), Some(name), None, arg0, DBusSignalFlags::NONE, move |s| f(&s)));
            };
            hear(sender, interface, name, None);
            if !senders.contains(sender) {
                senders.push(sender);
                hear(BUS, BUS, "NameOwnerChanged", Some(sender));
            }
        }
    });
}
/// Be an object others can call, for as long as the program runs. `xml` says what its first interface can do. `f` gets the name of the
/// method and what comes with it, on the thread of the signals.
pub fn serve(bus: &DBusConnection, path: &'static str, xml: &'static str, f: impl Fn(&str, &Variant, DBusMethodInvocation) + Send + 'static) {
    let bus = bus.clone();
    there(move || {
        let node = DBusNodeInfo::for_xml(xml).expect("the description is ours");
        let answer = move |_: DBusConnection, _: Option<&str>, _: &str, _: Option<&str>, method: &str, args: Variant, call: DBusMethodInvocation| f(method, &args, call);
        if let Err(e) = bus.register_object(path, &node.interfaces()[0]).method_call(answer).build() {
            eprintln!("{path}: {e}");
        }
    });
}

/// Both ends of a line of their own, without a bus. `how` is for the far one.
#[cfg(test)]
pub(crate) fn line(how: gio::DBusConnectionFlags) -> (DBusConnection, DBusConnection) {
    let (a, b) = std::os::unix::net::UnixStream::pair().unwrap();
    let end = |s: std::os::unix::net::UnixStream, id: Option<&str>, how| {
        let s = gio::Socket::from_fd(s.into()).unwrap().connection_factory_create_connection();
        DBusConnection::new_sync(&s, id, how, None, gio::Cancellable::NONE).unwrap()
    };
    let id = gio::dbus_generate_guid();
    let far = std::thread::spawn(move || end(b, Some(&id), gio::DBusConnectionFlags::AUTHENTICATION_SERVER | how));
    (end(a, None, gio::DBusConnectionFlags::AUTHENTICATION_CLIENT), far.join().unwrap())
}
