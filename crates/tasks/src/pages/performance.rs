//! The page with the graphs: the devices on the left, the one that is chosen on the right.
use super::graph::Graph;
use super::items::{self, Form, Item, Kind};
use super::paint::{fill, frame, Area, Paint, Placer};
use super::sheet::{self, Has};
use super::{cards, Body};
use crate::app::Host;
use crate::data::{Gpu, Snapshot};
use crate::store;
use smooth_kit::gtk::{self, gdk, glib, pango, prelude::*};
use smooth_kit::menu::{self, Item as Entry, Row as Line};
use smooth_kit::t;
use smooth_kit::theme::{self, css, pal, Color};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

const LEAST: i32 = 37;

pub fn new(host: Rc<dyn Host>) -> Rc<dyn Body> {
    theme::add_css(|p| {
        format!(
            "
.smooth .device {{ background: transparent; border-radius: 6px; padding: 0; margin: 2px; min-height: 0; }}
.smooth .device:hover {{ background: {}; }}
.smooth .device.chosen {{ background: {}; }}
.smooth .small {{ font-size: 12px; }}
.smooth .big {{ font-size: 20px; }}
.smooth .huge {{ font-size: 30px; }}
",
            css(p.hover),
            css(p.active)
        )
    });
    let page = Rc::new_cyclic(|me: &std::rc::Weak<Page>| {
        let rows = Rc::new(RefCell::new(vec![]));
        let list = scroller(&gtk::Box::new(gtk::Orientation::Vertical, 0));
        let right = scroller(&gtk::Box::new(gtk::Orientation::Vertical, 0));
        let line = gtk::Box::new(gtk::Orientation::Vertical, 0);
        line.add_css_class("line");
        let (view, summary) = (Rc::new(Cell::new(600)), Rc::new(Cell::new(false)));
        let root = {
            let (view, summary, right) = (view.clone(), summary.clone(), right.downgrade());
            Placer::new(
                vec![list.clone().upcast(), line.upcast(), right.upgrade().expect("made above").upcast()],
                move |w, h| {
                    let side = if summary.get() { 0 } else { 268.min((w / 3).max(200)) };
                    if view.replace(h) != h {
                        // The graphs take a share of what can be seen.
                        if let Some(c) = right.upgrade().and_then(|r| r.child()).and_then(|c| c.first_child()) {
                            c.queue_resize();
                        }
                    }
                    vec![(0, 0, side, h), (side, 0, i32::from(side > 0), h), (side + 1, 0, w - side - 1, h)]
                },
                |_| 0,
            )
        };
        root.set_hexpand(true);
        root.set_vexpand(true);
        Page { me: me.clone(), host, root, list, right, rows, view, summary, chosen: RefCell::default(), sheet: RefCell::default() }
    });
    page.listen();
    let s = page.host.snapshot();
    page.update(&s);
    let me = Rc::downgrade(&page);
    theme::on_change(move |_| me.upgrade().iter().for_each(|p| p.again()));
    let me = Rc::downgrade(&page);
    store::on_change(move |_| me.upgrade().iter().for_each(|p| p.again()));
    page
}

struct Page {
    me: std::rc::Weak<Page>,
    host: Rc<dyn Host>,
    root: Placer,
    list: gtk::ScrolledWindow,
    right: gtk::ScrolledWindow,
    rows: Rc<RefCell<Vec<Row>>>,
    /// The height of the page.
    view: Rc<Cell<i32>>,
    summary: Rc<Cell<bool>>,
    chosen: RefCell<Kind>,
    sheet: RefCell<Option<Shown>>,
}
struct Row {
    kind: Kind,
    button: gtk::Button,
    graph: Graph,
    labels: [gtk::Label; 3],
}
/// The right side as it was built: it is built anew when something else has to be on it.
struct Shown {
    kind: Kind,
    has: Has,
    keys: Vec<String>,
    title: gtk::Label,
    device: gtk::Label,
    graphs: Vec<(Graph, Option<(gtk::Label, gtk::Label)>)>,
    span: gtk::Label,
    parts: Option<(gtk::Label, Paint, Rc<RefCell<Vec<(f32, Color)>>>)>,
    values: Vec<gtk::Label>,
}

