//! How it looks. Only what is on the screen is painted, and what moves asks for the next frame by itself.
use super::columns::{self, TITLES};
use super::geom::Rect;
use super::model::{shown_name, Item, Section};
use super::{extra, Inner, State};
use smooth_fs::listing::SortBy;
use smooth_fs::prefs::View;
use smooth_fs::{clip, icons, thumbs, Location};
use smooth_kit::gtk::{self, gdk, graphene, gsk, pango, prelude::*};
use smooth_kit::{anim, icon, t, theme, Color, Pal};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

/// How long the highlight takes to come and to go, a picture to appear, and another folder to come in.
const COME: f32 = 120.0;
const GO: f32 = 200.0;
const FADE: f32 = 160.0;

struct Picture {
    /// What it was made for: the file may have changed.
    of: (i64, u64, u32),
    texture: Option<gdk::Texture>,
    since: i64,
    _wait: Option<thumbs::Wait>,
}
struct Sign {
    of: (std::sync::Arc<str>, i64, i32),
    image: gdk::Paintable,
}
/// What was made for the files on the screen, so that the next frame has it.
#[derive(Default)]
pub struct Made {
    texts: RefCell<HashMap<(u64, u8), pango::Layout>>,
    signs: RefCell<HashMap<u64, Sign>>,
    pictures: RefCell<HashMap<u64, Picture>>,
    /// How much of the highlight of the pointer and of the selection each file shows.
    glow: RefCell<HashMap<u64, (f32, f32)>>,
    last: Cell<i64>,
    moving: Cell<bool>,
    /// Since when this folder is there.
    pub came: Cell<i64>,
}
impl Made {
    pub fn forget_texts(&self) {
        self.texts.borrow_mut().clear();
    }
    pub fn forget(&self) {
        self.forget_texts();
        self.signs.borrow_mut().clear();
        self.pictures.borrow_mut().clear();
        self.glow.borrow_mut().clear();
    }
}

pub fn rect(r: &Rect) -> graphene::Rect {
    graphene::Rect::new(r.x as f32, r.y as f32, r.w as f32, r.h as f32)
}
pub fn fill(s: &gtk::Snapshot, r: &Rect, c: Color, round: f32) {
    let b = rect(r);
    if round > 0.0 {
        s.push_rounded_clip(&gsk::RoundedRect::from_rect(b, round));
        s.append_color(&theme::rgba(c), &b);
        s.pop();
    } else {
        s.append_color(&theme::rgba(c), &b);
    }
}
pub fn outline(s: &gtk::Snapshot, r: &Rect, c: Color, round: f32, width: f32) {
    let c = theme::rgba(c);
    s.append_border(&gsk::RoundedRect::from_rect(rect(r), round), &[width; 4], &[c; 4]);
}
/// White paper: on a white window nobody sees where it ends, so it gets an edge. A photo does without.
fn is_page(mime: &str) -> bool {
    mime == "application/pdf"
}
/// Where the text stands, without the free room above it.
pub fn text(s: &gtk::Snapshot, l: &pango::Layout, x: f64, y: f64, c: Color) {
    s.save();
    s.translate(&graphene::Point::new(x as f32, y as f32));
    s.append_layout(l, &theme::rgba(c));
    s.restore();
}
pub fn sign(on: &impl IsA<gtk::Widget>, name: &str, px: i32) -> pango::Layout {
    let l = on.create_pango_layout(Some(icon::sign(name).encode_utf8(&mut [0; 4])));
    let mut f = pango::FontDescription::from_string(icon::FONT);
    f.set_absolute_size(f64::from(px * pango::SCALE));
    l.set_font_description(Some(&f));
    l
}
/// A line of text that is cut in the middle, where the ending stays.
pub fn line(on: &impl IsA<gtk::Widget>, t: &str, px: f64, width: f64, cut: pango::EllipsizeMode) -> pango::Layout {
    let l = on.create_pango_layout(Some(&t.replace(['\n', '\r'], " ")));
    if px > 0.0 {
        let a = pango::AttrList::new();
        a.insert(pango::AttrSize::new_size_absolute((px * f64::from(pango::SCALE)) as i32));
        l.set_attributes(Some(&a));
    }
    if width >= 0.0 {
        l.set_width((width * f64::from(pango::SCALE)) as i32);
        l.set_ellipsize(cut);
    }
    l.set_single_paragraph_mode(true);
    // A text that runs the other way than the window would stand at the far end, away from its icon.
    let (way, window) = (pango::find_base_dir(&l.text()), l.context().base_dir());
    if way != pango::Direction::Neutral && (way == pango::Direction::Rtl) != (window == pango::Direction::Rtl) {
        l.set_alignment(pango::Alignment::Right);
    }
    l
}

