//! A text with the numbers of its lines, and colours if it is code.
use super::canvas::Canvas;
use super::code::{self, Ink};
use super::Body;
use gtk::prelude::*;
use smooth_fs::Cancel;
use smooth_kit::{gdk, glib, graphene, gtk, pango, task, theme, Color};
use std::rc::Rc;

/// A line longer than this is broken: one of a megabyte takes seconds to set.
const LONG: usize = 1000;
const LINE: f64 = 18.0;

pub struct Text {
    root: gtk::Box,
    scroll: gtk::ScrolledWindow,
    lines: usize,
    widest: usize,
    stop: Cancel,
}
/// The text as it is shown: without what cannot be shown, and in lines that can be set. Also the number of the line in the
/// file for each one, 0 for the rest of a line that was broken.
fn tidy(text: &str) -> (String, Vec<u32>) {
    let mut out = String::with_capacity(text.len() + 16);
    let mut numbers = vec![];
    for (i, l) in text.split('\n').enumerate() {
        if i > 0 {
            out.push('\n');
        }
        numbers.push(i as u32 + 1);
        let l = l.strip_suffix('\r').unwrap_or(l);
        for (n, c) in l.chars().enumerate() {
            if n > 0 && n % LONG == 0 {
                out.push('\n');
                numbers.push(0);
            }
            out.push(match c {
                '\t' => c,
                // These would break the line, or end the text.
                '\r' | '\u{2028}' | '\u{2029}' | '\u{b}' | '\u{c}' => ' ',
                c if c.is_control() => '\u{b7}',
                c => c,
            });
        }
    }
    (out, numbers)
}
fn ink(i: Ink, dark: bool) -> Color {
    smooth_kit::theme::rgb(match (i, dark) {
        (Ink::Comment, true) => 0x8e8e93,
        (Ink::Text, true) => 0x9ece6a,
        (Ink::Number, true) => 0xff9e64,
        (Ink::Word, true) => 0xc792ea,
        (Ink::Name, true) => 0x7dcfff,
        (Ink::Comment, false) => 0x6e7781,
        (Ink::Text, false) => 0x0a7d33,
        (Ink::Number, false) => 0xb35900,
        (Ink::Word, false) => 0x8250df,
        (Ink::Name, false) => 0x0550ae,
    })
}

