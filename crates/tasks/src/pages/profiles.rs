//! The profiles Game and Work on the page Boost: a switch for each, and a question before it that shows what will close.
use super::cards::{self, Group, Words};
pub use super::hints::What;
use super::hints::{self, Closable};
use crate::app::Host;
use crate::data::{Meter, Snapshot};
use crate::store;
use crate::sys::process;
use crate::sys::profiles::{self, App, Back, Book, Came, Done, Id, Item, Undo};
use crate::sys::services::{self, Service};
use smooth_kit::dialog::{self, Kind};
use smooth_kit::gtk::{self, glib, prelude::*};
use smooth_kit::{icon, t, task, tf};
use std::cell::Cell;
use std::collections::BTreeMap;
use std::rc::{Rc, Weak};

/// What a profile closes, by name.
#[derive(Clone, Debug, Default)]
pub struct List {
    pub apps: Vec<(&'static str, What)>,
    /// With `true` for those of the user.
    pub services: Vec<(&'static str, bool)>,
}
/// A parameter, so that a test never has the real one.
#[derive(Clone, Debug, Default)]
pub struct Lists {
    pub game: List,
    pub work: List,
}
impl Lists {
    /// Nothing of the network, the sound, the session, and nothing that brings updates.
    pub fn usual() -> Lists {
        let of = |kinds: &[What]| hints::IDLE.into_iter().filter(|i| kinds.contains(&i.1)).collect();
        Lists {
            game: List {
                apps: of(&[What::Sync, What::Chat]),
                services: vec![("localsearch-3.service", true), ("tracker-miner-fs-3.service", true), ("cups-browsed.service", false), ("whoopsie.service", false)],
            },
            work: List { apps: of(&[What::Games]), services: vec![] },
        }
    }
    fn of(&self, id: Id) -> &List {
        match id {
            Id::Game => &self.game,
            Id::Work => &self.work,
        }
    }
}

fn title(id: Id) -> &'static str {
    match id {
        Id::Game => {
            t!("Профиль «Игра»", "'Game' profile", ar: "ملف 'الألعاب'", ja: "「ゲーム」プロファイル", pt: "Perfil 'Jogo'", zh: "「游戏」配置", es: "Perfil «Juego»", de: "Profil „Spiel“", fr: "Profil « Jeu »", tr: "'Oyun' profili", tw: "「遊戲」設定檔", uk: "Профіль «Гра»", pl: "Profil „Gra”")
        }
        Id::Work => {
            t!("Профиль «Работа»", "'Work' profile", ar: "ملف 'العمل'", ja: "「作業」プロファイル", pt: "Perfil 'Trabalho'", zh: "「工作」配置", es: "Perfil «Trabajo»", de: "Profil „Arbeit“", fr: "Profil « Travail »", tr: "'İş' profili", tw: "「工作」設定檔", uk: "Профіль «Робота»", pl: "Profil „Praca”")
        }
    }
}
fn about(id: Id) -> &'static str {
    match id {
        Id::Game => {
            t!("Закрывает синхронизацию файлов и чаты, останавливает индекс поиска. Выключите, и всё вернётся", "Closes file sync and chat programs and stops the search index. Switch it off and all of it comes back", de: "Schließt Dateiabgleich und Chats und hält den Suchindex an. Beim Ausschalten kommt alles zurück", es: "Cierra la sincronización de archivos y los chats, y detiene el índice de búsqueda. Al desactivarlo, todo vuelve", fr: "Ferme la synchronisation de fichiers et les messageries, et arrête l’index de recherche. Désactivez-le et tout revient", pl: "Zamyka synchronizację plików i czaty oraz zatrzymuje indeks wyszukiwania. Po wyłączeniu wszystko wraca", ja: "ファイル同期とチャットを閉じ、検索インデックスを止めます。オフにするとすべて元に戻ります", zh: "关闭文件同步和聊天程序，并停止搜索索引。关闭此配置后全部恢复")
        }
        Id::Work => {
            t!("Закрывает Steam и другие лаунчеры игр. Выключите, и они вернутся", "Closes Steam and other game launchers. Switch it off and they come back", de: "Schließt Steam und andere Spiele-Launcher. Beim Ausschalten kommen sie zurück", es: "Cierra Steam y otros lanzadores de juegos. Al desactivarlo, vuelven", fr: "Ferme Steam et les autres lanceurs de jeux. Désactivez-le et ils reviennent", pl: "Zamyka Steam i inne programy do gier. Po wyłączeniu wracają", ja: "Steam などのゲームランチャーを閉じます。オフにすると元に戻ります", zh: "关闭 Steam 和其他游戏启动器。关闭此配置后它们会恢复")
        }
    }
}
/// Services by a name that says something, and what it means that they stop.
fn service(s: &Service) -> (String, &'static str) {
    match s.id.as_str() {
        "localsearch-3.service" | "tracker-miner-fs-3.service" => (
            t!("Индекс поиска файлов", "Index of the file search", de: "Index der Dateisuche", es: "Índice de la búsqueda de archivos", fr: "Index de la recherche de fichiers", pl: "Indeks wyszukiwania plików", ja: "ファイル検索のインデックス", zh: "文件搜索索引").into(),
            t!("Новые файлы поиск найдёт позже", "The search finds new files later", de: "Neue Dateien findet die Suche später", es: "La búsqueda encontrará los archivos nuevos más tarde", fr: "La recherche trouvera les nouveaux fichiers plus tard", pl: "Nowe pliki wyszukiwarka znajdzie później", ja: "新しいファイルは後で検索できるようになります", zh: "新文件稍后才能搜索到"),
        ),
        "cups-browsed.service" => (
            t!("Поиск принтеров в сети", "Search for printers on the network", de: "Suche nach Druckern im Netzwerk", es: "Búsqueda de impresoras en la red", fr: "Recherche d’imprimantes sur le réseau", pl: "Szukanie drukarek w sieci", ja: "ネットワーク上のプリンターの検索", zh: "搜索网络打印机").into(),
            t!("Нужен пароль", "Needs your password", de: "Braucht dein Passwort", es: "Pide la contraseña", fr: "Demande votre mot de passe", pl: "Wymaga hasła", ja: "パスワードが必要です", zh: "需要密码"),
        ),
        "whoopsie.service" => (
            t!("Отправка отчётов об ошибках", "Sending of error reports", de: "Senden von Fehlerberichten", es: "Envío de informes de errores", fr: "Envoi des rapports d’erreur", pl: "Wysyłanie raportów o błędach", ja: "エラー報告の送信", zh: "发送错误报告").into(),
            t!("Нужен пароль", "Needs your password", de: "Braucht dein Passwort", es: "Pide la contraseña", fr: "Demande votre mot de passe", pl: "Wymaga hasła", ja: "パスワードが必要です", zh: "需要密码"),
        ),
        _ => (if s.about.is_empty() { s.id.clone() } else { s.about.clone() }, ""),
    }
}