/// The colour of a card. `hot` and `chosen` go from 0 to 1.
fn card(p: &Pal, focus: bool, hot: f32, chosen: f32) -> Color {
    let free = p.list.mix(p.text, 0.055 * hot);
    let taken = if focus { p.list.mix(p.accent, 0.20 + 0.06 * hot) } else { p.list.mix(p.text, 0.10 + 0.02 * hot) };
    free.mix(taken, chosen)
}
fn towards(v: f32, on: bool, ms: f32) -> f32 {
    if on {
        (v + ms / COME).min(1.0)
    } else {
        (v - ms / GO).max(0.0)
    }
}
fn ease(t: f32) -> f32 {
    1.0 - (1.0 - t).powi(3)
}

impl Inner {
    pub(super) fn paint(self: &Rc<Self>, s: &gtk::Snapshot) {
        let p = theme::pal();
        let (w, h) = (f64::from(self.canvas.width()), f64::from(self.canvas.height()));
        let now = self.canvas.frame_clock().map_or(0, |c| c.frame_time());
        let animated = anim::enabled();
        // After a rest the first step is a small one: time has passed in which nothing moved.
        let ms = if self.made.moving.get() { ((now - self.made.last.get()) as f32 / 1000.0).clamp(0.0, 50.0) } else { 4.0 };
        self.made.last.set(now);
        let mut moves = false;

        let came = if animated { ((now - self.made.came.get()) as f32 / 1000.0 / FADE).clamp(0.0, 1.0) } else { 1.0 };
        moves |= came < 1.0;
        s.push_opacity(f64::from(1.0 - (1.0 - came).powi(2)));
        let (x, y) = self.canvas.offset();
        let seen = Rect::new(x, y, w, h);
        let shown = self.shown.borrow();
        let plan = self.plan.borrow();
        if shown.items.is_empty() && shown.sections.is_empty() {
            self.paint_message(s, &p, w, h);
        }
        s.save();
        s.translate(&graphene::Point::new(-x as f32, -y as f32));
        let on = self.on_heading().filter(|_| self.by_keys.get() && self.awake());
        for g in plan.headings(&seen) {
            if let Some(one) = shown.sections.get(g) {
                self.paint_heading(s, &p, &plan.heading(g), one, self.hot_heading.get() == Some(g));
                if on == Some(g) {
                    outline(s, &plan.heading(g).inset(6.0, 3.0), p.accent.alpha(0.8), 10.0, 1.0);
                }
            }
        }
        let chosen = self.chosen.borrow();
        let focus = self.awake();
        let mut glow = HashMap::new();
        let was = self.made.glow.take();
        let mut wanted = vec![];
        let widths = self.widths.borrow();
        let extras = self.extras.get();
        plan.each_in(&seen, false, |i| {
            let Some(item) = shown.items.get(i) else { return };
            let hot = self.hot.get() == Some(item.id) && self.band.borrow().is_none();
            let on = chosen.has(item.id) || self.lit.get() == Some(item.id);
            let rest = (f32::from(u8::from(hot)), f32::from(u8::from(on)));
            let g = match was.get(&item.id) {
                Some(g) if animated => (towards(g.0, hot, ms), towards(g.1, on, ms)),
                _ => rest,
            };
            moves |= g != rest;
            glow.insert(item.id, g);
            let place = plan.rect(i);
            let c = plan.card(i);
            if let Some(odd) = extra::stripe(&p, i).filter(|_| extras.stripes && plan.form.view == View::Details) {
                fill(s, &place, odd, 0.0);
            }
            if g != (0.0, 0.0) {
                fill(s, &c, card(&p, focus || self.lit.get() == Some(item.id), ease(g.0), ease(g.1)), 10.0);
            }
            if focus && self.by_keys.get() && chosen.focus == Some(item.id) {
                outline(s, &c, p.accent.alpha(0.8), 10.0, 1.0);
            }
            if clip::is_copied(&item.e.path) {
                outline(s, &c, p.accent.alpha(0.55), 10.0, 1.0);
            }
            let cut = clip::is_cut(&item.e.path);
            if cut {
                s.push_opacity(0.5);
            }
            match plan.form.view {
                View::Icons => moves |= self.paint_icon(s, &p, item, &place, now, animated, &mut wanted),
                View::List => self.paint_line(s, &p, item, &c),
                View::Details => self.paint_row(s, &p, item, &c, &widths, ease(g.1)),
            }
            if cut {
                s.pop();
            }
            if let Some(r) = self.box_of(i).filter(|_| hot || on) {
                self.paint_box(s, &p, &r, on);
            }
        });
        *self.made.glow.borrow_mut() = glow;
        let band = self.band.borrow().as_ref().map(|b| (b.rect(), 1.0)).or_else(|| {
            let (r, since) = self.faded.get()?;
            let left = if animated { 1.0 - (now - since) as f32 / 1000.0 / FADE } else { 0.0 };
            if left <= 0.0 {
                self.faded.set(None);
                return None;
            }
            moves = true;
            Some((r, left))
        });
        if let Some((r, k)) = band {
            fill(s, &r, p.accent.alpha(0.12 * k), 0.0);
            outline(s, &r, p.accent.mix(p.text, 0.12).alpha(k), 0.0, 1.0);
        }
        s.restore();
        s.pop();
        drop((shown, plan, chosen));
        if !wanted.is_empty() {
            self.ask_pictures(wanted);
        }
        if moves {
            self.next_frame();
        } else {
            self.made.moving.set(false);
        }
    }
    /// The keyboard is here, or in a menu, a field or a drag that belongs to what is chosen.
    fn awake(&self) -> bool {
        let menu = || self.canvas.root().and_then(|r| r.focus()).is_some_and(|f| f.ancestor(gtk::Popover::static_type()).is_some());
        self.canvas.has_focus() || self.field.borrow().is_some() || self.carry.out.get() || menu()
    }
    fn next_frame(self: &Rc<Self>) {
        if !self.made.moving.replace(true) {
            let me = Rc::downgrade(self);
            self.canvas.add_tick_callback(move |c, _| {
                if !me.upgrade().is_some_and(|me| me.made.moving.get()) {
                    return gtk::glib::ControlFlow::Break;
                }
                c.queue_draw();
                gtk::glib::ControlFlow::Continue
            });
        }
    }