fn scroller(child: &impl IsA<gtk::Widget>) -> gtk::ScrolledWindow {
    cards::arrows(gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).child(child).build())
}
fn label(text: &str, classes: &[&str]) -> gtk::Label {
    gtk::Label::builder().label(text).xalign(0.0).ellipsize(pango::EllipsizeMode::End).single_line_mode(true).css_classes(classes).build()
}
/// Only what has changed: a new text means a new layout.
fn say(l: &gtk::Label, text: &str) {
    if l.text() != text {
        l.set_text(text);
    }
}
fn wide(w: &impl IsA<gtk::Widget>) -> i32 {
    w.measure(gtk::Orientation::Horizontal, -1).1
}

impl Body for Page {
    fn widget(&self) -> gtk::Widget {
        self.root.clone().upcast()
    }
    fn first(&self) -> gtk::Widget {
        self.right.clone().upcast()
    }
    fn update(&self, s: &Snapshot) {
        let set = store::settings();
        let kinds = items::kinds(s, &set);
        if !kinds.contains(&self.chosen.borrow()) {
            self.chosen.replace(Kind::Cpu);
        }
        let chosen = self.chosen.borrow().clone();
        let all = items::items(s, &set, pal().dark, &chosen);
        if !self.rows.borrow().iter().map(|r| &r.kind).eq(all.iter().map(|i| &i.kind)) {
            self.fill_list(&all);
        }
        for (r, i) in self.rows.borrow().iter().zip(&all) {
            r.graph.set(s.number, i.thumb.as_ref().unwrap_or(&i.graphs[0]));
            for (l, text) in r.labels.iter().zip([&i.title, &i.line1, &i.line2]) {
                say(l, text);
            }
            if r.kind == chosen {
                r.button.add_css_class("chosen")
            } else {
                r.button.remove_css_class("chosen")
            }
        }
        if let Some(i) = all.iter().find(|i| i.kind == chosen) {
            self.show(i, s.number, set.every);
        }
    }
}

impl Page {
    /// The same reading once more, after something else than the numbers has changed.
    fn again(&self) {
        let s = self.host.snapshot();
        self.update(&s);
    }
    fn choose(&self, k: Kind) {
        if self.chosen.replace(k.clone()) != k {
            self.right.vadjustment().set_value(0.0);
            self.again();
        }
    }
    fn toggle_summary(&self) {
        self.summary.set(!self.summary.get());
        self.again();
        self.root.queue_resize();
    }

    fn fill_list(&self, all: &[Item]) {
        let rows: Vec<Row> = all
            .iter()
            .map(|i| {
                let labels = [label(&i.title, &[]), label(&i.line1, &["dim", "small"]), label(&i.line2, &["dim", "small"])];
                let graph = Graph::new(false);
                let details = labels.clone();
                let place = move |w: i32, h: i32| -> Vec<Area> {
                    // The button has a margin of 2 that the original counts as part of the row.
                    let (full, pad) = (h + 4, 10.min((h + 4) / 7));
                    let used: Vec<usize> = (1..3).filter(|i| !details[*i].text().is_empty()).collect();
                    let lines = sheet::item_lines(full, used.len());
                    // When only one detail fits it is the last one: the load, not the model.
                    let dropped = used.len() + 1 - lines.len();
                    let mut out = vec![(8, pad - 2, 72, full - 2 * pad), (0, 0, 0, 0), (0, 0, 0, 0), (0, 0, 0, 0)];
                    let line = |(t, lh): (i32, i32)| (90, t - 2, w - 90 - 6, lh);
                    out[1] = line(lines[0]);
                    for (at, n) in lines[1..].iter().zip(&used[dropped..]) {
                        out[1 + n] = line(*at);
                    }
                    out
                };
                let kids = std::iter::once(graph.clone().upcast()).chain(labels.iter().map(|l| l.clone().upcast())).collect();
                let button = gtk::Button::builder().child(&Placer::new(kids, place, |_| LEAST)).build();
                button.add_css_class("device");
                Row { kind: i.kind.clone(), button, graph, labels }
            })
            .collect();
        let n = rows.len() as i32;
        let column = Placer::new(
            rows.iter().map(|r| r.button.clone().upcast()).collect(),
            move |w, h| {
                let tall = 76.min((h - 16) / n).max(LEAST + 4);
                (0..n).map(|i| (6, 8 + i * tall, w - 12, tall)).collect()
            },
            move |_| n * (LEAST + 4) + 16,
        );
        self.list.set_child(Some(&column));
        self.rows.replace(rows);
        self.listen_rows();
    }