/// Whether something is to close: as it was chosen the last time. What needs a password is not, until somebody says so.
fn chosen(closes: &BTreeMap<String, bool>, id: &str, password: bool) -> bool {
    closes.get(id).copied().unwrap_or(!password)
}
/// The apps with all of their processes.
fn apps(s: &Snapshot, found: &[Closable]) -> Vec<App> {
    let all = |app: &str| s.procs.iter().filter(|p| p.app.as_deref() == Some(app)).map(|p| (p.pid, p.started)).collect();
    found.iter().map(|c| App { item: Item { id: c.app.clone(), name: c.name.clone() }, procs: all(&c.app) }).collect()
}
fn names<'a>(all: impl IntoIterator<Item = &'a Item>) -> String {
    all.into_iter().map(|i| i.name.as_str()).collect::<Vec<_>>().join(", ")
}
fn closed(d: &Done) -> String {
    let mut text = vec![];
    if d.apps + d.services > 0 {
        text.push(tf!("Закрыто программ: {}, остановлено служб: {}", "Programs closed: {}, services stopped: {}", de: "Programme geschlossen: {}, Dienste angehalten: {}", es: "Programas cerrados: {}, servicios detenidos: {}", fr: "Programmes fermés : {}, services arrêtés : {}", pl: "Zamknięte programy: {}, zatrzymane usługi: {}", ja: "閉じたプログラム: {}、停止したサービス: {}", zh: "已关闭程序：{}，已停止服务：{}", d.apps, d.services));
    }
    if !d.stayed.is_empty() {
        text.push(tf!("Не закрылись: {}", "Still open: {}", de: "Noch offen: {}", es: "Siguen abiertos: {}", fr: "Toujours ouverts : {}", pl: "Nadal otwarte: {}", ja: "閉じなかったもの: {}", zh: "仍在运行：{}", d.stayed.join(", ")));
    }
    text.join(". ")
}
fn returned(b: &Back) -> String {
    let mut text = vec![];
    if b.apps + b.services > 0 || b.failed.is_empty() && b.gone.is_empty() && b.lost.is_empty() {
        text.push(tf!("Запущено снова программ: {}, служб: {}", "Programs started again: {}, services: {}", de: "Programme wieder gestartet: {}, Dienste: {}", es: "Programas iniciados de nuevo: {}, servicios: {}", fr: "Programmes relancés : {}, services : {}", pl: "Programy uruchomione ponownie: {}, usługi: {}", ja: "再び起動したプログラム: {}、サービス: {}", zh: "已重新启动程序：{}，服务：{}", b.apps, b.services));
    }
    if !b.gone.is_empty() {
        text.push(tf!("Больше не установлены: {}", "No longer installed: {}", de: "Nicht mehr installiert: {}", es: "Ya no están instalados: {}", fr: "Plus installés : {}", pl: "Już niezainstalowane: {}", ja: "もうインストールされていません: {}", zh: "已不再安装：{}", b.gone.join(", ")));
    }
    if !b.lost.is_empty() {
        text.push(tf!("Так и не запустились: {}. Откройте их сами", "Still did not start: {}. Open them yourself", de: "Wieder nicht gestartet: {}. Öffne sie selbst", es: "Siguen sin iniciarse: {}. Ábrelos tú mismo", fr: "Toujours pas relancés : {}. Ouvrez-les vous-même", pl: "Nadal się nie uruchomiły: {}. Otwórz je samodzielnie", ja: "やはり起動できませんでした: {}。手動で開いてください", zh: "仍未能启动：{}。请自行打开", b.lost.join(", ")));
    }
    if !b.failed.is_empty() {
        text.push(tf!("Не запустились: {}. Выключите профиль ещё раз, чтобы повторить", "Did not start: {}. Switch the profile off again to retry", de: "Nicht gestartet: {}. Schalte das Profil erneut aus, um es zu wiederholen", es: "No se iniciaron: {}. Desactiva el perfil otra vez para reintentar", fr: "Non relancés : {}. Désactivez à nouveau le profil pour réessayer", pl: "Nie uruchomiły się: {}. Wyłącz profil ponownie, aby spróbować jeszcze raz", ja: "起動できませんでした: {}。もう一度オフにすると再試行します", zh: "未能启动：{}。再次关闭配置即可重试", b.failed.join(", ")));
    }
    text.join(". ")
}

