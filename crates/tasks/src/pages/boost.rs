//! The page Boost: power profiles, the profiles Game and Work, what slows the computer down, programs that can be closed,
//! files kept in memory, and how long the last start took. All of it can be taken back.
use super::cards::{self, Group, Words};
use super::hints::{self, Closable, Grade, Hint};
use super::paint::{fill, rect, Paint};
use super::profiles::{Lists, Profiles};
use super::Body;
use crate::app::Host;
use crate::data::Snapshot;
use crate::model::Page as Go;
use crate::store;
use crate::sys::{self, boot, power, process};
use smooth_kit::fmt::{number, size};
use smooth_kit::gtk::{self, glib, prelude::*};
use smooth_kit::theme::{self, rgb, Color};
use smooth_kit::{dialog, icon, pal, t, task, tf};
use std::cell::{Cell, RefCell};
use std::path::Path;
use std::rc::{Rc, Weak};

/// What is known about the power of this computer.
#[derive(Clone, Debug, Default, PartialEq)]
struct Power {
    all: Vec<String>,
    now: Option<String>,
    held: Option<String>,
}
/// The name of a profile, and what it does.
fn profile(id: &str) -> (String, &'static str) {
    match id {
        "power-saver" => (
            t!("Экономия", "Power saver", de: "Energiesparen", es: "Ahorro", fr: "Économie", pl: "Oszczędny", ja: "省電力", zh: "节能").into(),
            t!("Тише и холоднее, но медленнее", "Quiet and cool, but slower", de: "Leise und kühl, aber langsamer", es: "Silencioso y fresco, pero más lento", fr: "Silencieux et frais, mais plus lent", pl: "Cicho i chłodno, ale wolniej", ja: "静かで発熱も少ない代わりに遅くなります", zh: "安静凉爽，但较慢"),
        ),
        "balanced" => (
            t!("Баланс", "Balanced", de: "Ausgewogen", es: "Equilibrado", fr: "Équilibré", pl: "Zrównoważony", ja: "バランス", zh: "平衡").into(),
            t!("Быстро, когда есть работа, и экономно в остальное время", "Fast when there is work, and sparing otherwise", de: "Schnell, wenn es Arbeit gibt, sonst sparsam", es: "Rápido cuando hay trabajo y ahorrador el resto del tiempo", fr: "Rapide quand il y a du travail, économe sinon", pl: "Szybko, gdy jest praca, a poza tym oszczędnie", ja: "必要なときは速く、それ以外は控えめに動きます", zh: "有任务时快速，其余时间省电"),
        ),
        "performance" => (
            t!("Скорость", "Performance", de: "Leistung", es: "Rendimiento", fr: "Performances", pl: "Wydajność", ja: "パフォーマンス", zh: "性能").into(),
            t!("Всегда быстро: больше шума, тепла и расхода", "Always fast: more noise, heat and power", de: "Immer schnell: mehr Lärm, Wärme und Strom", es: "Siempre rápido: más ruido, calor y consumo", fr: "Toujours rapide : plus de bruit, de chaleur et d’énergie", pl: "Zawsze szybko: więcej hałasu, ciepła i prądu", ja: "常に高速です。音、熱、電力は増えます", zh: "始终快速：噪音、热量和耗电更多"),
        ),
        other => (other.replace('-', " "), ""),
    }
}
fn held(why: &str) -> String {
    match why {
        "lap-detected" => t!("Сейчас медленнее: компьютер на коленях", "Slower now: the computer is on a lap", de: "Jetzt langsamer: der Computer steht auf dem Schoß", es: "Ahora más lento: el equipo está sobre las piernas", fr: "Ralenti : l’ordinateur est sur les genoux", pl: "Teraz wolniej: komputer leży na kolanach", ja: "膝の上にあるため速度を抑えています", zh: "当前较慢：电脑放在腿上").into(),
        "high-operating-temperature" => t!("Сейчас медленнее: слишком горячо", "Slower now: it is too hot", de: "Jetzt langsamer: es ist zu heiß", es: "Ahora más lento: está demasiado caliente", fr: "Ralenti : il fait trop chaud", pl: "Teraz wolniej: jest za gorąco", ja: "高温のため速度を抑えています", zh: "当前较慢：温度过高").into(),
        other => tf!("Сейчас медленнее: {}", "Slower now: {}", de: "Jetzt langsamer: {}", es: "Ahora más lento: {}", fr: "Ralenti : {}", pl: "Teraz wolniej: {}", ja: "速度を抑えています: {}", zh: "当前较慢：{}", other.replace('-', " ")),
    }
}