    fn show(&self, i: &Item, number: u64, every: u64) {
        let has = Has { form: i.form, graphs: i.graphs.len(), parts: i.parts.is_some(), stats: i.stats.len(), facts: i.facts.len(), summary: self.summary.get() };
        let keys = || i.stats.iter().chain(&i.facts).map(|p| &p.0);
        let fits = self.sheet.borrow().as_ref().is_some_and(|s| s.kind == i.kind && s.has == has && s.keys.iter().eq(keys()));
        if !fits {
            self.sheet.replace(Some(self.build(i, has, keys().cloned().collect())));
        }
        let shown = self.sheet.borrow();
        let Some(s) = &*shown else { return };
        say(&s.title, &i.title);
        say(&s.device, &i.device);
        say(&s.span, &items::span(every));
        for ((g, labels), spec) in s.graphs.iter().zip(&i.graphs) {
            g.set(number, spec);
            if let Some((l, r)) = labels {
                say(l, &spec.label);
                say(r, &spec.right);
            }
        }
        for (l, (_, v)) in s.values.iter().zip(i.stats.iter().chain(&i.facts)) {
            say(l, v);
        }
        if let (Some((l, bar, kept)), Some((text, parts))) = (&s.parts, &i.parts) {
            say(l, text);
            if *kept.borrow() != *parts {
                kept.replace(parts.clone());
                bar.queue_draw();
            }
        }
    }

