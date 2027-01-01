//! What the small windows have in common: pictures of files, tabs, check boxes, rows of a name and a value, buttons.
use gtk::prelude::*;
use smooth_fs::{icons, thumbs, Entry};
use smooth_kit::theme::{self, css, Pal};
use smooth_kit::{gtk, icon, t};
use std::rc::Rc;

pub fn sheet() {
    theme::add_css(rules);
}
fn rules(p: &Pal) -> String {
    let (track, pill, hover) = (css(p.bg.mix(p.text, 0.14)), css(p.bg.mix(p.text, 0.04)), css(p.bg.mix(p.text, 0.10)));
    let (on, accent, on_accent, dim, bad, active) = (css(p.bg.mix(p.text, 0.16)), css(p.accent), css(p.on_accent), css(p.dim), css(p.bad), css(p.active));
    format!(
        "
.smooth .job-title {{ font-size: 17px; font-weight: 600; }}
.smooth .accent {{ color: {accent}; }}
.smooth .bad {{ color: {bad}; }}
.smooth .small {{ font-size: 12px; }}
.smooth .strong {{ font-weight: 600; }}
.smooth progressbar.job trough {{ background: {track}; min-height: 8px; border-radius: 4px; }}
.smooth progressbar.job progress {{ min-height: 8px; border-radius: 4px; margin: 0; }}
.smooth progressbar.job.waits progress {{ background: {waits}; }}
.smooth button.quiet {{ background: transparent; padding: 0 10px; margin-left: -10px; color: {dim}; }}
.smooth button.quiet:hover {{ background: {active}; }}
.smooth button.mode {{ background: {pill}; color: {dim}; }}
.smooth button.mode:hover {{ background: {hover}; }}
.smooth button.mode:checked {{ background: {on}; color: {text}; }}
.smooth .good {{ color: {good}; }}
.smooth .sum {{ font-family: monospace; font-size: 13px; }}
.smooth listview.names, .smooth list.apps {{ background: transparent; }}
.smooth listview.names row {{ background: transparent; padding: 0; }}
.smooth list.apps row {{ border-radius: 8px; padding: 0; margin: 2px 8px 2px 0; outline: none; }}
.smooth list.apps row:hover {{ background: {hover}; }}
.smooth list.apps row:selected {{ background: {active}; color: {text}; box-shadow: inset 3px 0 0 0 {accent}; }}
.smooth button.primary:disabled {{ background: {pill}; color: {dim}; }}
.smooth checkbutton {{ outline: none; padding: 0; min-height: 24px; }}
.smooth checkbutton check {{ min-width: 16px; min-height: 16px; border-radius: 4px; border: 1px solid {dim}; background: transparent; box-shadow: none; margin: 0 8px 0 0; padding: 0; color: transparent; }}
.smooth checkbutton check:checked {{ background: {accent}; border-color: {accent}; color: {on_accent}; }}
.smooth checkbutton:focus-visible check {{ box-shadow: 0 0 0 2px {focus}; }}
.smooth dropdown > button {{ padding: 0 10px; }}
.smooth dropdown popover > contents {{ background: {card}; color: {text}; border-radius: 10px; padding: 4px; }}
.smooth dropdown popover listview {{ background: transparent; }}
.smooth dropdown popover row {{ border-radius: 7px; min-height: 28px; padding: 0 8px; }}
.smooth dropdown popover row:hover, .smooth dropdown popover row:selected {{ background: {active}; color: {text}; }}
.smooth spinbutton {{ background: {field}; border: none; border-radius: 8px; box-shadow: none; outline: none; min-height: 32px; }}
.smooth spinbutton text {{ background: transparent; }}
.smooth spinbutton button {{ background: transparent; border-radius: 6px; min-width: 24px; padding: 0 4px; }}
.smooth spinbutton button:hover {{ background: {active}; }}
",
        waits = css(p.accent.mix(p.bg, 0.45)),
        focus = css(p.accent.alpha(0.5)),
        text = css(p.text),
        card = css(p.card),
        field = css(p.field),
        good = css(p.good),
    )
}

pub fn label(text: &str, classes: &[&str]) -> gtk::Label {
    let l = gtk::Label::builder().label(text).xalign(0.0).build();
    classes.iter().for_each(|c| l.add_css_class(c));
    l
}
/// Long ones lose their middle, where paths and names matter least.
pub fn short(text: &str, classes: &[&str]) -> gtk::Label {
    let l = label(text, classes);
    l.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
    l
}
pub fn lines(text: &str, classes: &[&str]) -> gtk::Label {
    let l = label(text, classes);
    l.set_wrap(true);
    l.set_wrap_mode(gtk::pango::WrapMode::WordChar);
    l.set_natural_wrap_mode(gtk::NaturalWrapMode::None);
    l
}

/// The small picture of a file, or its icon until there is one. `px` is the side of its square.
pub fn picture(e: &Entry, px: i32) -> gtk::Image {
    let pic = gtk::Image::builder().pixel_size(px).halign(gtk::Align::Center).valign(gtk::Align::Center).build();
    pic.set_paintable(Some(&icons::of(e, px, 2)));
    if thumbs::possible(e) {
        let weak = pic.downgrade();
        let wait = thumbs::get(e, px as u32 * 2, move |t| {
            if let (Some(p), Some(t)) = (weak.upgrade(), t) {
                p.set_paintable(Some(&t));
            }
        });
        // It waits as long as the picture is there.
        pic.connect_destroy(move |_| {
            let _ = &wait;
        });
    }
    pic
}

