//! Files that are still in an archive, on their way out of it: to an app, to the clipboard, to another program.
use crate::window::names;
use crate::Host;
use smooth_fs::archive;
use smooth_kit::dialog::ask_text;
use smooth_kit::gtk::{gdk, gio, prelude::*, subclass::prelude::*};
use smooth_kit::{glib, task};
use std::cell::RefCell;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::rc::Rc;
use std::time::Duration;

fn taken_out() -> PathBuf {
    std::env::var_os("SMOOTH_HOME").map_or_else(|| glib::user_cache_dir().join("smooth"), PathBuf::from).join("taken-out")
}
/// What was taken out of archives days ago.
pub fn tidy() {
    for d in std::fs::read_dir(taken_out()).into_iter().flatten().flatten() {
        let old = d.metadata().and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|e| e > Duration::from_secs(3 * 86400)));
        if old {
            let _ = std::fs::remove_dir_all(d.path());
        }
    }
}
/// Copies of what is in an archive, in a folder of their own.
pub async fn unpack(host: &dyn Host, file: &Path, inside: &[String]) -> Option<Vec<PathBuf>> {
    let to = taken_out().join(glib::uuid_string_random());
    let win = host.window();
    let mut secret: Option<String> = None;
    loop {
        win.set_cursor_from_name(Some("progress"));
        let got = task::background({
            let (file, inside, to, secret) = (file.to_path_buf(), inside.to_vec(), to.clone(), secret.clone());
            move || {
                std::fs::create_dir_all(&to).map_err(|e| archive::Error::Other(e.to_string()))?;
                archive::extract(&file, &inside, &to, secret.as_deref(), &mut |_, _, _| true)
            }
        });
        let got = got.await;
        win.set_cursor_from_name(None);
        match got.ok()? {
            Ok(all) => return Some(all),
            Err(archive::Error::Password { wrong }) => {
                let title = if wrong { names::wrong_password() } else { names::password() };
                secret = Some(ask_text(&win, title, "", names::ok(), true).await?);
            }
            Err(archive::Error::Stopped) => return None,
            Err(archive::Error::Other(e)) => {
                host.toast(&e);
                return None;
            }
        }
    }
}

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct Packed {
        pub from: RefCell<Option<(Rc<dyn Host>, PathBuf, Vec<String>)>>,
        /// Some programs ask again and again while the pointer is over them.
        pub out: Rc<RefCell<Option<Vec<PathBuf>>>>,
    }
    #[glib::object_subclass]
    impl ObjectSubclass for Packed {
        const NAME: &'static str = "SmoothFilesPacked";
        type Type = super::Packed;
        type ParentType = gdk::ContentProvider;
    }
    impl ObjectImpl for Packed {}
    impl ContentProviderImpl for Packed {
        fn formats(&self) -> gdk::ContentFormats {
            gdk::ContentFormats::new(&["text/uri-list"])
        }
        fn write_mime_type_future(&self, _: &str, to: &gio::OutputStream, rank: glib::Priority) -> Pin<Box<dyn Future<Output = Result<(), glib::Error>> + 'static>> {
            let (from, out, to) = (self.from.borrow().clone(), self.out.clone(), to.clone());
            Box::pin(async move {
                let none = || glib::Error::new(gio::IOErrorEnum::Cancelled, "nothing was taken out");
                let was = out.borrow().clone();
                let all = match was {
                    Some(all) => all,
                    None => {
                        let (host, file, inside) = from.ok_or_else(none)?;
                        let all = unpack(&*host, &file, &inside).await.ok_or_else(none)?;
                        out.replace(Some(all.clone()));
                        all
                    }
                };
                let text: String = all.iter().map(|p| format!("{}\r\n", gio::File::for_path(p).uri())).collect();
                to.write_all_future(text.into_bytes(), rank).await.map_err(|(_, e)| e)?;
                Ok(())
            })
        }
    }
}
glib::wrapper! {
    /// What a drag gives to another program. Nothing is unpacked until it asks.
    pub struct Packed(ObjectSubclass<imp::Packed>) @extends gdk::ContentProvider;
}
impl Packed {
    pub fn new(host: Rc<dyn Host>, file: PathBuf, inside: Vec<String>) -> Packed {
        let me: Packed = glib::Object::new();
        me.imp().from.replace(Some((host, file, inside)));
        me
    }
}