    fn build(&self, i: &Item, has: Has, keys: Vec<String>) -> Shown {
        let (title, device) = (label(&i.title, &["huge"]), label(&i.device, &["big"]));
        device.set_xalign(1.0);
        device.set_ellipsize(pango::EllipsizeMode::Middle);
        device.set_tooltip_text(Some(&i.device));
        let small = |t: &str| label(t, &["dim", "small"]);
        let right = |t: &str| {
            let l = small(t);
            l.set_xalign(1.0);
            l
        };
        // The graphs, each with what it shows and its top; tiles have that once for all of them.
        let tiles = i.form == Form::Tiles;
        let graphs: Vec<(Graph, Option<(gtk::Label, gtk::Label)>)> = i
            .graphs
            .iter()
            .enumerate()
            .map(|(n, spec)| {
                let g = Graph::new(!tiles);
                g.update_property(&[gtk::accessible::Property::Label(&format!("{} {}", i.title, spec.label))]);
                (g, (!tiles || n == 0).then(|| (small(&spec.label), right(&spec.right))))
            })
            .collect();
        let legend = small("");
        legend.set_markup(&i.legend.iter().map(|(c, text)| format!("<span color=\"{}\">■</span> {}", c.hex(), glib::markup_escape_text(text))).collect::<Vec<_>>().join("    "));
        let mut kids: Vec<gtk::Widget> = vec![legend.clone().upcast()];
        for (g, l) in &graphs {
            kids.push(g.clone().upcast());
            kids.extend(l.iter().flat_map(|(a, b)| [a.clone().upcast(), b.clone().upcast()]));
        }
        let place = {
            let (labels, form): (Vec<_>, _) = (graphs.iter().map(|g| g.1.clone()).collect(), i.form);
            move |w: i32, h: i32| -> Vec<Area> {
                let head = |(x, y, w, _): Area, l: &(gtk::Label, gtk::Label)| {
                    let (a, b) = sheet::split(w, wide(&l.0), wide(&l.1), 8);
                    [(x, y, a, 18), (x + w - b, y, b, 18)]
                };
                let top = if form == Form::Tiles { 20 } else { 0 };
                let mut out = vec![(0, 0, 0, 0)];
                for (n, (area, l)) in sheet::graphs(form, labels.len(), w, h - top).into_iter().zip(&labels).enumerate() {
                    let (x, y, aw, ah) = area;
                    match l {
                        Some(l) if form == Form::Tiles && n == 0 => {
                            let [a, b] = head((0, 0, w, 18), l);
                            let (from, room) = (wide(&l.0) + 16, b.0 - 8);
                            out[0] = (from, 0, (room - from).max(0), 18);
                            out.extend([(x, y + top, aw, ah), (a.0, a.1, a.2.min(wide(&l.0) + 4), a.3), b]);
                        }
                        Some(l) => {
                            out.push((x, y + 20, aw, ah - 20));
                            out.extend(head(area, l));
                        }
                        None => out.push((x, y + top, aw, ah)),
                    }
                }
                out
            }
        };
        let block = Placer::new(kids, place, |_| 0);
        let (span, zero) = (small(""), right("0"));
        let parts = i.parts.as_ref().filter(|_| !has.summary).map(|_| {
            let kept: Rc<RefCell<Vec<(f32, Color)>>> = Rc::default();
            let show = kept.clone();
            let bar = Paint::new(-1, 28, move |s, w, h| {
                let p = pal();
                fill(s, p.bg.mix(p.text, 0.06), 0.0, 0.0, w, h);
                let mut x = 0.0;
                for (share, c) in show.borrow().iter() {
                    fill(s, *c, x, 0.0, (w * share).min(w - x), h);
                    x += w * share;
                }
                frame(s, p.line, w, h);
            });
            (small(""), bar, kept)
        });
        let pairs: Vec<(gtk::Label, gtk::Label)> =
            if has.summary { vec![] } else { keys.iter().enumerate().map(|(n, k)| (small(k), label("", if n < has.stats { &["big"] } else { &["small"] }))).collect() };
        let mut kids: Vec<gtk::Widget> = vec![title.clone().upcast(), device.clone().upcast(), block.upcast(), span.clone().upcast(), zero.upcast()];
        kids.extend(parts.iter().flat_map(|(l, b, _)| [l.clone().upcast(), b.clone().upcast::<gtk::Widget>()]));
        kids.extend(pairs.iter().flat_map(|(k, v)| [k.clone().upcast::<gtk::Widget>(), v.clone().upcast()]));
        const SIDE: i32 = 24;
        let side = move |has: Has| if has.summary { 16 } else { SIDE };
        let (t, d, parts_there, view) = (title.clone(), device.clone(), parts.is_some(), self.view.clone());
        let room = move |v: i32| v - 28;
        let of_view = view.clone();
        let column = Placer::new(
            kids,
            move |w, _| {
                let (x, top) = (side(has), if has.summary { 8 } else { 16 });
                let w = w - 2 * x;
                let s = sheet::sheet(w, room(of_view.get()), has);
                // The device takes what it asks for, but nothing from the title.
                let dw = wide(&d).min((w - wide(&t) - 16).max(0));
                let (gx, gy, gw, gh) = s.graph;
                let foot = gy + gh + 2;
                let mut out =
                    vec![(0, 0, w - if dw > 0 { dw + 16 } else { 0 }, 48), (w - dw, 10, dw, 30), (gx, gy, gw, gh), (0, foot, 200.min(w / 2), 18), (w - 100.min(w / 2), foot, 100.min(w / 2), 18)];
                if parts_there {
                    out.extend([(0, s.parts_y, w, 18), (0, s.parts_y + 22, w, 28)]);
                }
                if !has.summary {
                    out.extend(s.stats.iter().flat_map(|&(x, y, w, _)| [(x, y, w, 18), (x, y + 18, w, 30)]));
                    out.extend(s.facts.iter().flat_map(|&(x, y, w, h)| [(x, y, s.key_w, h), (x + s.key_w, y, w - s.key_w, h)]));
                }
                out.iter().map(|a| (a.0 + x, a.1 + top, a.2, a.3)).collect()
            },
            move |w| sheet::sheet(w - 2 * side(has), room(view.get()), has).height + if has.summary { 16 } else { 28 },
        );
        self.right.set_child(Some(&column));
        Shown { kind: i.kind.clone(), has, keys, title, device, graphs, span, parts, values: pairs.into_iter().map(|p| p.1).collect() }
    }