/// Whether an app runs. A reading can be from before it was closed, or the last one for good where updates are paused.
fn runs(s: &Snapshot, app: &str) -> bool {
    s.procs.iter().any(|p| p.app.as_deref() == Some(app) && process::parent(p.pid, p.started).is_some())
}
/// Of this user, and only what can be opened again: that is the promise.
fn closable(s: &Snapshot, list: &List) -> Vec<Closable> {
    let mut all = hints::closable(s, unsafe { libc::getuid() }, &list.apps);
    all.retain(|c| runs(s, &c.app) && super::boost::installed(&c.app));
    all
}
/// Brings back what a profile has closed. Waits: for a thread.
fn bring_back(book: Book) -> crate::sys::Result<Back> {
    let all = services::all().unwrap_or_default();
    // Of its own: what somebody has started by hand since the last reading is not started twice.
    let now = Meter::start(0).snapshots.recv_blocking().map_err(std::io::Error::other)?;
    let app = |id: &str| {
        if runs(&now, id) {
            return Came::Here;
        }
        if !super::boost::installed(id) {
            return Came::Gone;
        }
        match super::boost::open(id) {
            Ok(()) => Came::Started,
            Err(e) => {
                eprintln!("{id}: {e}");
                Came::Failed
            }
        }
    };
    profiles::off(book, app, |id, user| profiles::start(&all, id, user))
}
/// For a terminal and for the removal of Smooth: what a profile has closed comes back without a window.
pub fn undo() -> glib::ExitCode {
    let there = profiles::BOOK.there();
    if profiles::BOOK.read().is_none() {
        // One that makes no sense still says that something was closed.
        if there {
            eprintln!("cannot read {}", smooth_kit::store::dir().join(profiles::BOOK.0).display());
            return glib::ExitCode::FAILURE;
        }
        return glib::ExitCode::SUCCESS;
    }
    match bring_back(profiles::BOOK) {
        Ok(b) => {
            println!("{}", returned(&b));
            if b.failed.is_empty() && b.lost.is_empty() {
                glib::ExitCode::SUCCESS
            } else {
                glib::ExitCode::FAILURE
            }
        }
        Err(e) => {
            eprintln!("{e}");
            glib::ExitCode::FAILURE
        }
    }
}