/// An app that was closed here. It can be opened again from its row.
struct Closed {
    app: Closable,
    at: u64,
    gone: bool,
}
/// How many readings an app may take to close.
const PATIENCE: u64 = 15;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Runs,
    Closing,
    Gone,
}
/// What is in the rows: what runs, and what was closed here. Gives back those that did not want to go.
fn steps(closed: &mut Vec<Closed>, runs: Vec<Closable>, number: u64) -> (Vec<(Closable, Step)>, Vec<String>) {
    let mut stayed = vec![];
    closed.retain_mut(|c| {
        if !runs.iter().any(|r| r.app == c.app.app) {
            c.gone = true;
            return true;
        }
        let late = number.saturating_sub(c.at) > PATIENCE;
        if !c.gone && late {
            stayed.push(c.app.name.clone());
        }
        // Gone once and here again: somebody has opened it.
        !c.gone && !late
    });
    let gone = closed.iter().filter(|c| c.gone).map(|c| (c.app.clone(), Step::Gone)).collect::<Vec<_>>();
    let all = runs.into_iter().map(|r| (closed.iter().any(|c| c.app.app == r.app), r)).map(|(c, r)| (r, if c { Step::Closing } else { Step::Runs }));
    (all.chain(gone).collect(), stayed)
}
fn desktop_file(app: &str) -> Option<std::path::PathBuf> {
    glib::KeyFile::new().load_from_data_dirs(Path::new("applications").join(format!("{app}.desktop")), glib::KeyFileFlags::NONE).ok()
}
/// Whether `open` has something to open.
pub(super) fn installed(app: &str) -> bool {
    desktop_file(app).is_some() || glib::find_program_in_path(app).is_some()
}
/// Opens an app by the name of its desktop file.
pub(super) fn open(app: &str) -> sys::Result<()> {
    let Some(path) = desktop_file(app) else {
        return process::run(&glib::shell_quote(app).to_string_lossy(), false);
    };
    process::run(&format!("gio launch {}", glib::shell_quote(path).to_string_lossy()), false)
}

struct HintRow {
    words: Words,
    sign: gtk::Label,
    pid: Rc<Cell<Option<u32>>>,
    button: gtk::Button,
}
struct AppRow {
    app: String,
    step: Step,
    words: Words,
}
struct Page {
    me: Weak<Page>,
    host: Rc<dyn Host>,
    root: gtk::ScrolledWindow,
    power: Group,
    power_words: Words,
    segments: gtk::Box,
    profiles: RefCell<Power>,
    modes: Rc<Profiles>,
    slow: Group,
    shown: RefCell<Vec<(Hint, u64)>>,
    hints: RefCell<Vec<HintRow>>,
    apps: Group,
    rows: RefCell<Vec<AppRow>>,
    closed: RefCell<Vec<Closed>>,
    memory: Words,
    clear: gtk::Button,
    start: Group,
    asked: Cell<bool>,
}
impl Body for Page {
    fn widget(&self) -> gtk::Widget {
        self.root.clone().upcast()
    }
    fn update(&self, s: &Snapshot) {
        self.show_hints(s);
        self.show_apps(s);
        self.show_memory(s);
    }
}

const SIGN: i32 = 20;
fn secs(s: f32) -> String {
    tf!("{} с", "{} s", ja: "{} 秒", zh: "{} 秒", tw: "{} 秒", number(s.into(), 1))
}

pub fn new(host: Rc<dyn Host>) -> Rc<dyn Body> {
    with(host, Lists::usual())
}
/// `lists`: what the profiles Game and Work close.
pub fn with(host: Rc<dyn Host>, lists: Lists) -> Rc<dyn Body> {
    cards::add_css();
    let page = Rc::new_cyclic(|me: &Weak<Page>| {
        let segments = gtk::Box::builder().accessible_role(gtk::AccessibleRole::RadioGroup).build();
        segments.add_css_class("segments");
        let power_name =
            t!("Профиль питания", "Power profile", de: "Energieprofil", es: "Perfil de energía", fr: "Profil d’alimentation", pl: "Profil zasilania", ja: "電源プロファイル", zh: "电源配置文件");
        let power_words = Words::new(power_name, " ").sign(&icon::label("top_speed", SIGN)).end(&segments);
        let power = Group::new(t!("Питание", "Power", de: "Energie", es: "Energía", fr: "Alimentation", pl: "Zasilanie", ja: "電源", zh: "电源"));
        power.add(&power_words.all);
        // It comes when it is known whether there are any.
        power.all.set_visible(false);

        let clear = {
            let me = me.clone();
            cards::button(t!("Очистить", "Clear", de: "Leeren", es: "Vaciar", fr: "Vider", pl: "Wyczyść", ja: "消去", zh: "清除"), move |_| {
                me.upgrade().iter().for_each(|p| p.drop_caches())
            })
        };
        let memory = Words::new(t!("Очистить кэш памяти сейчас", "Clear memory cache now", ar: "مسح مخزن الذاكرة المؤقت الآن", ja: "メモリ キャッシュを今すぐクリア", pt: "Limpar o cache de memória agora", zh: "立即清理内存缓存", es: "Vaciar la caché de memoria ahora", de: "Arbeitsspeicher-Cache jetzt leeren", fr: "Vider le cache mémoire maintenant", tr: "Bellek önbelleğini şimdi temizle", tw: "立即清除記憶體快取", uk: "Очистити кеш пам'яті зараз", pl: "Wyczyść pamięć podręczną RAM teraz"), " ").sign(&icon::label("ram", SIGN)).end(&clear);
        let files = Group::new(
            t!("Файлы в памяти", "Files kept in memory", de: "Dateien im Speicher", es: "Archivos en la memoria", fr: "Fichiers gardés en mémoire", pl: "Pliki w pamięci", ja: "メモリ内のファイル", zh: "内存中的文件"),
        );
        files.add(&memory.all);

        let slow = Group::new(
            t!("Что тормозит", "What's slow", ar: "ما البطيء", ja: "遅い原因", pt: "O que está lento", zh: "什么在变慢", es: "Qué va lento", de: "Was bremst", fr: "Ce qui ralentit", tr: "Ne yavaşlatıyor?", tw: "變慢原因", uk: "Що гальмує", pl: "Co spowalnia"),
        );
        let apps = Group::new(
            t!("Можно закрыть", "Programs you can close", de: "Das lässt sich schließen", es: "Programas que puedes cerrar", fr: "Programmes que vous pouvez fermer", pl: "Programy, które można zamknąć", ja: "閉じてもよいプログラム", zh: "可以关闭的程序"),
        );
        let start = Group::new(
            t!("Последний запуск", "The last start", de: "Der letzte Start", es: "El último arranque", fr: "Le dernier démarrage", pl: "Ostatnie uruchomienie", ja: "前回の起動", zh: "上次启动"),
        );
        let modes = Profiles::new(host.clone(), lists);
        let root = cards::page(&[&power, &modes.group, &slow, &apps, &files, &start]);
        Page {
            me: me.clone(),
            host,
            root,
            power,
            power_words,
            segments,
            profiles: RefCell::default(),
            modes,
            slow,
            shown: RefCell::default(),
            hints: RefCell::default(),
            apps,
            rows: RefCell::default(),
            closed: RefCell::default(),
            memory,
            clear,
            start,
            asked: Cell::new(false),
        }
    });
    page.update(&page.host.snapshot());
    let me = Rc::downgrade(&page);
    page.root.connect_map(move |_| {
        if let Some(p) = me.upgrade() {
            p.modes.look();
            p.look_at_power();
            p.look_at_start();
        }
    });
    page
}