    fn text(&self) -> String {
        let (s, k) = (self.host.snapshot(), self.chosen.borrow().clone());
        items::items(&s, &store::settings(), pal().dark, &k).iter().find(|i| i.kind == k).map(items::text).unwrap_or_default()
    }
}

#[derive(Clone, Copy)]
enum Do {
    Each(bool),
    Kernel,
    Summary,
    /// The one that is chosen, or none of them.
    Hide(bool),
    Every(u64),
    Refresh,
    Copy,
}
impl Page {
    fn act(&self, what: Do) {
        match what {
            Do::Each(on) => store::change(|s| s.each_core = on),
            Do::Kernel => store::change(|s| s.kernel_times = !s.kernel_times),
            Do::Every(ms) => store::change(|s| s.every = ms),
            Do::Hide(false) => store::change(|s| s.hidden_gpus.clear()),
            Do::Hide(true) => {
                let place = self.gpu().map(|g| items::place(&g).to_string());
                store::change(|s| s.hidden_gpus.extend(place));
            }
            Do::Refresh => self.host.refresh(),
            Do::Summary => return self.toggle_summary(),
            Do::Copy => {
                self.root.clipboard().set_text(&self.text());
                return self.host.toast(t!("Скопировано", "Copied", ar: "نُسخ", ja: "コピーしました", pt: "Copiado", zh: "已复制", es: "Copiado", de: "Kopiert", fr: "Copié", tr: "Kopyalandı", tw: "已複製", uk: "Скопійовано", pl: "Skopiowano"));
            }
        }
        self.again();
    }
    /// The card that is chosen.
    fn gpu(&self) -> Option<Gpu> {
        let chosen = self.chosen.borrow();
        self.host.snapshot().gpus.iter().find(|g| !g.npu && *chosen == Kind::Gpu(g.id.clone())).cloned()
    }
    fn menu(self: &Rc<Self>, on: &impl IsA<gtk::Widget>, x: f64, y: f64) {
        let set = store::settings();
        let mut v: Vec<Line<Do>> = vec![];
        if *self.chosen.borrow() == Kind::Cpu {
            v.push(
                Entry::more(
                    t!("Изменить график на", "Change graph to", ar: "تغيير الرسم البياني إلى", ja: "グラフの変更", pt: "Alterar gráfico para", zh: "将图形更改为", es: "Cambiar gráfico a", de: "Diagramm ändern in", fr: "Modifier le graphique en", tr: "Grafiği şuna değiştir", tw: "變更圖表為", uk: "Змінити графік на", pl: "Zmień wykres na"),
                    vec![
                        Entry::new(t!("Общая загрузка", "Overall utilization", ar: "الاستخدام الإجمالي", ja: "全体の使用率", pt: "Utilização geral", zh: "总体利用率", es: "Uso general", de: "Gesamtauslastung", fr: "Utilisation globale", tr: "Genel kullanım", tw: "整體使用率", uk: "Загальне завантаження", pl: "Całkowite użycie"), Do::Each(false)).checked(!set.each_core).into(),
                        Entry::new(t!("Логические процессоры", "Logical processors", ar: "المعالجات المنطقية", ja: "論理プロセッサ", pt: "Processadores lógicos", zh: "逻辑处理器", es: "Procesadores lógicos", de: "Logische Prozessoren", fr: "Processeurs logiques", tr: "Mantıksal işlemciler", tw: "邏輯處理器", uk: "Логічні процесори", pl: "Procesory logiczne"), Do::Each(true)).checked(set.each_core).into(),
                    ],
                )
                .into(),
            );
            v.push(Entry::new(t!("Показать время ядра", "Show kernel times", ar: "إظهار أوقات النواة", ja: "カーネル時間を表示", pt: "Mostrar tempos de kernel", zh: "显示内核时间", es: "Mostrar tiempos de kernel", de: "Kernelzeiten anzeigen", fr: "Afficher les temps du noyau", tr: "Çekirdek sürelerini göster", tw: "顯示核心時間", uk: "Показувати час ядра", pl: "Pokaż czasy jądra"), Do::Kernel).checked(set.kernel_times).into());
            v.push(Line::Line);
        }
        if self.gpu().is_some() {
            v.push(Entry::new(t!("Скрыть этот GPU", "Hide this GPU", ar: "إخفاء هذا GPU", ja: "この GPU を非表示にする", pt: "Ocultar esta GPU", zh: "隐藏此 GPU", cs: "Skrýt toto GPU", es: "Ocultar esta GPU", de: "Diese GPU ausblenden", fr: "Masquer ce GPU", tr: "Bu GPU'yu gizle", tw: "隱藏此 GPU", ko: "이 GPU 숨기기", uk: "Приховати цей GPU", pl: "Ukryj ten GPU"), Do::Hide(true)).sign("eye_off").into());
        }
        if !set.hidden_gpus.is_empty() {
            v.push(Entry::new(t!("Показать скрытые GPU", "Show hidden GPUs", ar: "إظهار وحدات GPU المخفية", ja: "非表示の GPU を表示する", pt: "Mostrar GPUs ocultas", zh: "显示已隐藏的 GPU", cs: "Zobrazit skrytá GPU", es: "Mostrar GPUs ocultas", de: "Ausgeblendete GPUs anzeigen", fr: "Afficher les GPU masqués", tr: "Gizli GPU'ları göster", tw: "顯示已隱藏的 GPU", ko: "숨겨진 GPU 표시", uk: "Показати приховані GPU", pl: "Pokaż ukryte GPU"), Do::Hide(false)).sign("eye").into());
        }
        if self.gpu().is_some() || !set.hidden_gpus.is_empty() {
            v.push(Line::Line);
        }
        v.push(Entry::new(t!("Сводка графиков", "Graph summary view", ar: "عرض ملخص الرسم البياني", ja: "グラフ概要ビュー", pt: "Exibição de resumo do gráfico", zh: "图表摘要视图", es: "Vista de resumen de gráficos", de: "Diagrammzusammenfassung", fr: "Vue résumée du graphique", tr: "Grafik özeti görünümü", tw: "圖表摘要檢視", uk: "Зведений перегляд графіків", pl: "Podsumowanie wykresów"), Do::Summary).checked(self.summary.get()).into());
        v.push(Entry::new(t!("Обновить сейчас", "Refresh now", ar: "التحديث الآن", ja: "今すぐ更新", pt: "Atualizar agora", zh: "立即刷新", es: "Actualizar ahora", de: "Jetzt aktualisieren", fr: "Actualiser maintenant", tr: "Şimdi yenile", tw: "立即重新整理", uk: "Оновити зараз", pl: "Odśwież teraz"), Do::Refresh).sign("arrow_clockwise").keys("F5").into());
        let speeds = super::settings::speeds().map(|(name, ms)| Entry::new(name, Do::Every(ms)).checked(set.every == ms).into());
        v.push(Entry::more(t!("Частота обновления", "Update speed", ar: "سرعة التحديث", ja: "更新頻度", pt: "Velocidade de atualização", zh: "更新速度", es: "Velocidad de actualización", de: "Aktualisierungsgeschwindigkeit", fr: "Vitesse de mise à jour", tr: "Güncelleme hızı", tw: "更新速度", uk: "Частота оновлення", pl: "Szybkość aktualizacji"), speeds.into()).into());
        v.push(Line::Line);
        v.push(
            Entry::new(
                t!("Копирование", "Copy", ar: "نسخ", ja: "コピー", pt: "Copiar", zh: "复制", es: "Copia", de: "Kopieren", fr: "Copie", tr: "Kopyala", tw: "複製", uk: "Копіювання", pl: "Kopiuj"),
                Do::Copy,
            )
            .sign("copy")
            .keys("Ctrl+C")
            .into(),
        );
        let me = Rc::downgrade(self);
        menu::show(on, x, y, v, move |c| me.upgrade().iter().for_each(|p| p.act(c)));
    }

