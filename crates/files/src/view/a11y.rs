//! What a screen reader finds. The files are painted, so each one on the screen has an empty widget in its place that says
//! its name, and the one in focus is named to the system. They follow when the scrolling has come to rest.
use super::geom::Rect;
use super::model::Section;
use super::{columns, Inner};
use smooth_fs::listing::SortBy;
use smooth_kit::gtk::accessible::{Property, Relation, State as Is};
use smooth_kit::gtk::{self, glib, graphene, gsk, prelude::*};
use smooth_kit::t;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

/// Nobody has more on one screen, and a reader does not need more at a time.
const MOST: usize = 400;

#[derive(Default)]
pub struct Rows {
    all: RefCell<Vec<Row>>,
    /// The headings of the groups that can be seen: which one, what it says, and whether it is open.
    heads: RefCell<Vec<(gtk::Box, usize, String, Option<bool>)>>,
    waits: Cell<bool>,
    again: Cell<bool>,
}
struct Row {
    w: gtk::Box,
    at: usize,
    says: String,
    chosen: Option<bool>,
}

impl Rows {
    /// A moment after the last change.
    pub fn soon(&self, me: &Rc<Inner>) {
        self.again.set(true);
        if self.waits.replace(true) {
            return;
        }
        let me = Rc::downgrade(me);
        glib::timeout_add_local(Duration::from_millis(150), move || {
            let Some(me) = me.upgrade() else { return glib::ControlFlow::Break };
            if me.rows.again.replace(false) {
                return glib::ControlFlow::Continue;
            }
            me.rows.waits.set(false);
            me.rows.fill(&me);
            glib::ControlFlow::Break
        });
    }
    fn fill(&self, me: &Rc<Inner>) {
        let mut seen = vec![];
        me.plan.borrow().each_in(&me.seen(), false, |i| {
            if seen.len() < MOST {
                seen.push(i)
            }
        });
        let (shown, chosen) = (me.shown.borrow(), me.chosen.borrow());
        seen.retain(|i| *i < shown.items.len());
        // The one in focus is one of them even when it is scrolled away.
        let focus = chosen.focus.and_then(|f| shown.find(f));
        if let Some(f) = focus.filter(|f| !seen.contains(f)) {
            seen.push(f);
        }
        let mut all = self.all.borrow_mut();
        while all.len() > seen.len() {
            if let Some(r) = all.pop() {
                r.w.unparent();
            }
        }
        let count = shown.items.len() as i32;
        for (k, i) in seen.iter().enumerate() {
            let item = &shown.items[*i];
            if k == all.len() {
                let w = gtk::Box::builder().accessible_role(gtk::AccessibleRole::ListItem).can_target(false).can_focus(false).build();
                w.set_parent(&me.canvas);
                all.push(Row { w, at: usize::MAX, says: String::new(), chosen: None });
            }
            let r = &mut all[k];
            let kind = if item.e.link.is_some() {
                t!("Ссылка", "Link", de: "Verknüpfung", es: "Enlace", fr: "Lien", pl: "Łącze", pt: "Atalho", it: "Collegamento").to_string()
            } else {
                columns::text(&item.e, SortBy::Type, None)
            };
            let size = columns::text(&item.e, SortBy::Size, None);
            let says = [me.name_of(item), &kind, &size].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(", ");
            if r.says != says {
                r.w.update_property(&[Property::Label(&says)]);
                r.says = says;
            }
            if r.at != *i {
                r.w.update_relation(&[Relation::PosInSet(*i as i32 + 1), Relation::SetSize(count)]);
                r.at = *i;
            }
            let on = Some(chosen.has(item.id));
            if r.chosen != on {
                r.w.update_state(&[Is::Selected(on)]);
                r.chosen = on;
            }
        }
        match focus.and_then(|f| all.iter().find(|r| r.at == f)) {
            Some(r) => me.canvas.update_relation(&[Relation::ActiveDescendant(r.w.upcast_ref())]),
            None => me.canvas.reset_relation(gtk::AccessibleRelation::ActiveDescendant),
        }
        drop(all);
        self.fill_heads(me, &shown.sections);
        me.canvas.queue_allocate();
    }
    fn fill_heads(&self, me: &Inner, groups: &[Section]) {
        let seen = me.plan.borrow().headings(&me.seen());
        let mut heads = self.heads.borrow_mut();
        let seen: Vec<usize> = seen.filter(|g| *g < groups.len()).collect();
        while heads.len() > seen.len() {
            heads.pop().iter().for_each(|h| h.0.unparent());
        }
        for (k, g) in seen.into_iter().enumerate() {
            if k == heads.len() {
                let w = gtk::Box::builder().accessible_role(gtk::AccessibleRole::Heading).can_target(false).can_focus(false).build();
                w.update_property(&[Property::Level(2)]);
                w.set_parent(&me.canvas);
                heads.push((w, g, String::new(), None));
            }
            let (w, at, says, open) = &mut heads[k];
            *at = g;
            let now = format!("{} ({})", groups[g].title, groups[g].count);
            if *says != now {
                w.update_property(&[Property::Label(&now)]);
                *says = now;
            }
            let on = Some(groups[g].len > 0);
            if *open != on {
                w.update_state(&[Is::Expanded(on)]);
                *open = on;
            }
        }
        if let Some(h) = me.on_heading().and_then(|g| heads.iter().find(|h| h.1 == g)) {
            me.canvas.update_relation(&[Relation::ActiveDescendant(h.0.upcast_ref())]);
        }
    }
    pub fn place(&self, me: &Inner) {
        let (ox, oy) = me.canvas.offset();
        let plan = me.plan.borrow();
        let put = |w: &gtk::Box, c: Rect| {
            let _ = w.measure(gtk::Orientation::Horizontal, -1);
            w.allocate(c.w.max(1.0) as i32, c.h.max(1.0) as i32, -1, Some(gsk::Transform::new().translate(&graphene::Point::new((c.x - ox) as f32, (c.y - oy) as f32))));
        };
        self.all.borrow().iter().filter(|r| r.at < plan.len).for_each(|r| put(&r.w, plan.card(r.at)));
        self.heads.borrow().iter().for_each(|h| put(&h.0, plan.heading(h.1)));
    }
}