impl Page {
    /// Somebody may have changed it in the meantime: the top bar has them too.
    fn look_at_power(&self) {
        let me = self.me.clone();
        task::spawn(async move {
            let now = task::background(|| Power { all: power::profiles(), now: power::profile(), held: power::held_back() }).await.unwrap_or_default();
            me.upgrade().iter().for_each(|p| p.show_power(now.clone()));
        });
    }
    fn show_power(&self, now: Power) {
        if self.profiles.borrow().all != now.all {
            while let Some(c) = self.segments.first_child() {
                self.segments.remove(&c);
            }
            for id in &now.all {
                let b = gtk::Button::builder().label(profile(id).0).accessible_role(gtk::AccessibleRole::Radio).build();
                let (me, id) = (self.me.clone(), id.clone());
                b.connect_clicked(move |_| me.upgrade().iter().for_each(|p| p.set_power(&id)));
                self.segments.append(&b);
            }
        }
        let mut child = self.segments.first_child();
        for id in &now.all {
            let Some(b) = child else { break };
            let on = now.now.as_ref() == Some(id);
            if on {
                b.add_css_class("chosen")
            } else {
                b.remove_css_class("chosen")
            }
            b.update_state(&[gtk::accessible::State::Checked(if on { gtk::AccessibleTristate::True } else { gtk::AccessibleTristate::False })]);
            child = b.next_sibling();
        }
        let what = match (&now.held, &now.now) {
            (Some(why), _) => held(why),
            (None, Some(id)) => profile(id).1.into(),
            _ => String::new(),
        };
        self.power_words.say(&self.power_words.title.text(), &what);
        self.power.all.set_visible(!now.all.is_empty());
        self.profiles.replace(now);
    }
    fn set_power(&self, id: &str) {
        let mut next = self.profiles.borrow().clone();
        if next.now.as_deref() == Some(id) {
            return;
        }
        // Shown at once; what it really is comes after.
        next.now = Some(id.into());
        self.show_power(next);
        let (me, id) = (self.me.clone(), id.to_string());
        task::spawn(async move {
            let done = task::background(move || power::set_profile(&id)).await;
            let Some(p) = me.upgrade() else { return };
            if let Ok(Err(e)) = done {
                p.host.toast(&e.text);
            }
            p.look_at_power();
        });
    }