    fn listen(self: &Rc<Self>) {
        let click = gtk::GestureClick::new();
        let me = Rc::downgrade(self);
        click.connect_pressed(move |_, n, _, _| {
            if n == 2 {
                me.upgrade().iter().for_each(|p| p.toggle_summary());
            }
        });
        self.right.add_controller(click);
        let click = gtk::GestureClick::builder().button(gdk::BUTTON_SECONDARY).build();
        let me = Rc::downgrade(self);
        click.connect_pressed(move |_, _, x, y| {
            if let Some(p) = me.upgrade() {
                // A device that is clicked is the one that is meant.
                let hit = p.rows.borrow().iter().find(|r| r.button.compute_bounds(&p.root).is_some_and(|b| b.contains_point(&gtk::graphene::Point::new(x as f32, y as f32)))).map(|r| r.kind.clone());
                hit.into_iter().for_each(|k| p.choose(k));
                p.menu(&p.root, x, y);
            }
        });
        self.root.add_controller(click);
        let keys = gtk::ShortcutController::new();
        keys.set_scope(gtk::ShortcutScope::Global);
        let me = Rc::downgrade(self);
        let copy = gtk::CallbackAction::new(move |_, _| {
            let Some(p) = me.upgrade().filter(|p| p.root.is_mapped()) else { return glib::Propagation::Proceed };
            p.act(Do::Copy);
            glib::Propagation::Stop
        });
        keys.add_shortcut(gtk::Shortcut::new(gtk::ShortcutTrigger::parse_string("<Control>c"), Some(copy)));
        self.root.add_controller(keys);
    }
    fn listen_rows(&self) {
        let all: Vec<(Kind, gtk::glib::WeakRef<gtk::Button>)> = self.rows.borrow().iter().map(|r| (r.kind.clone(), r.button.downgrade())).collect();
        for (n, r) in self.rows.borrow().iter().enumerate() {
            let (me, k) = (self.me.clone(), r.kind.clone());
            r.button.connect_clicked(move |_| me.upgrade().iter().for_each(|p| p.choose(k.clone())));
            let keys = gtk::EventControllerKey::new();
            let (me, all) = (self.me.clone(), all.clone());
            keys.connect_key_pressed(move |_, key, _, _| {
                let to = match key {
                    gdk::Key::Up => n.checked_sub(1),
                    gdk::Key::Down => Some(n + 1),
                    gdk::Key::Home => Some(0),
                    gdk::Key::End => Some(all.len() - 1),
                    _ => return glib::Propagation::Proceed,
                };
                if let (Some((k, b)), Some(p)) = (to.and_then(|i| all.get(i)), me.upgrade()) {
                    p.choose(k.clone());
                    b.upgrade().iter().for_each(|b| _ = b.grab_focus());
                }
                glib::Propagation::Stop
            });
            r.button.add_controller(keys);
        }
    }
}