impl Text {
    pub fn new(text: String, lang: Option<String>, cut: bool) -> Rc<Text> {
        theme::add_css(|p| {
            let (list, dim) = (theme::css(p.list), theme::css(p.dim));
            format!(".look textview.code, .look textview.code text {{ background: {list}; color: {}; font-family: 'Ubuntu Sans Mono', 'Ubuntu Mono', monospace; font-size: 13px; }} .look .code-cut {{ color: {dim}; padding: 6px 12px; }}", theme::css(p.text))
        });
        let (text, numbers) = tidy(&text);
        let lines = numbers.len();
        let widest = text.lines().take(2000).map(|l| l.chars().count()).max().unwrap_or(0);
        let buffer = gtk::TextBuffer::new(None);
        buffer.set_enable_undo(false);
        buffer.set_text(&text);
        buffer.place_cursor(&buffer.start_iter());
        let view = gtk::TextView::builder().buffer(&buffer).editable(false).cursor_visible(false).monospace(true).left_margin(10).right_margin(14).top_margin(8).bottom_margin(8).build();
        view.add_css_class("code");
        let digits = numbers.iter().max().map_or(1, |n| n.to_string().len()).max(2);
        let numbers = Rc::new(numbers);
        let (weak, its) = (view.downgrade(), numbers.clone());
        let gutter = Canvas::new(move |s, w, h| {
            let Some(v) = weak.upgrade() else { return };
            let (dim, layout) = (theme::rgba(theme::pal().dim.alpha(0.7)), v.create_pango_layout(None));
            layout.set_alignment(pango::Alignment::Right);
            layout.set_width(((w - 6.0) as i32) * pango::SCALE);
            let top = v.visible_rect().y();
            let (mut at, _) = v.line_at_y(top);
            loop {
                let (y, tall) = v.line_yrange(&at);
                let y = f64::from(y - top);
                if y > h {
                    break;
                }
                if let Some(n) = its.get(at.line() as usize).filter(|n| **n > 0) {
                    layout.set_text(&n.to_string());
                    s.save();
                    s.translate(&graphene::Point::new(0.0, y as f32));
                    s.append_layout(&layout, &dim);
                    s.restore();
                }
                if !at.forward_line() || tall == 0 && at.is_end() {
                    break;
                }
            }
        });
        gutter.set_size_request(digits as i32 * 8 + 18, -1);
        view.set_gutter(gtk::TextWindowType::Left, Some(&gutter));
        let scroll = gtk::ScrolledWindow::builder().child(&view).vexpand(true).hexpand(true).build();
        let g = gutter.downgrade();
        scroll.vadjustment().connect_value_changed(move |_| g.upgrade().iter().for_each(|g| g.queue_draw()));
        let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
        root.append(&scroll);
        if cut {
            let l = gtk::Label::builder().label(smooth_kit::t!("Показано только начало файла", "Only the beginning of the file is shown", de: "Nur der Anfang der Datei wird gezeigt", es: "Solo se muestra el principio del archivo", fr: "Seul le début du fichier est affiché", pl: "Pokazano tylko początek pliku")).xalign(0.0).build();
            l.add_css_class("code-cut");
            root.append(&l);
        }
        let me = Rc::new(Text { root, scroll, lines, widest, stop: Cancel::default() });
        if let Some(lang) = lang {
            paint(&buffer, text, lang, me.stop.clone());
        }
        me
    }
}
/// The colours come from a thread, and go in a part at a time.
fn paint(buffer: &gtk::TextBuffer, text: String, lang: String, stop: Cancel) {
    let weak = buffer.downgrade();
    task::spawn(async move {
        let its = stop.clone();
        // GTK counts letters, not bytes.
        let Ok(all) = task::background(move || {
            let (mut bytes, mut letters) = (0, 0);
            let mut count = |to: usize| {
                letters += text[bytes..to].chars().count();
                bytes = to;
                letters as i32
            };
            code::colours(&text, &lang, &|| its.is()).into_iter().map(|(a, b, i)| (count(a), count(b), i)).collect::<Vec<_>>()
        })
        .await
        else {
            return;
        };
        let Some(b) = weak.upgrade().filter(|_| !stop.is()) else { return };
        let dark = theme::pal().dark;
        let tags = [Ink::Comment, Ink::Text, Ink::Number, Ink::Word, Ink::Name].map(|i| {
            let t = gtk::TextTag::builder().foreground_rgba(&theme::rgba(ink(i, dark))).build();
            b.tag_table().add(&t);
            (i, t)
        });
        drop(b);
        for part in all.chunks(1500) {
            let Some(b) = weak.upgrade().filter(|_| !stop.is()) else { return };
            for (from, to, i) in part {
                if let Some((_, t)) = tags.iter().find(|t| t.0 == *i) {
                    b.apply_tag(t, &b.iter_at_offset(*from), &b.iter_at_offset(*to));
                }
            }
            drop(b);
            glib::timeout_future(std::time::Duration::from_millis(1)).await;
        }
    });
}
impl Body for Text {
    fn widget(&self) -> gtk::Widget {
        self.root.clone().upcast()
    }
    fn size(&self, (w, h): (f64, f64)) -> (f64, f64) {
        ((self.widest as f64 * 8.0 + 90.0).clamp(520.0, 920.0).min(w), (self.lines as f64 * LINE + 40.0).clamp(160.0, 860.0).min(h))
    }
    fn whole(&self, most: (f64, f64)) -> (f64, f64) {
        (self.size(most).0.max(900.0).min(most.0), most.1)
    }
    fn large(&self) -> bool {
        true
    }
    fn full(&self) -> bool {
        true
    }
    fn key(&self, k: gdk::Key) -> bool {
        super::scroll_key(&self.scroll.vadjustment(), k)
    }
    fn stop(&self) {
        self.stop.cancel();
    }
}
impl Drop for Text {
    fn drop(&mut self) {
        self.stop.cancel();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_without_an_end_is_broken_and_counted_once() {
        let (t, n) = tidy(&("a".repeat(LONG * 2 + 5) + "\nb\r\n"));
        assert_eq!(t.lines().map(str::len).collect::<Vec<_>>(), [LONG, LONG, 5, 1]);
        assert_eq!(n, [1, 0, 0, 2, 3]);
        assert_eq!(tidy(""), (String::new(), vec![1]));
    }
    #[test]
    fn what_cannot_be_shown_gets_a_dot() {
        assert_eq!(tidy("a\0b\tc\u{2028}d").0, "a·b\tc d");
    }
}