    fn show_hints(&self, s: &Snapshot) {
        let saver = self.profiles.borrow().now.as_deref() == Some("power-saver");
        let mut shown = self.shown.borrow_mut();
        hints::steady(&mut shown, hints::hints(s, saver), s.number);
        let mut rows = self.hints.borrow_mut();
        while rows.len() < shown.len() {
            let (sign, pid) = (icon::label("info", SIGN), Rc::new(Cell::new(None)));
            let (me, of) = (self.me.clone(), pid.clone());
            let button = cards::button(
                t!("Подробности", "Details", ar: "التفاصيل", ja: "詳細", pt: "Detalhes", zh: "详细信息", es: "Detalles", fr: "Détails", tr: "Ayrıntılar", tw: "詳細資料", uk: "Подробиці", de: "Details", pl: "Szczegóły"),
                move |_| {
                    if let (Some(p), Some(pid)) = (me.upgrade(), of.get()) {
                        p.host.show_process(pid);
                    }
                },
            );
            let words = Words::new("", "").sign(&sign).end(&button);
            self.slow.add(&words.all);
            rows.push(HintRow { words, sign, pid, button });
        }
        for (i, r) in rows.iter().enumerate() {
            let hint = shown.get(i).map(|s| &s.0);
            r.words.all.set_visible(hint.is_some());
            let Some(h) = hint else { continue };
            let (name, class) = match h.grade {
                Grade::Good => ("checkmark_circle", "good"),
                Grade::Note => ("info", "warn"),
                Grade::Bad => ("warning", "bad"),
            };
            if !r.sign.has_css_class(class) {
                ["good", "warn", "bad"].iter().for_each(|c| r.sign.remove_css_class(c));
                r.sign.add_css_class(class);
                icon::set(&r.sign, name, SIGN);
            }
            r.words.say(&h.title, &h.text);
            r.pid.set(h.pid);
            r.button.set_visible(h.pid.is_some());
        }
    }

    fn show_apps(&self, s: &Snapshot) {
        // Of this user: nobody else's programs are ours to close.
        let me = unsafe { libc::getuid() };
        let (now, stayed) = steps(&mut self.closed.borrow_mut(), hints::closable(s, me, &hints::IDLE), s.number);
        for name in stayed {
            self.host.toast(&tf!("«{}» не закрылся", "{} did not close", de: "{} hat sich nicht geschlossen", es: "{} no se ha cerrado", fr: "{} ne s’est pas fermé", pl: "{} się nie zamknął", ja: "{} は閉じませんでした", zh: "{} 没有关闭", name));
        }
        if !self.rows.borrow().iter().map(|r| (r.app.as_str(), r.step)).eq(now.iter().map(|(a, s)| (a.app.as_str(), *s))) {
            while let Some(c) = self.apps.list.first_child() {
                self.apps.list.remove(&c);
            }
            self.rows.replace(now.iter().map(|(a, step)| self.app_row(a, *step)).collect());
        }
        for (r, (a, step)) in self.rows.borrow().iter().zip(&now) {
            let text = match step {
                Step::Runs => format!(
                    "{} · {}, {}",
                    a.what.text(),
                    size(a.mem),
                    tf!("процессор {}%", "{}% of the processor", de: "{} % des Prozessors", es: "{} % del procesador", fr: "{} % du processeur", pl: "{}% procesora", ja: "プロセッサ {}%", zh: "处理器 {}%", number(a.cpu.into(), 1))
                ),
                Step::Closing => t!("Закрывается…", "Closing…", de: "Wird geschlossen …", es: "Cerrando…", fr: "Fermeture…", pl: "Zamykanie…", ja: "閉じています…", zh: "正在关闭…").into(),
                Step::Gone => {
                    tf!("Закрыто. Освободилось {}", "Closed. It gave back {}", de: "Geschlossen. {} sind wieder frei", es: "Cerrado. Ha liberado {}", fr: "Fermé. {} libérés", pl: "Zamknięto. Zwolniło się {}", ja: "閉じました。{} が空きました", zh: "已关闭，释放了 {}", size(a.mem))
                }
            };
            r.words.say(&a.name, &text);
        }
        self.apps.all.set_visible(!now.is_empty());
    }
    fn app_row(&self, a: &Closable, step: Step) -> AppRow {
        let (me, app) = (self.me.clone(), a.clone());
        let b = if step == Step::Gone {
            cards::button(
                t!("Открыть снова", "Open again", de: "Wieder öffnen", es: "Abrir de nuevo", fr: "Rouvrir", pl: "Otwórz ponownie", ja: "もう一度開く", zh: "重新打开"),
                move |_| me.upgrade().iter().for_each(|p| p.open(&app)),
            )
        } else {
            cards::button(t!("Закрыть", "Close", de: "Schließen", es: "Cerrar", fr: "Fermer", pl: "Zamknij", ja: "閉じる", zh: "关闭"), move |_| {
                me.upgrade().iter().for_each(|p| p.close(app.clone()))
            })
        };
        b.set_sensitive(step != Step::Closing);
        let words = Words::new(&a.name, " ").sign(&cards::picture(a.icon.as_deref(), 24)).end(&b);
        self.apps.add(&words.all);
        AppRow { app: a.app.clone(), step, words }
    }
    fn close(&self, app: Closable) {
        let me = self.me.clone();
        let (win, host) = (self.host.window(), self.host.clone());
        task::spawn(async move {
            if store::settings().ask_before_end {
                let title = tf!("Закрыть «{}»?", "Close {}?", de: "{} schließen?", es: "¿Cerrar {}?", fr: "Fermer {} ?", pl: "Zamknąć {}?", ja: "{} を閉じますか?", zh: "关闭 {}？", app.name);
                let text = tf!("{}. Открыть его снова можно здесь же.", "{}. You can open it again right here.", de: "{}. Du kannst es hier wieder öffnen.", es: "{}. Puedes abrirlo de nuevo aquí mismo.", fr: "{}. Vous pourrez le rouvrir ici même.", pl: "{}. Możesz go tu ponownie otworzyć.", ja: "{}。ここからもう一度開けます。", zh: "{}。可以在这里重新打开。", app.what.text());
                let close = t!("Закрыть", "Close", de: "Schließen", es: "Cerrar", fr: "Fermer", pl: "Zamknij", ja: "閉じる", zh: "关闭");
                if dialog::ask(&win, &title, &text, &[(t!("Отмена", "Cancel", ar: "إلغاء", ja: "キャンセル", pt: "Cancelar", zh: "取消", es: "Cancelar", de: "Abbrechen", fr: "Annuler", tr: "İptal", tw: "取消", uk: "Скасувати", pl: "Anuluj"), dialog::Kind::Plain), (close, dialog::Kind::Primary)]).await != Some(1) {
                    return;
                }
            }
            let pids = app.pids.clone();
            let done = task::background(move || pids.iter().map(|(pid, at)| process::signal(*pid, *at, process::Signal::End, false)).collect::<Vec<_>>()).await.unwrap_or_default();
            // One that has gone together with another one is no failure.
            if !done.iter().any(|r| r.is_ok()) {
                done.iter().filter_map(|r| r.as_ref().err()).take(1).for_each(|e| host.toast(&e.text));
                return;
            }
            if let Some(p) = me.upgrade() {
                let s = p.host.snapshot();
                p.closed.borrow_mut().push(Closed { app, at: s.number, gone: false });
                p.show_apps(&s);
            }
        });
    }
    fn open(&self, app: &Closable) {
        let (host, id) = (self.host.clone(), app.app.clone());
        task::spawn(async move {
            if let Ok(Err(e)) = task::background(move || open(&id)).await {
                host.toast(&e.text);
            }
        });
    }