struct Row {
    id: Id,
    words: Words,
    switch: gtk::Switch,
}
pub struct Profiles {
    me: Weak<Profiles>,
    host: Rc<dyn Host>,
    lists: Lists,
    pub group: Group,
    rows: [Row; 2],
    /// The switches are being set to what is, and nobody has touched them.
    quiet: Cell<bool>,
    busy: Cell<bool>,
}
impl Profiles {
    pub fn new(host: Rc<dyn Host>, lists: Lists) -> Rc<Profiles> {
        let p = Rc::new_cyclic(|me: &Weak<Profiles>| {
            let group = Group::new(t!("Игра и работа", "Game and work", de: "Spiel und Arbeit", es: "Juego y trabajo", fr: "Jeu et travail", pl: "Gra i praca", ja: "ゲームと作業", zh: "游戏与工作"));
            let rows = [(Id::Game, "games"), (Id::Work, "laptop")].map(|(id, sign)| {
                let me = me.clone();
                let (words, switch) = cards::switch(title(id), about(id), false, move |on| me.upgrade().iter().for_each(|p| p.turned(id, on)));
                let words = words.sign(&icon::label(sign, 20));
                group.add(&words.all);
                Row { id, words, switch }
            });
            Profiles { me: me.clone(), host, lists, group, rows, quiet: Cell::default(), busy: Cell::default() }
        });
        p.look();
        p
    }
    /// Shows what the file says: another start of the program can have changed it.
    pub fn look(&self) {
        if self.busy.get() {
            return;
        }
        let now = profiles::BOOK.read();
        self.quiet.set(true);
        for r in &self.rows {
            let on = now.as_ref().filter(|u| u.id() == Some(r.id));
            r.switch.set_active(on.is_some());
            r.switch.set_sensitive(true);
            // Nothing has closed yet if all of them take their time.
            r.words.say(title(r.id), &on.filter(|u| u.all().next().is_some()).map_or_else(|| about(r.id).into(), took));
        }
        self.quiet.set(false);
    }
    fn say(&self, id: Id, text: &str) {
        self.rows.iter().filter(|r| r.id == id).for_each(|r| r.words.say(title(id), text));
    }
    fn turned(&self, id: Id, on: bool) {
        let Some(me) = self.me.upgrade().filter(|_| !self.quiet.get()) else { return };
        self.busy.set(true);
        self.rows.iter().for_each(|r| r.switch.set_sensitive(false));
        task::spawn(async move {
            let text = if on { me.on(id).await } else { me.off(id).await.1 };
            me.busy.set(false);
            me.look();
            if !text.is_empty() {
                me.host.toast(&text);
            }
        });
    }
    /// What to say afterwards.
    async fn on(&self, id: Id) -> String {
        let list = self.lists.of(id).clone();
        let wanted = list.services.clone();
        let running = move || services::all().unwrap_or_default().into_iter().filter(|s| s.running && wanted.contains(&(s.id.as_str(), s.user))).collect::<Vec<_>>();
        let stop: Vec<Service> = if list.services.is_empty() { vec![] } else { task::background(running).await.unwrap_or_default() };
        let found = || closable(&self.host.snapshot(), &list);
        if found().is_empty() && stop.is_empty() {
            return t!("Закрывать нечего: ничего из этого не запущено", "There is nothing to close: none of it runs", de: "Nichts zu schließen: nichts davon läuft", es: "No hay nada que cerrar: nada de esto se está ejecutando", fr: "Rien à fermer : rien de tout cela n’est ouvert", pl: "Nie ma czego zamykać: nic z tego nie działa", ja: "閉じるものはありません。どれも実行されていません", zh: "没有需要关闭的程序：都没有在运行").into();
        }
        // Two at once cannot be: until there is an answer, the other one is on.
        if profiles::BOOK.read().is_some() {
            self.quiet.set(true);
            self.rows.iter().filter(|r| r.id == id).for_each(|r| r.switch.set_active(false));
            self.quiet.set(false);
        }
        let Some(take) = self.ask(id, &found(), &stop).await else { return String::new() };
        // The other one first: what it has closed comes back.
        if let Some(other) = profiles::BOOK.read().and_then(|u| u.id()) {
            let (ok, text) = self.off(other).await;
            if !ok {
                return text;
            }
        }
        self.say(id, t!("Закрывается…", "Closing…", de: "Wird geschlossen …", es: "Cerrando…", fr: "Fermeture…", pl: "Zamykanie…", ja: "閉じています…", zh: "正在关闭…"));
        // The question can have been open for long: what runs now counts.
        let found: Vec<Closable> = found().into_iter().filter(|c| take.contains(&c.app)).collect();
        let apps = apps(&self.host.snapshot(), &found);
        let stop: Vec<(Item, Service)> = stop.into_iter().filter(|s| take.contains(&s.id)).map(|s| (Item { id: s.id.clone(), name: service(&s).0 }, s)).collect();
        match task::background(move || profiles::on(profiles::BOOK, id, &apps, &stop, profiles::PATIENCE)).await {
            Ok(Ok(d)) => closed(&d),
            Ok(Err(e)) => e.text,
            Err(_) => String::new(),
        }
    }
    /// Shows what will close, with a box at each. Gives back the names of those that are to.
    async fn ask(&self, id: Id, found: &[Closable], stop: &[Service]) -> Option<Vec<String>> {
        let (win, body) = dialog::window(&self.host.window(), title(id), 440);
        let text = t!("Это закроется само, без принуждения, и вернётся, когда вы выключите профиль. Снимите отметку с того, что должно остаться.", "These are asked to close, never forced, and come back when you switch the profile off. Clear the box of anything that should stay.", de: "Diese Programme werden gebeten, sich zu schließen, nie gezwungen. Sie kommen zurück, wenn du das Profil ausschaltest. Entferne das Häkchen bei allem, was bleiben soll.", es: "Se les pide que se cierren, nunca a la fuerza, y vuelven cuando desactivas el perfil. Quita la marca de lo que deba quedarse.", fr: "On leur demande de se fermer, sans jamais les forcer, et ils reviennent quand vous désactivez le profil. Décochez ce qui doit rester.", pl: "Programy są proszone o zamknięcie, nigdy zmuszane, i wracają po wyłączeniu profilu. Odznacz to, co ma zostać.", ja: "強制せずに終了を求めます。プロファイルをオフにすると元に戻ります。残したいものはチェックを外してください。", zh: "只会请求它们关闭，绝不强制；关闭配置后会恢复。取消勾选要保留的项目。");
        let l = gtk::Label::builder().label(text).xalign(0.0).wrap(true).max_width_chars(56).build();
        l.add_css_class("dim");
        body.append(&l);
        let closes = store::settings().closes;
        let list = gtk::Box::new(gtk::Orientation::Vertical, 10);
        let row = |id: &str, name: &str, text: &str, sign: &gtk::Widget, password: bool| {
            sign.set_margin_start(6);
            let b = gtk::CheckButton::builder().child(&Words::new(name, text).sign(sign).all).active(chosen(&closes, id, password)).build();
            b.update_property(&[gtk::accessible::Property::Label(name)]);
            list.append(&b);
            (id.to_string(), b)
        };
        let mut boxes: Vec<(String, gtk::CheckButton)> = found.iter().map(|c| row(&c.app, &c.name, c.what.text(), cards::picture(c.icon.as_deref(), 24).upcast_ref(), false)).collect();
        boxes.extend(stop.iter().map(|s| {
            let (name, text) = service(s);
            row(&s.id, &name, text, icon::label("settings", 24).upcast_ref(), !s.user)
        }));
        body.append(&gtk::ScrolledWindow::builder().child(&list).hscrollbar_policy(gtk::PolicyType::Never).propagate_natural_height(true).max_content_height(360).build());
        let cancel =
            t!("Отмена", "Cancel", ar: "إلغاء", ja: "キャンセル", pt: "Cancelar", zh: "取消", es: "Cancelar", de: "Abbrechen", fr: "Annuler", tr: "İptal", tw: "取消", uk: "Скасувати", pl: "Anuluj");
        let go = t!("Включить", "Turn on", de: "Einschalten", es: "Activar", fr: "Activer", pl: "Włącz", ja: "オンにする", zh: "启用");
        if dialog::answer(&win, &body, &[(cancel, Kind::Plain), (go, Kind::Primary)]).await != Some(1) {
            return None;
        }
        let now: Vec<(String, bool)> = boxes.iter().map(|(id, b)| (id.clone(), b.is_active())).collect();
        store::change(|s| s.closes.extend(now.iter().cloned()));
        let take: Vec<String> = now.into_iter().filter(|n| n.1).map(|n| n.0).collect();
        (!take.is_empty()).then_some(take)
    }
    /// Whether all of it came back, and what to say.
    async fn off(&self, id: Id) -> (bool, String) {
        self.say(id, t!("Возвращается…", "Coming back…", de: "Kommt zurück …", es: "Volviendo…", fr: "Retour en cours…", pl: "Przywracanie…", ja: "元に戻しています…", zh: "正在恢复…"));
        match task::background(|| bring_back(profiles::BOOK)).await {
            Ok(Ok(b)) => (b.failed.is_empty(), returned(&b)),
            Ok(Err(e)) => (false, e.text),
            Err(_) => (false, String::new()),
        }
    }
}
fn took(u: &Undo) -> String {
    tf!("Закрыто: {}. Выключите, и всё вернётся", "Closed: {}. Switch it off and all of it comes back", de: "Geschlossen: {}. Beim Ausschalten kommt alles zurück", es: "Cerrado: {}. Al desactivarlo, todo vuelve", fr: "Fermés : {}. Désactivez-le et tout revient", pl: "Zamknięte: {}. Po wyłączeniu wszystko wraca", ja: "閉じたもの: {}。オフにするとすべて元に戻ります", zh: "已关闭：{}。关闭此配置后全部恢复", names(u.all()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::Proc;

    #[test]
    fn the_lists_hold_nothing_that_the_system_needs() {
        let l = Lists::usual();
        let words = [
            "network",
            "wifi",
            "wpa",
            "tailscale",
            "resolved",
            "avahi",
            "pipewire",
            "pulse",
            "wireplumber",
            "gdm",
            "logind",
            "gnome-shell",
            "dbus",
            "polkit",
            "package",
            "snapd",
            "fwupd",
            "unattended",
            "apt",
            "update",
            "software",
            "toolbox",
        ];
        for (name, _) in l.game.services.iter().chain(&l.work.services) {
            assert!(name.ends_with(".service") && !words.iter().any(|w| name.contains(w)), "{name}");
        }
        for (name, _) in l.game.apps.iter().chain(&l.work.apps) {
            assert!(!words.iter().any(|w| name.contains(w)) && !crate::sys::process::vital(name), "{name}");
        }
        let has = |l: &List, n: &str| l.apps.iter().any(|a| a.0 == n);
        assert!(has(&l.game, "dropbox") && has(&l.game, "slack") && !has(&l.game, "steam"));
        assert!(has(&l.work, "steam") && has(&l.work, "lutris") && !has(&l.work, "slack"));
    }
    #[test]
    fn an_app_closes_with_all_of_its_processes() {
        let proc = |pid: u32, ppid: u32, app: &str| Proc { pid, ppid, name: "x".into(), app: Some(app.into()), app_name: Some(app.to_uppercase()), uid: 1000, started: 5, ..Default::default() };
        let s = Snapshot { procs: vec![proc(10, 1, "sduchat"), proc(11, 10, "sduchat"), proc(20, 1, "other")], ..Default::default() };
        let found = hints::closable(&s, 1000, &[("sduchat", What::Chat)]);
        let a = apps(&s, &found);
        assert_eq!(a.len(), 1);
        assert_eq!((a[0].item.name.as_str(), a[0].procs.as_slice()), ("SDUCHAT", &[(10, 5), (11, 5)][..]));
    }
    #[test]
    fn what_has_closed_since_the_reading_does_not_run() {
        let mut c = std::process::Command::new("sleep").arg("300").spawn().unwrap();
        let p = Proc { pid: c.id(), app: Some("sduchat".into()), started: process::started(c.id()).unwrap(), ..Default::default() };
        let s = Snapshot { procs: vec![p], ..Default::default() };
        assert!(runs(&s, "sduchat") && !runs(&s, "other"));
        c.kill().unwrap();
        c.wait().unwrap();
        assert!(!runs(&s, "sduchat"), "or it would never come back");
    }
    #[test]
    fn what_could_not_be_opened_again_is_left_alone() {
        // Ourselves, under the name of a program that is there, and of one that only a start with the session knows.
        let me = std::process::id();
        let p = |app: &str| Proc { pid: me, app: Some(app.into()), uid: unsafe { libc::getuid() }, started: process::started(me).unwrap(), ..Default::default() };
        let s = Snapshot { procs: vec![p("sleep"), p("sdu-gone")], ..Default::default() };
        let list = List { apps: vec![("sleep", What::Chat), ("sdu-gone", What::Chat)], services: vec![] };
        assert_eq!(closable(&s, &list).iter().map(|c| c.app.as_str()).collect::<Vec<_>>(), ["sleep"]);
    }
    #[test]
    fn a_choice_is_remembered_and_a_password_is_asked_for_only_by_choice() {
        let kept = BTreeMap::from([("slack".to_string(), false), ("cups-browsed.service".to_string(), true)]);
        assert!(!chosen(&kept, "slack", false) && chosen(&kept, "dropbox", false));
        assert!(chosen(&kept, "cups-browsed.service", true) && !chosen(&kept, "whoopsie.service", true));
    }
    #[test]
    fn the_outcome_is_told_in_words() {
        assert_eq!(closed(&Done { apps: 2, services: 1, stayed: vec![] }), "Programs closed: 2, services stopped: 1");
        assert_eq!(closed(&Done { stayed: vec!["Slack".into(), "Zoom".into()], ..Default::default() }), "Still open: Slack, Zoom");
        assert_eq!(returned(&Back { apps: 1, ..Default::default() }), "Programs started again: 1, services: 0");
        assert_eq!(returned(&Back { lost: vec!["Slack".into()], ..Default::default() }), "Still did not start: Slack. Open them yourself");
        let b = Back { failed: vec!["Slack".into()], gone: vec!["Zoom".into()], ..Default::default() };
        assert_eq!(returned(&b), "No longer installed: Zoom. Did not start: Slack. Switch the profile off again to retry");
    }
}
