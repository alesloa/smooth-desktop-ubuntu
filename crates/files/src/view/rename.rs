//! A new name, typed where the old one stands.
use super::geom::Rect;
use super::model;
use super::paint::line;
use super::Inner;
use crate::Cmd;
use smooth_fs::listing::SortBy;
use smooth_fs::prefs::View;
use smooth_kit::gtk::{self, gdk::Key, glib, graphene, gsk, pango, prelude::*};
use smooth_kit::theme::{self, css as colour};
use smooth_kit::{t, tf, Pal};
use std::path::PathBuf;
use std::rc::Rc;

pub struct Field {
    id: u64,
    path: PathBuf,
    old: String,
    text: gtk::Text,
}
/// From the edge of the field to its letters.
const PAD: f64 = 7.0;
const TALL: f64 = 24.0;

pub fn css(p: &Pal) -> String {
    let _ = theme::pal;
    format!(
        "
.smooth files:drop(active) {{ box-shadow: none; }}
.smooth files > text {{ background: {}; color: {}; caret-color: {}; border: 1px solid {}; border-radius: 6px; padding: 0 {}px; min-height: 22px; }}
.smooth label.filter {{ background: {}; color: {}; border-radius: 8px; padding: 6px 12px; }}
",
        colour(p.field),
        colour(p.text),
        colour(p.text),
        colour(p.accent),
        PAD as i32 - 1,
        colour(p.accent),
        colour(p.on_accent)
    )
}

impl Inner {
    pub(super) fn renaming(&self, id: u64) -> bool {
        self.field.borrow().as_ref().is_some_and(|f| f.id == id)
    }
    pub(super) fn rename(self: &Rc<Self>) {
        let taken = self.taken();
        let focus = self.chosen.borrow().focus;
        let Some(item) = taken.iter().find(|i| Some(i.id) == focus).or(taken.first()).cloned() else { return };
        if !self.usable() || item.e.inside.is_some() {
            return;
        }
        self.close_field(false);
        let Some(i) = self.shown.borrow().find(item.id) else { return };
        self.reveal(i, false);
        let text = gtk::Text::builder().text(&item.e.name).build();
        text.set_parent(&self.canvas);
        text.update_property(&[gtk::accessible::Property::Label(t!("Новое имя", "New name", de: "Neuer Name", es: "Nombre nuevo", fr: "Nouveau nom", pl: "Nowa nazwa", pt: "Novo nome"))]);
        let me = self.me.clone();
        text.connect_changed(move |_| me.upgrade().iter().for_each(|me| me.canvas.queue_allocate()));
        let me = self.me.clone();
        text.connect_activate(move |_| me.upgrade().iter().for_each(|me| me.close_field(true)));
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let me = self.me.clone();
        keys.connect_key_pressed(move |_, k, _, _| {
            let Some(me) = me.upgrade() else { return glib::Propagation::Proceed };
            match k {
                Key::Escape => me.close_field(false),
                // On to the next one, or back.
                Key::Tab | Key::ISO_Left_Tab => me.rename_next(k == Key::Tab),
                _ => return glib::Propagation::Proceed,
            }
            glib::Propagation::Stop
        });
        text.add_controller(keys);
        let focus = gtk::EventControllerFocus::new();
        let me = self.me.clone();
        focus.connect_leave(move |_| {
            // Not in the middle of what takes the focus away. Another window in front does not end it.
            let me = me.clone();
            glib::idle_add_local_once(move || {
                if let Some(me) = me.upgrade().filter(|me| me.field.borrow().as_ref().is_some_and(|f| !f.text.is_focus())) {
                    me.close_field(true);
                }
            });
        });
        text.add_controller(focus);
        self.field.replace(Some(Field { id: item.id, path: item.e.path.clone(), old: item.e.name.clone(), text: text.clone() }));
        self.canvas.queue_allocate();
        text.grab_focus();
        text.select_region(0, model::stem(&item.e.name, item.e.folder) as i32);
        self.canvas.queue_draw();
    }
    fn rename_next(self: &Rc<Self>, down: bool) {
        let Some(at) = self.field.borrow().as_ref().and_then(|f| self.shown.borrow().find(f.id)) else { return };
        let next = {
            let shown = self.shown.borrow();
            if down { shown.items.get(at + 1) } else { at.checked_sub(1).and_then(|i| shown.items.get(i)) }.map(|i| i.id)
        };
        if !self.close_field_if_good() {
            return;
        }
        if let Some(id) = next {
            self.choose(|c, _| c.only(id));
            self.rename();
        }
    }
    /// `keep`: the new name counts. It stays open when that cannot be a name.
    pub(super) fn close_field(self: &Rc<Self>, keep: bool) {
        if keep {
            self.close_field_if_good();
        } else if let Some(f) = self.field.take() {
            self.drop_field(f);
        }
    }
    fn close_field_if_good(self: &Rc<Self>) -> bool {
        let Some((old, new, path)) = self.field.borrow().as_ref().map(|f| (f.old.clone(), f.text.text().to_string(), f.path.clone())) else { return true };
        let changed = !new.trim().is_empty() && new != old;
        if changed {
            let taken = self.shown.borrow().all.iter().any(|i| i.e.name == new);
            if let Some(why) = refused(&new, taken) {
                self.host.toast(&why);
                let text = self.field.borrow().as_ref().map(|f| f.text.clone());
                if let Some(t) = text {
                    t.grab_focus();
                }
                return false;
            }
        }
        if let Some(f) = self.field.take() {
            self.drop_field(f);
        }
        if changed {
            self.host.run(Cmd::RenameTo(path.clone(), new.clone()));
            self.expect(vec![path.with_file_name(new)]);
        }
        true
    }
    fn drop_field(&self, f: Field) {
        let had = f.text.has_focus();
        f.text.unparent();
        if had || self.root.root().and_then(|r| r.focus()).is_none() {
            self.canvas.grab_focus();
        }
        self.canvas.queue_draw();
    }
    /// Where the field is: over the name, as wide as what is typed.
    pub(super) fn place_field(&self) {
        let field = self.field.borrow();
        let Some(f) = &*field else { return };
        let Some(i) = self.shown.borrow().find(f.id) else { return };
        let (ox, oy) = self.canvas.offset();
        let (c, full) = {
            let plan = self.plan.borrow();
            (plan.card(i), plan.rect(i))
        };
        let wide = f64::from(line(&self.canvas, &f.text.text(), 0.0, -1.0, pango::EllipsizeMode::None).pixel_size().0) + 2.0 * PAD + 6.0;
        let most = f64::from(self.canvas.width());
        let look = self.look.borrow();
        let r = match look.view {
            View::Icons => {
                let w = wide.clamp(60.0, (most - 8.0).max(60.0));
                let x = full.x + (full.w - w) / 2.0 - ox;
                Rect::new(x.clamp(4.0, (most - w - 4.0).max(4.0)), full.y + 5.0 + f64::from(look.zoom) - oy, w, TALL)
            }
            View::List => Rect::new(c.x + self.aside() + 31.0 - PAD - ox, c.y + (c.h - TALL) / 2.0 + 0.6 - oy, wide.max(60.0), TALL),
            View::Details => {
                let widths = self.widths.borrow();
                let k = look.columns.iter().position(|c| c.0 == SortBy::Name).unwrap_or(0);
                let left: f64 = widths.iter().take(k).sum();
                let x = left + self.icon_x(left) + 26.0 - PAD;
                Rect::new(x, c.y + (c.h - TALL) / 2.0 + 0.6 - oy, wide.clamp(60.0, (left + widths.get(k).copied().unwrap_or(0.0) - 4.0 - x).max(60.0)), TALL)
            }
        };
        let _ = f.text.measure(gtk::Orientation::Horizontal, -1);
        f.text.allocate(r.w as i32, r.h as i32, -1, Some(gsk::Transform::new().translate(&graphene::Point::new(r.x.round() as f32, r.y.round() as f32))));
    }
}