    fn show_memory(&self, s: &Snapshot) {
        let m = &s.mem;
        let kept = (m.cached + m.buffers).saturating_sub(m.shared + m.dirty);
        let text = tf!(
            "{} заняты файлами, которые уже читались: так они открываются сразу. Программы получают эту память, как только она им нужна. Очистка редко помогает, и файлы потом читаются заново.",
            "{} hold files that were read before, so that they open at once. Programs get this memory as soon as they need it. To clear it seldom helps, and files have to be read anew.",
            de: "{} halten schon gelesene Dateien, damit sie sofort aufgehen. Programme bekommen diesen Speicher, sobald sie ihn brauchen. Leeren hilft selten, und Dateien müssen neu gelesen werden.",
            es: "{} guardan archivos ya leídos para abrirlos al instante. Los programas reciben esta memoria en cuanto la necesitan. Vaciarla rara vez ayuda, y los archivos se leen de nuevo.",
            fr: "{} gardent des fichiers déjà lus pour les ouvrir aussitôt. Les programmes reçoivent cette mémoire dès qu’ils en ont besoin. La vider aide rarement, et les fichiers sont relus.",
            pl: "{} zajmują pliki już odczytane, dzięki czemu otwierają się od razu. Programy dostają tę pamięć, gdy jej potrzebują. Czyszczenie rzadko pomaga, a pliki trzeba czytać od nowa.",
            ja: "{} は一度読んだファイルを保持し、すぐ開けるようにしています。プログラムが必要とすればすぐに渡されます。消去が役立つことはまれで、ファイルは読み直しになります。",
            zh: "{} 保存着读取过的文件，以便立即打开。程序需要时会马上得到这些内存。清除很少有帮助，之后文件要重新读取。",
            size(kept)
        );
        self.memory.say(&self.memory.title.text(), &text);
    }
    fn drop_caches(&self) {
        let (me, host) = (self.me.clone(), self.host.clone());
        self.clear.set_sensitive(false);
        task::spawn(async move {
            match task::background(power::drop_caches).await {
                Ok(Ok(n)) => host.toast(&tf!("освобождено {}", "{} freed", ar: "تم تحرير {}", ja: "{} 解放", pt: "{} liberados", zh: "已释放 {}", es: "{} liberados", de: "{} freigegeben", fr: "{} libérés", tr: "{} boşaltıldı", tw: "已釋放 {}", uk: "звільнено {}", pl: "zwolniono {}", size(n))),
                Ok(Err(e)) => host.toast(&e.text),
                Err(_) => {}
            }
            me.upgrade().iter().for_each(|p| p.clear.set_sensitive(true));
        });
    }