/// Buttons side by side of which one is down.
pub fn modes(names: &[&str], at: usize, pick: impl Fn(usize) + 'static) -> gtk::Box {
    let row = gtk::Box::builder().spacing(8).homogeneous(true).build();
    let (pick, mut first) = (Rc::new(pick), None::<gtk::ToggleButton>);
    for (i, n) in names.iter().enumerate() {
        let b = gtk::ToggleButton::builder().label(*n).hexpand(true).build();
        b.add_css_class("mode");
        b.set_group(first.as_ref());
        b.set_active(i == at);
        let pick = pick.clone();
        b.connect_toggled(move |b| {
            if b.is_active() {
                pick(i)
            }
        });
        first.get_or_insert_with(|| b.clone());
        row.append(&b);
    }
    row
}

/// Names on the left, what they are on the right. Values can be chosen and copied.
pub fn table() -> gtk::Grid {
    gtk::Grid::builder().row_spacing(8).column_spacing(16).build()
}
pub fn row(t: &gtk::Grid, name: &str, value: &impl IsA<gtk::Widget>) -> gtk::Label {
    let n = rows(t);
    let l = label(name, &["dim"]);
    l.set_valign(gtk::Align::Start);
    l.set_width_request(120);
    t.attach(&l, 0, n, 1, 1);
    value.set_hexpand(true);
    t.attach(value, 1, n, 1, 1);
    l
}
fn rows(t: &gtk::Grid) -> i32 {
    (0..).find(|n| t.child_at(0, *n).is_none()).unwrap_or_default()
}
pub fn value(text: &str) -> gtk::Label {
    let l = lines(text, &[]);
    l.set_selectable(true);
    // Otherwise the first value of a window is chosen as soon as it opens.
    l.set_focusable(false);
    l
}

/// A row of buttons at the right end of a window.
pub fn foot(all: &[&gtk::Button]) -> gtk::Box {
    let row = gtk::Box::builder().spacing(8).halign(gtk::Align::End).margin_top(6).build();
    all.iter().for_each(|b| row.append(*b));
    row
}
pub fn button(text: &str, class: Option<&str>) -> gtk::Button {
    let b = gtk::Button::with_label(text);
    class.iter().for_each(|c| b.add_css_class(c));
    b
}
pub fn signed(sign: &str, text: &str) -> gtk::Button {
    let inner = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    inner.append(&icon::label(sign, 16));
    inner.append(&gtk::Label::new(Some(text)));
    gtk::Button::builder().child(&inner).build()
}

/// The first letter of a button goes to it and presses it if there is only one with that letter. Arrows go from one to the
/// next, and from the last to the first.
pub fn keys(win: &gtk::Window, buttons: &[(String, gtk::Button)]) {
    let all = buttons.to_vec();
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    let me = win.downgrade();
    keys.connect_key_pressed(move |_, k, _, mods| {
        use gtk::gdk::{Key, ModifierType};
        let Some(w) = me.upgrade().filter(|_| !mods.intersects(ModifierType::CONTROL_MASK | ModifierType::ALT_MASK)) else { return gtk::glib::Propagation::Proceed };
        let at = gtk::prelude::GtkWindowExt::focus(&w).and_then(|f| all.iter().position(|(_, b)| *b.upcast_ref::<gtk::Widget>() == f));
        let to = match (k, at) {
            (Key::Left | Key::Up, Some(i)) => (i + all.len() - 1) % all.len(),
            (Key::Right | Key::Down, Some(i)) => (i + 1) % all.len(),
            _ => {
                let Some((i, only)) = k.to_unicode().and_then(|c| lettered(all.iter().map(|(t, _)| t.as_str()), c, at)) else { return gtk::glib::Propagation::Proceed };
                if only {
                    all[i].1.emit_clicked();
                    return gtk::glib::Propagation::Stop;
                }
                i
            }
        };
        all[to].1.grab_focus();
        gtk::glib::Propagation::Stop
    });
    win.add_controller(keys);
}
/// The next one after `at` that begins with this letter, and whether it is the only one.
fn lettered<'a>(names: impl Iterator<Item = &'a str>, c: char, at: Option<usize>) -> Option<(usize, bool)> {
    let c = c.to_uppercase().to_string();
    let with: Vec<usize> = names.enumerate().filter(|(_, n)| !c.trim().is_empty() && n.to_uppercase().starts_with(&c)).map(|(i, _)| i).collect();
    let next = with.iter().find(|i| at.is_none_or(|a| **i > a)).or(with.first())?;
    Some((*next, with.len() == 1))
}

pub fn cancel() -> &'static str {
    t!("Отмена", "Cancel", ar: "إلغاء الأمر", ja: "キャンセル", pt: "Cancelar", zh: "取消", cs: "Zrušit", es: "Cancelar", de: "Abbrechen", fr: "Annuler", tr: "İptal", tw: "取消", ko: "취소", uk: "Скасувати", pl: "Anuluj")
}
pub fn close() -> &'static str {
    t!("Закрыть", "Close", ar: "إغلاق", ja: "閉じる", pt: "Fechar", zh: "关闭", es: "Cerrar", de: "Schließen", fr: "Fermer", tr: "Kapat", tw: "關閉", uk: "Закрити", pl: "Zamknij")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_find_their_button() {
        let all = ["Replace", "Keep both", "Skip", "Retry"];
        let on = |c, at| lettered(all.into_iter(), c, at);
        assert_eq!((on('s', Some(0)), on('k', None)), (Some((2, true)), Some((1, true))));
        assert_eq!((on('r', None), on('r', Some(0)), on('r', Some(3))), (Some((0, false)), Some((3, false)), Some((0, false))));
        assert_eq!((on('x', None), on(' ', None)), (None, None));
    }
}