/// Why something cannot be a name.
fn refused(new: &str, taken: bool) -> Option<String> {
    if new.contains('/') || new == "." || new == ".." {
        return Some(t!("Имя не может содержать «/»", "A name cannot have a \"/\" in it", de: "Ein Name darf kein \"/\" enthalten", es: "Un nombre no puede contener \"/\"", fr: "Un nom ne peut pas contenir « / »", pl: "Nazwa nie może zawierać „/”", pt: "Um nome não pode conter \"/\"", it: "Un nome non può contenere \"/\"").into());
    }
    if new.len() > 255 {
        return Some(t!("Имя слишком длинное", "The name is too long", de: "Der Name ist zu lang", es: "El nombre es demasiado largo", fr: "Le nom est trop long", pl: "Nazwa jest za długa", pt: "O nome é muito longo", it: "Il nome è troppo lungo").into());
    }
    taken.then(|| tf!("«{}» уже есть в этой папке", "\"{}\" is already in this folder", de: "\"{}\" gibt es schon in diesem Ordner", es: "\"{}\" ya está en esta carpeta", fr: "« {} » existe déjà dans ce dossier", pl: "„{}” już jest w tym folderze", pt: "\"{}\" já está nesta pasta", it: "\"{}\" è già in questa cartella", new))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_cannot_be_a_name_is_refused() {
        assert!(refused("a/b", false).is_some() && refused("..", false).is_some() && refused(&"x".repeat(256), false).is_some());
        assert!(refused("a.txt", true).is_some_and(|t| t.contains("a.txt")));
        assert_eq!(refused("v1 \\ *?.txt", false), None, "what Windows forbids is fine here");
    }
}