    /// Once: there is only one last start.
    fn look_at_start(&self) {
        if self.asked.replace(true) {
            return;
        }
        let me = self.me.clone();
        task::spawn(async move {
            let b = task::background(boot::last).await.ok().flatten();
            me.upgrade().iter().for_each(|p| p.show_start(b.clone()));
        });
    }
    fn show_start(&self, b: Option<boot::Boot>) {
        let Some(b) = b else {
            self.start.add(&Words::new(t!("Ещё не известно", "Not known yet", de: "Noch nicht bekannt", es: "Aún no se sabe", fr: "Pas encore connu", pl: "Jeszcze nie wiadomo", ja: "まだ分かりません", zh: "尚不清楚"), t!("Компьютер ещё запускается, или система не ведёт счёт времени", "The computer is still starting, or the system does not keep the times", de: "Der Computer startet noch, oder das System hält die Zeiten nicht fest", es: "El equipo aún está arrancando o el sistema no guarda los tiempos", fr: "L’ordinateur démarre encore, ou le système ne garde pas les temps", pl: "Komputer jeszcze się uruchamia albo system nie zapisuje czasów", ja: "まだ起動中か、システムが時間を記録していません", zh: "电脑仍在启动，或系统没有记录时间")).sign(&icon::label("timer", SIGN)).all);
            self.start.all.set_visible(true);
            return;
        };
        let loader = b.parts.iter().find(|p| p.0 == boot_loader()).map_or(0.0, |p| p.1);
        let text = if loader >= 8.0 {
            tf!("Загрузчик ждал {}: он показывает меню или ищет другие системы. Если сократить ожидание в его настройках, запуск станет быстрее.", "The boot loader took {}: it shows a menu or looks for other systems. A shorter wait in its settings makes the start faster.", de: "Der Bootloader brauchte {}: er zeigt ein Menü oder sucht andere Systeme. Eine kürzere Wartezeit in seinen Einstellungen beschleunigt den Start.", es: "El cargador tardó {}: muestra un menú o busca otros sistemas. Una espera más corta en sus ajustes acelera el arranque.", fr: "Le chargeur a pris {} : il affiche un menu ou cherche d’autres systèmes. Une attente plus courte dans ses réglages accélère le démarrage.", pl: "Program rozruchowy zajął {}: pokazuje menu lub szuka innych systemów. Krótsze oczekiwanie w jego ustawieniach przyspieszy start.", ja: "ブートローダーに {} かかりました。メニューの表示やほかのシステムの検索によるものです。設定で待ち時間を短くすると起動が速くなります。", zh: "引导程序用了 {}：它在显示菜单或查找其他系统。在其设置中缩短等待时间可加快启动。", secs(loader))
        } else {
            t!("От включения до рабочего стола", "From the power button to the desktop", de: "Vom Einschalten bis zum Desktop", es: "Desde el encendido hasta el escritorio", fr: "De l’allumage au bureau", pl: "Od włączenia do pulpitu", ja: "電源を入れてからデスクトップまで", zh: "从开机到桌面").into()
        };
        let words = Words::new(&secs(b.all), &text).sign(&icon::label("timer", SIGN));
        words.title.add_css_class("heading");
        let all = gtk::Box::new(gtk::Orientation::Vertical, 10);
        all.append(&words.all);
        let parts: Vec<(f32, Color)> = b.parts.iter().map(|p| (p.1 / b.all.max(0.001), part_color(p.0))).collect();
        let bar = Paint::new(-1, 12, move |s, w, h| {
            // The corners are round, and a thin gap keeps the parts apart.
            s.push_rounded_clip(&gtk::gsk::RoundedRect::from_rect(rect(0.0, 0.0, w, h), 4.0));
            let mut x = 0.0;
            for (share, c) in &parts {
                fill(s, *c, x, 0.0, (w * share - 1.0).max(1.0), h);
                x += w * share;
            }
            s.pop();
        });
        all.append(&bar);
        let legend = gtk::Label::builder().xalign(0.0).wrap(true).build();
        legend.add_css_class("small");
        let names = b.parts.clone();
        let write = move |l: &gtk::Label| {
            let dim = pal().dim.hex();
            l.set_markup(
                &names
                    .iter()
                    .map(|(n, s)| {
                        format!(
                            "<span color=\"{}\">■</span>\u{a0}<span color=\"{dim}\">{}</span>\u{a0}{}",
                            part_color(n).hex(),
                            glib::markup_escape_text(n).replace(' ', "\u{a0}"),
                            secs(*s).replace(' ', "\u{a0}")
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("    "),
            );
        };
        write(&legend);
        let l = legend.downgrade();
        theme::on_change(move |_| l.upgrade().iter().for_each(&write));
        all.append(&legend);
        self.start.add(&all);

        if let Some(text) = before(&b.starts) {
            self.start.add(&Words::new(t!("Прежние запуски", "Starts before it", de: "Frühere Starts", es: "Arranques anteriores", fr: "Démarrages précédents", pl: "Wcześniejsze uruchomienia", ja: "以前の起動", zh: "之前的启动"), &text).sign(&icon::label("history", SIGN)).all);
        }
        if !b.slowest.is_empty() {
            let all = gtk::Box::new(gtk::Orientation::Vertical, 6);
            let services = Words::new(t!("Дольше всего запускались", "These services took longest", de: "Diese Dienste brauchten am längsten", es: "Los servicios que más tardaron", fr: "Les services les plus longs", pl: "Te usługi uruchamiały się najdłużej", ja: "時間がかかったサービス", zh: "启动最慢的服务"), t!("Многие идут одновременно, поэтому их время не складывается", "Many run at the same time, so their times do not add up", de: "Viele laufen gleichzeitig, ihre Zeiten lassen sich nicht addieren", es: "Muchos van a la vez, así que sus tiempos no se suman", fr: "Beaucoup tournent en même temps : leurs durées ne s’additionnent pas", pl: "Wiele działa jednocześnie, więc ich czasy się nie sumują", ja: "多くは同時に動くため、時間の合計にはなりません", zh: "许多服务同时运行，因此时间不能相加")).sign(&icon::label("settings_cog_multiple", SIGN)).end(&self.goes(t!("Службы", "Services", ar: "الخدمات", ja: "サービス", pt: "Serviços", zh: "服务", es: "Servicios", de: "Dienste", tr: "Hizmetler", tw: "服務", uk: "Служби", pl: "Usługi"), Go::Services));
            all.append(&services.all);
            let grid = gtk::Grid::builder().column_spacing(14).row_spacing(5).margin_start(SIGN + 14).build();
            let most = b.slowest[0].1.max(0.001);
            for (i, (name, took)) in b.slowest.iter().take(5).enumerate() {
                let share = took / most;
                let small = |text: &str, x: f32| {
                    let l = gtk::Label::builder().label(text).xalign(x).ellipsize(gtk::pango::EllipsizeMode::End).build();
                    l.add_css_class("small");
                    l
                };
                let name = name.strip_suffix(".service").unwrap_or(name);
                let bar = Paint::new(140, 6, move |s, w, h| {
                    let p = pal();
                    fill(s, p.bg.mix(p.text, 0.12), 0.0, 0.0, w, h);
                    fill(s, p.accent, 0.0, 0.0, (w * share).max(2.0), h);
                });
                bar.set_valign(gtk::Align::Center);
                let why = small(reason(name), 0.0);
                why.add_css_class("dim");
                why.set_hexpand(true);
                [small(name, 0.0).upcast::<gtk::Widget>(), bar.upcast(), small(&secs(*took), 1.0).upcast(), why.upcast()]
                    .iter()
                    .enumerate()
                    .for_each(|(x, w)| grid.attach(w, x as i32, i as i32, 1, 1));
            }
            all.append(&grid);
            self.start.add(&all);
        }
        let own = Words::new(t!("Программы, которые запускаются сами", "Programs that start by themselves", de: "Programme, die von selbst starten", es: "Programas que se inician solos", fr: "Programmes qui démarrent seuls", pl: "Programy, które uruchamiają się same", ja: "自動的に起動するプログラム", zh: "自动启动的程序"), t!("Чем их меньше, тем быстрее готов рабочий стол", "The fewer there are, the sooner the desktop is ready", de: "Je weniger es sind, desto eher ist der Desktop bereit", es: "Cuantos menos haya, antes estará listo el escritorio", fr: "Moins il y en a, plus vite le bureau est prêt", pl: "Im mniej, tym szybciej gotowy jest pulpit", ja: "少ないほどデスクトップが早く使えるようになります", zh: "越少，桌面就绪越快")).sign(&icon::label("rocket", SIGN)).end(&self.goes(t!("Автозагрузка", "Startup", ar: "بدء التشغيل", ja: "スタートアップ", pt: "Inicialização", zh: "启动项", es: "Inicio", de: "Autostart", fr: "Démarrage", tr: "Başlangıç", tw: "開機啟動", uk: "Автозавантаження", pl: "Autostart"), Go::Startup));
        self.start.add(&own.all);
    }
    fn goes(&self, name: &str, to: Go) -> gtk::Button {
        let host = self.host.clone();
        cards::button(name, move |_| host.go(to))
    }
}
/// The first is the last start itself.
fn before(starts: &[f32]) -> Option<String> {
    let (now, rest) = starts.split_first().filter(|s| !s.1.is_empty())?;
    let rest: Vec<String> = rest.iter().map(|s| secs(*s)).collect();
    Some(
        tf!("Без прошивки и загрузчика: {}. До этого: {}", "Without firmware and boot loader: {}. Before that: {}", de: "Ohne Firmware und Bootloader: {}. Davor: {}", es: "Sin firmware ni cargador de arranque: {}. Antes: {}", fr: "Sans microprogramme ni chargeur d’amorçage : {}. Auparavant : {}", pl: "Bez oprogramowania układowego i programu rozruchowego: {}. Wcześniej: {}", ja: "ファームウェアとブートローダーを除く: {}。その前: {}", zh: "不含固件和引导程序：{}。此前：{}", secs(*now), rest.join(", ")),
    )
}
/// As `sys::boot` names it.
fn boot_loader() -> &'static str {
    t!("Загрузчик", "Boot loader", de: "Bootloader", es: "Cargador de arranque", fr: "Chargeur d’amorçage", pl: "Program rozruchowy", ja: "ブートローダー", zh: "引导程序")
}
/// Why some of them take long, where that is known.
fn reason(service: &str) -> &'static str {
    if service.ends_with("wait-online") {
        t!("Ждёт сеть. На экране его никто не ждёт", "Waits for the network. Nothing on the screen waits for it", de: "Wartet auf das Netzwerk. Der Bildschirm wartet nicht darauf", es: "Espera a la red. Nada en la pantalla lo espera", fr: "Attend le réseau. Rien à l’écran ne l’attend", pl: "Czeka na sieć. Nic na ekranie na to nie czeka", ja: "ネットワークを待ちます。画面の表示には影響しません", zh: "等待网络，屏幕显示不受影响")
    } else if service == "plymouth-quit-wait" {
        t!("Ждёт экран входа и сам ничего не делает", "Waits for the sign-in screen and does no work itself", de: "Wartet auf den Anmeldebildschirm und tut selbst nichts", es: "Espera la pantalla de inicio de sesión; no hace nada más", fr: "Attend l’écran de connexion, sans rien faire d’autre", pl: "Czeka na ekran logowania, sam nic nie robi", ja: "サインイン画面を待つだけで、処理はしません", zh: "等待登录屏幕，本身不做工作")
    } else if service.starts_with("snapd") {
        t!("Готовит приложения Snap", "Gets Snap apps ready", de: "Bereitet Snap-Apps vor", es: "Prepara las aplicaciones Snap", fr: "Prépare les applications Snap", pl: "Przygotowuje aplikacje Snap", ja: "Snap アプリを準備します", zh: "准备 Snap 应用")
    } else {
        ""
    }
}
/// One colour for each part of the start, the same in dark and light.
fn part_color(name: &str) -> Color {
    let all = [
        (t!("Прошивка", "Firmware", de: "Firmware", es: "Firmware", fr: "Microprogramme", pl: "Oprogramowanie układowe", ja: "ファームウェア", zh: "固件"), 0x5e5ce6),
        (boot_loader(), 0xbf5af2),
        (t!("Ядро", "Kernel", de: "Kernel", es: "Kernel", fr: "Noyau", pl: "Jądro", ja: "カーネル", zh: "内核"), 0x0a84ff),
        (t!("Начальный диск", "Initial disk", de: "Startabbild", es: "Disco inicial", fr: "Disque initial", pl: "Dysk początkowy", ja: "初期ディスク", zh: "初始磁盘"), 0x32ade6),
        (t!("Система", "System", de: "System", es: "Sistema", fr: "Système", pl: "System", ja: "システム", zh: "系统"), 0x30d158),
    ];
    rgb(all.iter().find(|a| a.0 == name).map_or(0xff9f0a, |a| a.1))
}

#[cfg(test)]
mod tests {
    use super::super::hints::What;
    use super::*;