    fn paint_heading(&self, s: &gtk::Snapshot, p: &Pal, r: &Rect, one: &Section, hot: bool) {
        if hot {
            fill(s, &r.inset(6.0, 3.0), p.list.mix(p.text, 0.055), 10.0);
        }
        let mid = r.y + r.h / 2.0;
        let mark = sign(&self.canvas, if one.len == 0 { "chevron_right" } else { "chevron_down" }, 12);
        text(s, &mark, r.x + 16.0, mid - f64::from(mark.pixel_size().1) / 2.0, p.dim);
        let l = line(&self.canvas, &format!("{} ({})", one.title, one.count), 0.0, r.w - 60.0, pango::EllipsizeMode::End);
        text(s, &l, r.x + 36.0, mid - f64::from(l.pixel_size().1) / 2.0, p.dim.mix(p.text, 0.45));
    }
    /// The text of a file, made once. `k` is which one.
    pub(super) fn made(&self, id: u64, k: u8, make: impl FnOnce() -> pango::Layout) -> pango::Layout {
        let mut all = self.made.texts.borrow_mut();
        if all.len() > 6000 {
            all.clear();
        }
        all.entry((id, k)).or_insert_with(make).clone()
    }
    pub(super) fn name_of<'a>(&self, item: &'a Item) -> &'a str {
        shown_name(&item.e, self.settings.borrow().endings)
    }
    /// Its icon in a square of `px`.
    fn icon_of(&self, item: &Item, px: i32) -> gdk::Paintable {
        let of = (item.e.mime.clone(), item.e.modified, px);
        let mut all = self.made.signs.borrow_mut();
        if all.len() > 3000 {
            all.clear();
        }
        match all.get(&item.id) {
            Some(s) if s.of == of => s.image.clone(),
            _ => {
                let image = icons::of(&item.e, px, self.canvas.scale_factor());
                all.insert(item.id, Sign { of, image: image.clone() });
                image
            }
        }
    }
    fn paint_sign(&self, s: &gtk::Snapshot, p: &Pal, item: &Item, x: f64, y: f64, px: f64) {
        let image = self.icon_of(item, px as i32);
        s.save();
        s.translate(&graphene::Point::new(x as f32, y as f32));
        image.snapshot(s, px, px);
        s.restore();
        self.paint_mark(s, p, item, x, y + px, px);
    }
    /// A link has an arrow at its lower left corner, and a broken one a warning.
    fn paint_mark(&self, s: &gtk::Snapshot, p: &Pal, item: &Item, x: f64, foot: f64, px: f64) {
        if item.e.link.is_none() {
            return;
        }
        let side = (px * 0.3).clamp(10.0, 30.0).round();
        let r = Rect::new(x - if px < 24.0 { 3.0 } else { 0.0 }, foot - side + if px < 24.0 { 2.0 } else { 0.0 }, side, side);
        let (name, back, ink) = if item.e.broken { ("warning", p.warn, smooth_kit::theme::rgb(0x101014)) } else { ("arrow_redo", Color::WHITE, smooth_kit::theme::rgb(0x0a64d0)) };
        fill(s, &r, back, (side * 0.22) as f32);
        if !p.dark && !item.e.broken {
            outline(s, &r, p.line, (side * 0.22) as f32, 1.0);
        }
        let l = sign(&self.canvas, name, (side * 0.8) as i32);
        let (w, h) = l.pixel_size();
        text(s, &l, r.x + (side - f64::from(w)) / 2.0, r.y + (side - f64::from(h)) / 2.0, ink);
    }

    fn paint_icon(&self, s: &gtk::Snapshot, p: &Pal, item: &Item, place: &Rect, now: i64, animated: bool, wanted: &mut Vec<Item>) -> bool {
        let zoom = self.look.borrow().zoom as f64;
        let (x, y) = (place.x + ((place.w - zoom) / 2.0).floor(), place.y + 4.0);
        let mut moves = false;
        let mut bare = true;
        if self.settings.borrow().thumbnails && thumbs::possible(&item.e) {
            let px = (zoom * f64::from(self.canvas.scale_factor())) as u32;
            let of = (item.e.modified, item.e.size, px);
            let mut all = self.made.pictures.borrow_mut();
            let old = all.get(&item.id);
            if old.is_none_or(|o| o.of != of) {
                // Another size: the old one is stretched until the new one is there.
                let ready = thumbs::ready(&item.e, px);
                if ready.is_none() {
                    wanted.push(item.clone());
                }
                let before = old.and_then(|o| o.texture.clone());
                let since = if ready.is_some() || before.is_some() { 0 } else { now };
                all.insert(item.id, Picture { of, texture: ready.or(before), since, _wait: None });
            }
            if let Some(Picture { texture: Some(t), since, .. }) = all.get(&item.id) {
                let (tw, th) = (f64::from(t.width()), f64::from(t.height()));
                let k = (zoom / tw.max(th)).min(if tw.max(th) * 2.0 < zoom { 2.0 } else { f64::MAX });
                let (w, h) = ((tw * k).round(), (th * k).round());
                let at = Rect::new(x + ((zoom - w) / 2.0).floor(), y + ((zoom - h) / 2.0).floor(), w, h);
                let f = if animated { ((now - since) as f32 / 1000.0 / FADE).clamp(0.0, 1.0) } else { 1.0 };
                if f < 1.0 {
                    moves = true;
                    s.push_opacity(f64::from(1.0 - f));
                    self.paint_sign(s, p, item, x, y, zoom);
                    s.pop();
                    s.push_opacity(f64::from(f));
                }
                s.append_scaled_texture(t, gsk::ScalingFilter::Trilinear, &rect(&at));
                if is_page(&item.e.mime) {
                    outline(s, &at, p.text.alpha(0.12), 0.0, 1.0);
                }
                if f < 1.0 {
                    s.pop();
                }
                self.paint_mark(s, p, item, at.x, at.bottom(), zoom);
                bare = false;
            }
        }
        if bare {
            self.paint_sign(s, p, item, x, y, zoom);
        }
        self.paint_badge(s, p, item, &Rect::new(x, y, zoom, zoom));
        if self.renaming(item.id) {
            return moves;
        }
        let wide = place.w - super::geom::space(self.settings.borrow().compact).gap_x - 4.0;
        let l = self.made(item.id, 0, || {
            let l = line(&self.canvas, self.name_of(item), 0.0, wide, pango::EllipsizeMode::Middle);
            l.set_wrap(pango::WrapMode::WordChar);
            l.set_height(-2);
            l.set_alignment(pango::Alignment::Center);
            l
        });
        text(s, &l, place.x + (place.w - wide) / 2.0, y + zoom + 3.0, p.text);
        moves
    }
    fn paint_line(&self, s: &gtk::Snapshot, p: &Pal, item: &Item, c: &Rect) {
        let mid = c.y + c.h / 2.0;
        let left = c.x + self.aside();
        self.paint_sign(s, p, item, left + 7.0, (mid - 8.0).floor(), 16.0);
        if !self.renaming(item.id) {
            let l = self.made(item.id, 1, || line(&self.canvas, self.name_of(item), 0.0, c.right() - left - 31.0 - 6.0, pango::EllipsizeMode::Middle));
            text(s, &l, left + 31.0, mid - f64::from(l.pixel_size().1) / 2.0, p.text);
        }
    }
    fn paint_row(&self, s: &gtk::Snapshot, p: &Pal, item: &Item, c: &Rect, widths: &[f64], chosen: f32) {
        let mid = c.y + c.h / 2.0;
        let dim = p.dim.mix(p.text, 0.45 * chosen);
        let mut left = 0.0;
        for (k, (by, _)) in self.look.borrow().columns.iter().enumerate() {
            let w = widths.get(k).copied().unwrap_or(0.0);
            if w <= 0.0 {
                continue;
            }
            if *by == SortBy::Name {
                let x = left + self.icon_x(left);
                self.paint_sign(s, p, item, x, (mid - 8.0).floor(), 16.0);
                if !self.renaming(item.id) {
                    let l = self.made(item.id, 2, || line(&self.canvas, self.name_of(item), 0.0, left + w - 8.0 - x - 26.0, pango::EllipsizeMode::Middle));
                    text(s, &l, x + 26.0, mid - f64::from(l.pixel_size().1) / 2.0, p.text);
                }
            } else {
                let l = self.made(item.id, 8 + k as u8, || {
                    let size = self.sizes.borrow().get(&item.id).copied().flatten();
                    let cut = if *by == SortBy::Place { pango::EllipsizeMode::Start } else { pango::EllipsizeMode::End };
                    line(&self.canvas, &columns::text(&item.e, *by, size), 12.0, (left + w).min(c.right() - 2.0) - 8.0 - left - 10.0, cut)
                });
                text(s, &l, left + 10.0, mid - f64::from(l.pixel_size().1) / 2.0, dim);
            }
            left += w;
        }
    }
    /// An empty folder says so, and so does one that cannot be read.
    fn paint_message(&self, s: &gtk::Snapshot, p: &Pal, w: f64, h: f64) {
        let Some((mark, words)) = self.message() else { return };
        let mid = (h / 3.0).round();
        let l = sign(&self.canvas, mark, 40);
        text(s, &l, (w - f64::from(l.pixel_size().0)) / 2.0, mid - 40.0, p.list.mix(p.dim, 0.5));
        let l = line(&self.canvas, &words, 14.0, (w - 40.0).max(60.0), pango::EllipsizeMode::End);
        l.set_wrap(pango::WrapMode::WordChar);
        l.set_height(-4);
        l.set_alignment(pango::Alignment::Center);
        text(s, &l, ((w - (w - 40.0).max(60.0)) / 2.0).round(), mid + 14.0, p.dim);
    }
    pub(super) fn message(&self) -> Option<(&'static str, String)> {
        let search = matches!(*self.at.borrow(), Location::Search(_));
        let words = match self.state.get() {
            State::Quiet => return None,
            State::Reading if search => t!("Поиск…", "Searching…", ar: "جارٍ البحث…", ja: "検索中…", pt: "Procurando…", zh: "正在搜索…", es: "Buscando…", de: "Suche…", fr: "Recherche en cours…", tr: "Aranıyor…", tw: "搜尋中…", ko: "검색 중…", uk: "Пошук…", pl: "Wyszukiwanie…"),
            State::Reading => t!("Загрузка…", "Loading…", ja: "読み込み中…", pt: "Carregando…", zh: "正在加载…", cs: "Načítání…", es: "Cargando…", de: "Wird geladen…", fr: "Chargement…", tr: "Yükleniyor…", tw: "載入中…", ko: "불러오는 중…", uk: "Завантаження…", ar: "جارٍ التحميل…", pl: "Ładowanie…"),
            State::Denied => {
                let t = t!("У вас нет доступа к этой папке. Администратор может её открыть.", "You don't have access to this folder. An administrator may be able to open it.", ar: "ليس لديك حق الوصول إلى هذا المجلد. قد يتمكن المسؤول من فتحه.", ja: "このフォルダーへのアクセス許可がありません。管理者なら開ける場合があります。", pt: "Você não tem acesso a esta pasta. Um administrador talvez possa abri-la.", zh: "你没有访问此文件夹的权限。管理员也许可以打开它。", es: "No tienes acceso a esta carpeta. Es posible que un administrador pueda abrirla.", de: "Sie haben keinen Zugriff auf diesen Ordner. Ein Administrator kann ihn möglicherweise öffnen.", fr: "Vous n'avez pas accès à ce dossier. Un administrateur peut peut-être l'ouvrir.", tr: "Bu klasöre erişiminiz yok. Bir yönetici açabilir.", tw: "您沒有此資料夾的存取權限。系統管理員也許可以開啟它。", uk: "У вас немає доступу до цієї папки. Адміністратор може її відкрити.", pl: "Nie masz dostępu do tego folderu. Administrator może go otworzyć.");
                return Some(("lock_closed", t.into()));
            }
            State::Missing => return Some(("folder", t!("Эта папка не найдена", "This folder was not found", ja: "このフォルダーは見つかりません", pt: "Esta pasta não foi encontrada", zh: "找不到此文件夹", es: "No se encontró esta carpeta", de: "Dieser Ordner wurde nicht gefunden", fr: "Ce dossier est introuvable", tr: "Bu klasör bulunamadı", tw: "找不到此資料夾", uk: "Цю теку не знайдено", pl: "Nie znaleziono tego folderu").into())),
            State::Failed => return Some(("error_circle", self.trouble.borrow().clone())),
            State::Ready if search || !self.filter.borrow().is_empty() => return Some(("search", t!("Ничего не найдено", "Nothing found", ar: "لم يتم العثور على شيء", ja: "何も見つかりません", pt: "Nada encontrado", zh: "未找到任何内容", es: "No se encontró nada", de: "Nichts gefunden", fr: "Aucun résultat", tr: "Bir şey bulunamadı", tw: "找不到任何項目", ko: "검색 결과가 없습니다", uk: "Нічого не знайдено", pl: "Nic nie znaleziono").into())),
            State::Ready if *self.at.borrow() == Location::Trash => return Some(("delete", t!("Корзина пуста", "The trash is empty", ja: "ごみ箱は空です", pt: "A lixeira está vazia", zh: "回收站为空", es: "La papelera está vacía", de: "Der Papierkorb ist leer", fr: "La corbeille est vide", tr: "Çöp kutusu boş", tw: "資源回收筒是空的", uk: "Кошик порожній", pl: "Kosz jest pusty").into())),
            State::Ready => t!("Эта папка пуста", "This folder is empty", ar: "هذا المجلد فارغ", ja: "このフォルダーは空です", pt: "Esta pasta está vazia", zh: "此文件夹为空", es: "Esta carpeta está vacía", de: "Dieser Ordner ist leer", fr: "Ce dossier est vide", tr: "Bu klasör boş", tw: "此資料夾是空的", ko: "이 폴더는 비어 있습니다", uk: "Ця тека порожня", pl: "Ten folder jest pusty"),
        };
        Some((if search { "search" } else { "folder" }, words.into()))
    }

    /// Asks for the small pictures of what is on the screen, and forgets those that are far away.
    fn ask_pictures(self: &Rc<Self>, wanted: Vec<Item>) {
        let me = Rc::downgrade(self);
        // Not while painting: one that is there at once would want to be painted again.
        gtk::glib::idle_add_local_once(move || {
            let Some(me) = me.upgrade() else { return };
            me.forget_far();
            // The last one asked for comes first, which is the one at the top.
            for item in wanted.into_iter().rev() {
                let Some(px) = me.made.pictures.borrow().get(&item.id).map(|p| p.of.2) else { continue };
                let (weak, id) = (Rc::downgrade(&me), item.id);
                let wait = thumbs::get(&item.e, px, move |t| {
                    let Some(me) = weak.upgrade() else { return };
                    let Some(t) = t else { return };
                    let now = me.canvas.frame_clock().map_or(0, |c| c.frame_time());
                    if let Some(p) = me.made.pictures.borrow_mut().get_mut(&id).filter(|p| p.of.2 == px) {
                        p.since = if p.texture.is_some() { 0 } else { now };
                        p.texture = Some(t);
                    }
                    me.canvas.queue_draw();
                });
                if let Some(p) = me.made.pictures.borrow_mut().get_mut(&id) {
                    p._wait = Some(wait);
                }
            }
        });
    }
    /// Pictures take memory. Those within two screens stay, the others `thumbs` still has for a while.
    fn forget_far(&self) {
        if self.made.pictures.borrow().len() < 100 {
            return;
        }
        let (x, y) = self.canvas.offset();
        let (w, h) = (f64::from(self.canvas.width()), f64::from(self.canvas.height()));
        let (shown, mut near) = (self.shown.borrow(), std::collections::HashSet::new());
        self.plan.borrow().each_in(&Rect::new(x - w, y - h, 3.0 * w, 3.0 * h), false, |i| {
            near.extend(shown.items.get(i).map(|i| i.id));
        });
        self.made.pictures.borrow_mut().retain(|id, _| near.contains(id));
    }

    /// The titles of the columns.
    pub(super) fn paint_titles(&self, s: &gtk::Snapshot) {
        let p = theme::pal();
        let look = self.look.borrow();
        let widths = self.widths.borrow();
        let drag = self.title_drag.borrow();
        let all: f64 = widths.iter().sum();
        let mut left = 0.0;
        for (k, (by, _)) in look.columns.iter().enumerate() {
            let w = widths.get(k).copied().unwrap_or(0.0);
            if w <= 0.0 {
                continue;
            }
            let hot = self.hot_title.get() == Some(columns::Spot::Title(k));
            if hot {
                fill(s, &Rect::new(left + 2.0, 3.0, w - 4.0, TITLES - 8.0), p.list.mix(p.text, 0.055), 8.0);
            }
            let sorted = look.order.by == *by;
            let x = left + if *by == SortBy::Name { self.icon_x(left) } else { 10.0 };
            let l = line(&self.head, columns::title(*by), 12.0, left + w - x - 6.0, pango::EllipsizeMode::End);
            let (tw, th) = l.pixel_size();
            text(s, &l, x, ((TITLES - 2.0 - f64::from(th)) / 2.0).round() + 1.0, if sorted || hot { p.text } else { p.dim });
            if sorted {
                let m = sign(&self.head, if look.order.down { "chevron_down" } else { "chevron_up" }, 9);
                text(s, &m, x + (f64::from(tw) - f64::from(m.pixel_size().0)) / 2.0, 0.0, p.dim);
            }
            left += w;
            if left + 0.5 < all || self.fitted() {
                let lit = self.hot_title.get() == Some(columns::Spot::Divider(k));
                fill(s, &Rect::new(left - 1.0, 9.0, if lit { 2.0 } else { 1.0 }, TITLES - 20.0), if lit { p.accent } else { p.line }, 0.0);
            }
        }
        if let Some(r) = self.box_of_all() {
            self.paint_box(s, &p, &r, self.all_chosen());
        }
        if let Some(d) = drag.as_ref().filter(|d| d.moving && matches!(d.spot, columns::Spot::Title(_))) {
            let x: f64 = widths[..d.gap.min(widths.len())].iter().sum();
            fill(s, &Rect::new((x - 1.0).max(0.0), 4.0, 2.0, TITLES - 8.0), p.accent, 1.0);
        }
    }
}
/// The icon stands a little further in when the name is the first column.
pub fn name_x(left: f64) -> f64 {
    if left == 0.0 {
        16.0
    } else {
        10.0
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_page_has_an_edge_and_a_picture_has_none() {
        assert!(super::is_page("application/pdf"));
        assert!(!super::is_page("image/png") && !super::is_page("video/mp4"));
    }
}
