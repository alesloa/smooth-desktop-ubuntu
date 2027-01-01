//! Questions to the services of the system over D-Bus, and what they say when they refuse.
use super::{Error, Result};
use smooth_kit::gio::{self, BusType, DBusCallFlags, DBusConnection, DBusError};
use smooth_kit::glib::{self, variant::FromVariant, variant::ToVariant, Variant};
use smooth_kit::t;

pub const PROPERTIES: &str = "org.freedesktop.DBus.Properties";
/// The services answer from memory. Whoever has not answered by then hangs.
const PATIENCE: i32 = 10_000;

pub fn get(user: bool) -> Result<DBusConnection> {
    let c = gio::bus_get_sync(if user { BusType::Session } else { BusType::System }, gio::Cancellable::NONE)?;
    // Otherwise the end of the bus would be the end of the program.
    c.set_exit_on_close(false);
    Ok(c)
}

/// One object of a service.
#[derive(Clone, Copy)]
pub struct At<'a> {
    pub bus: &'a DBusConnection,
    pub name: &'a str,
    pub path: &'a str,
}
impl At<'_> {
    pub fn ask(&self, interface: &str, method: &str, args: Option<&Variant>) -> Result<Variant> {
        Ok(self.bus.call_sync(Some(self.name), self.path, interface, method, args, None, DBusCallFlags::NONE, PATIENCE, gio::Cancellable::NONE)?)
    }
    /// What the user asked for. The system may want a password first, and takes as long for that as they do.
    pub fn act(&self, interface: &str, method: &str, args: Option<&Variant>) -> Result<Variant> {
        Ok(self.bus.call_sync(Some(self.name), self.path, interface, method, args, None, DBusCallFlags::ALLOW_INTERACTIVE_AUTHORIZATION, i32::MAX, gio::Cancellable::NONE)?)
    }
    /// A property, if it is there and of that type.
    pub fn prop<T: FromVariant>(&self, interface: &str, key: &str) -> Option<T> {
        self.ask(PROPERTIES, "Get", Some(&(interface, key).to_variant())).ok()?.child_value(0).as_variant()?.get()
    }
    pub fn set(&self, interface: &str, key: &str, value: impl ToVariant) -> Result<()> {
        self.act(PROPERTIES, "Set", Some(&(interface, key, value.to_variant()).to_variant())).map(|_| ())
    }
    /// All properties of an interface.
    pub fn props(&self, interface: &str) -> Result<glib::VariantDict> {
        Ok(glib::VariantDict::new(Some(&self.ask(PROPERTIES, "GetAll", Some(&(interface,).to_variant()))?.child_value(0))))
    }
}

impl From<glib::Error> for Error {
    fn from(mut e: glib::Error) -> Error {
        let remote = DBusError::remote_error(&e).unwrap_or_default();
        let denied = [DBusError::AccessDenied, DBusError::AuthFailed].iter().any(|k| e.matches(*k))
            || e.matches(gio::IOErrorEnum::PermissionDenied)
            || remote == "org.freedesktop.DBus.Error.InteractiveAuthorizationRequired"
            || remote.starts_with("org.freedesktop.PolicyKit1.Error.");
        DBusError::strip_remote_error(&mut e);
        Error { text: if denied { no_rights() } else { e.message().trim().to_string() }, denied }
    }
}
impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Error {
        let denied = e.kind() == std::io::ErrorKind::PermissionDenied;
        // `No such process (os error 3)`: the number says nothing to anybody.
        let text = e.to_string();
        Error { text: if denied { no_rights() } else { text.split(" (os error").next().unwrap_or(&text).to_string() }, denied }
    }
}
pub fn no_rights() -> String {
    t!("Недостаточно прав", "You do not have the rights for this", de: "Dafür fehlen die Rechte", es: "No tienes permisos para esto", fr: "Vous n’avez pas les droits nécessaires", pl: "Brak uprawnień", ja: "権限がありません", zh: "权限不足").into()
}