    fn app(name: &str) -> Closable {
        Closable { app: name.into(), name: name.into(), icon: None, what: What::Chat, cpu: 0.0, mem: 1, pids: vec![(1, 1)] }
    }
    #[test]
    fn a_closed_app_can_be_opened_again_until_it_runs() {
        let mut closed = vec![Closed { app: app("slack"), at: 10, gone: false }];
        let step = |closed: &mut Vec<Closed>, runs: &[&str], n| {
            let (all, stayed) = steps(closed, runs.iter().map(|r| app(r)).collect(), n);
            (all.into_iter().map(|(a, s)| (a.app, s)).collect::<Vec<_>>(), stayed)
        };
        let (steam, slack) = ("steam".to_string(), "slack".to_string());
        assert_eq!(step(&mut closed, &["steam", "slack"], 11).0, [(steam.clone(), Step::Runs), (slack.clone(), Step::Closing)]);
        assert_eq!(step(&mut closed, &["steam"], 13).0, [(steam.clone(), Step::Runs), (slack.clone(), Step::Gone)]);
        assert_eq!(step(&mut closed, &[], 900).0, [(slack.clone(), Step::Gone)], "for as long as the window is open");
        assert_eq!(step(&mut closed, &["slack"], 901), (vec![(slack.clone(), Step::Runs)], vec![]));
        assert!(closed.is_empty());
        closed = vec![Closed { app: app("slack"), at: 10, gone: false }];
        assert_eq!(step(&mut closed, &["slack"], 11 + PATIENCE), (vec![(slack.clone(), Step::Runs)], vec![slack]), "it did not want to");
    }
    #[test]
    fn a_start_is_compared_with_those_before_it() {
        assert_eq!(before(&[21.7, 23.1, 19.96]).unwrap(), "Without firmware and boot loader: 21.7 s. Before that: 23.1 s, 20.0 s");
        assert_eq!((before(&[21.7]), before(&[])), (None, None));
    }
    #[test]
    fn profiles_of_the_system_have_names() {
        for id in ["power-saver", "balanced", "performance"] {
            assert!(profile(id).0 != id && !profile(id).1.is_empty());
        }
        assert_eq!(profile("battery-plus"), ("battery plus".into(), ""));
        assert_eq!(held("lap-detected"), "Slower now: the computer is on a lap");
        assert_eq!(held("too-loud"), "Slower now: too loud");
    }
    #[test]
    fn each_part_of_the_start_has_its_colour() {
        // The names are those of `sys::boot`: this computer has started once.
        if let Some(b) = boot::last() {
            let mut colors: Vec<String> = b.parts.iter().map(|p| part_color(p.0).hex()).collect();
            let n = colors.len();
            colors.sort();
            colors.dedup();
            assert_eq!(colors.len(), n, "{:?}", b.parts);
        }
    }
}
