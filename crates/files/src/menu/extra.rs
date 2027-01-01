//! Rows that only some files and places have: giving files away, programs in the terminal, sizes, where a new window begins.
use super::*;
use crate::window::{Start, START};
use smooth_fs::listing::Order;
use smooth_fs::share::{self, Own};
use smooth_kit::store;

/// Whom the files can be given to. What lies in an archive or on a server has no path another program could use.
pub(super) fn share(all: &[Entry], own: &[Own]) -> Option<Row<Do>> {
    if all.is_empty() || all.iter().any(|e| !e.path.is_absolute() || e.inside.is_some()) {
        return None;
    }
    let mut m: Rows = vec![];
    let mut mine = false;
    for t in share::targets(all, own) {
        if t.own && !mine {
            m.push(Row::Line);
            mine = true;
        }
        let (name, sign) = (t.name.clone(), t.sign);
        m.push(
            call(name, sign, move |h| {
                if let Err(e) = t.send() {
                    h.toast(&e)
                }
            })
            .into(),
        );
    }
    m.push(Row::Line);
    m.push(call(t!("Изменить…", "Edit…", ar: "تحرير…", ja: "編集…", pt: "Editar…", zh: "编辑…", es: "Editar…", de: "Bearbeiten…", fr: "Modifier…", tr: "Düzenle…", tw: "編輯…", ko: "편집…", uk: "Змінити…", pl: "Edytuj…"), "settings", edit_targets).into());
    let text = t!("Поделиться", "Share", ar: "مشاركة", ja: "共有", pt: "Compartilhar", zh: "分享", es: "Compartir", de: "Teilen", fr: "Partager", tr: "Paylaş", tw: "分享", ko: "공유", uk: "Поділитися", pl: "Udostępnij");
    Some(Item::more(text, tidy(m)).sign("share").into())
}
fn edit_targets(h: &Rc<dyn Host>) {
    let h = h.clone();
    task::spawn(async move {
        let got = task::background(|| share::file().and_then(|f| Entry::read(&f)).map_err(|e| e.to_string())).await;
        if let Some(Err(e)) = got.ok().map(|r| r.and_then(|e| open::open(&[e]))) {
            h.toast(&e)
        }
    });
}

/// A program or a script, where its text can be read and answered.
pub(super) fn in_terminal(e: &Entry) -> Option<Row<Do>> {
    let text = t!("Запустить в Терминале", "Run in Terminal", ar: "تشغيل في Terminal", ja: "ターミナルで実行", pt: "Executar no Terminal", zh: "在终端中运行", es: "Ejecutar en Terminal", de: "In Terminal ausführen", fr: "Exécuter dans le terminal", tr: "Terminal'de çalıştır", tw: "在終端機中執行", ko: "터미널에서 실행", uk: "Запустити в Терміналі", pl: "Uruchom w terminalu", it: "Esegui nel terminale");
    open::can_run(e).then(|| run(text, "play", Cmd::RunInTerminal).into())
}
pub(super) fn terminal_as_admin() -> Row<Do> {
    let text = t!("Терминал от имени администратора", "Open in Terminal as administrator", ar: "فتح في Terminal كمسؤول", ja: "管理者としてターミナルで開く", pt: "Abrir no Terminal como administrador", zh: "以管理员身份在终端中打开", es: "Abrir en Terminal como administrador", de: "In Terminal als Administrator öffnen", fr: "Ouvrir dans le terminal en tant qu’administrateur", tr: "Terminal'de yönetici olarak aç", tw: "以系統管理員身分在終端機中開啟", ko: "관리자 권한으로 터미널에서 열기", uk: "Термінал від імені адміністратора", pl: "Otwórz w terminalu jako administrator", it: "Apri nel terminale come amministratore");
    run(text, "shield_person", Cmd::TerminalAsAdmin).into()
}

/// What the chosen folders hold, or all of them. Not when the list counts by itself.
pub(super) fn sizes(chosen: &[Entry], look: Option<&Look>) -> Option<Row<Do>> {
    let counts = prefs::settings().folder_sizes;
    let text = match look {
        None => {
            t!("Вычислить размер", "Calculate size", ar: "حساب الحجم", ja: "サイズを計算", pt: "Calcular tamanho", zh: "计算大小", es: "Calcular tamaño", de: "Größe berechnen", fr: "Calculer la taille", tr: "Boyutu hesapla", tw: "計算大小", ko: "크기 계산", uk: "Обчислити розмір", pl: "Oblicz rozmiar")
        }
        Some(_) => {
            t!("Вычислить размеры папок", "Calculate folder sizes", ar: "حساب أحجام المجلدات", ja: "フォルダーのサイズを計算", pt: "Calcular tamanhos das pastas", zh: "计算文件夹大小", es: "Calcular tamaños de carpetas", de: "Ordnergrößen berechnen", fr: "Calculer la taille des dossiers", tr: "Klasör boyutlarını hesapla", tw: "計算資料夾大小", ko: "폴더 크기 계산", uk: "Обчислити розміри тек", pl: "Oblicz rozmiary folderów")
        }
    };
    // Only the details have a column for it. One that is chosen is counted at the foot of the window.
    let sense = look.map_or(chosen.iter().any(|e| e.folder), |l| l.view == View::Details);
    (sense && !counts).then(|| run(text, "data_area", Cmd::Sizes).into())
}

/// What is on the clipboard goes into the chosen folder.
pub(super) fn paste_into(folder: Option<&Entry>) -> Option<Row<Do>> {
    let to = folder.filter(|e| !e.broken && clip::has_any())?.path.clone();
    Some(run(paste_text(), "clipboard_paste", Cmd::PasteInto(to)).into())
}

pub(super) fn order_everywhere(order: Order) -> Row<Do> {
    let text = t!("Так во всех папках", "Use this order in all folders", ar: "استخدام هذا الترتيب في كل المجلدات", ja: "すべてのフォルダーに適用", pt: "Usar esta ordem em todas as pastas", zh: "应用到所有文件夹", cs: "Použít ve všech složkách", es: "Usar este orden en todas las carpetas", de: "Diese Sortierung für alle Ordner", fr: "Utiliser ce tri dans tous les dossiers", tr: "Tüm klasörlerde bu sıralamayı kullan", tw: "套用到所有資料夾", ko: "모든 폴더에 적용", uk: "Так в усіх теках", pl: "Użyj tej kolejności we wszystkich folderach");
    call(text, "folder_open", move |_| prefs::set_order_everywhere(order)).into()
}

pub(super) fn start_folder(at: &Location) -> Row<Do> {
    starts(&store::load::<Start>(START).folder, at)
}
/// `now` is the address that is kept. Empty is the home folder.
fn starts(now: &str, at: &Location) -> Row<Do> {
    let home = Location::Folder(glib::home_dir());
    let now = Location::parse(now, &glib::home_dir()).unwrap_or_else(|| home.clone());
    let keep = |to: &Location| store::save(START, &Start { folder: to.address() });
    let fixed = [Location::Home, home.clone(), Location::Computer];
    let name = |l: &Location| if *l == home { places::home_name().into() } else { l.title() };
    let mut m: Rows = fixed
        .iter()
        .map(|l| {
            let to = l.clone();
            call(name(l), if *l == home { "folder" } else { l.sign() }, move |_| keep(&to)).checked(now == *l).into()
        })
        .collect();
    if !fixed.contains(&now) {
        m.push(call(now.title(), now.sign(), |_| {}).checked(true).into());
    }
    m.push(Row::Line);
    if let Some(dir) = at.folder() {
        let to = Location::Folder(dir.into());
        m.push(call(t!("Использовать текущую папку", "Use current folder", ja: "現在のフォルダーを使う", pt: "Usar pasta atual", zh: "使用当前文件夹", cs: "Použít aktuální složku", es: "Usar la carpeta actual", de: "Aktuellen Ordner verwenden", fr: "Utiliser le dossier actuel", tr: "Geçerli klasörü kullan", tw: "使用目前資料夾", ko: "현재 폴더 사용", uk: "Використати поточну теку", pl: "Użyj bieżącego folderu"), "pin", move |_| keep(&to)).enabled(at.folder() != now.folder()).into());
    }
    let choose = t!("Выбрать папку…", "Choose folder…", ja: "フォルダーを選択…", pt: "Escolher pasta…", zh: "选择文件夹…", cs: "Vybrat složku…", es: "Elegir carpeta…", de: "Ordner auswählen …", fr: "Choisir un dossier…", tr: "Klasör seç…", tw: "選擇資料夾…", ko: "폴더 선택…", uk: "Обрати теку…", pl: "Wybierz folder…");
    m.push(
        call(choose, "folder_open", move |h| {
            let win = h.window();
            task::spawn(async move {
                let pick = gtk::FileDialog::builder().title(choose).modal(true).build();
                if let Some(p) = pick.select_folder_future(Some(&win)).await.ok().and_then(|f| f.path()) {
                    keep(&Location::Folder(p))
                }
            });
        })
        .into(),
    );
    let text = t!("Стартовая папка", "Start folder", ja: "起動フォルダー", pt: "Pasta inicial", zh: "启动文件夹", cs: "Výchozí složka", es: "Carpeta inicial", de: "Startordner", fr: "Dossier de démarrage", tr: "Başlangıç klasörü", tw: "啟動資料夾", ko: "시작 폴더", uk: "Стартова тека", pl: "Folder startowy");
    Item::more(text, m).sign("home").into()
}

/// What takes the room of a drive, in the program Ubuntu has for it.
pub(super) fn usage(root: &Path) -> Option<Row<Do>> {
    let program = glib::find_program_in_path("baobab")?;
    let root = root.to_path_buf();
    let text = t!("Что занимает место", "What takes up space", de: "Was Platz belegt", es: "Qué ocupa espacio", fr: "Ce qui occupe l’espace", pt: "O que ocupa espaço", it: "Cosa occupa spazio", uk: "Що займає місце", pl: "Co zajmuje miejsce", ja: "使用量の内訳", zh: "占用空间分析", tw: "空間使用分析", ko: "공간 사용 분석", tr: "Yer kaplayanlar", ar: "ما الذي يشغل المساحة");
    Some(
        call(text, "data_area", move |h| {
            let line = glib::shell_quote(&program).to_string_lossy().into_owned();
            let app = gio::AppInfo::create_from_commandline(line, None, gio::AppInfoCreateFlags::NONE);
            if let Err(e) = app.and_then(|a| a.launch(&[gio::File::for_path(&root)], gio::AppLaunchContext::NONE)) {
                h.toast(e.message())
            }
        })
        .into(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(r: Row<Do>) -> Vec<(String, Option<bool>)> {
        let Row::Item(i) = r else { panic!("no row") };
        i.sub.iter().map(|r| if let Row::Item(i) = r { (i.text.clone(), i.checked) } else { ("-".into(), None) }).collect()
    }
    fn file(path: &str) -> Entry {
        Entry { path: path.into(), name: path.rsplit('/').next().unwrap_or(path).into(), ..Entry::default() }
    }
    #[test]
    fn files_can_be_given_away_when_they_have_a_path() {
        let all = rows(share(&[file("/home/user/a.txt")], &[]).unwrap());
        assert_eq!(all.last().unwrap().0, "Edit…");
        assert!(share(&[file("smb://nas/a.txt")], &[]).is_none());
        assert!(share(&[Entry { inside: Some("a".into()), ..file("/b.zip/a") }], &[]).is_none());
        assert!(share(&[], &[]).is_none());
    }
    #[test]
    fn only_what_may_run_runs_in_the_terminal() {
        let script = Entry { mime: "application/x-shellscript".into(), mode: 0o755, ..file("/home/user/do.sh") };
        assert!(in_terminal(&script).is_some());
        assert!(in_terminal(&Entry { mode: 0o644, ..script }).is_none());
    }
    #[test]
    fn the_start_folder_that_is_kept_has_the_tick() {
        let ticked = |now: &str| rows(starts(now, &Location::Folder("/home/user/Music".into()))).into_iter().filter(|r| r.1 == Some(true)).map(|r| r.0).collect::<Vec<_>>();
        assert_eq!(ticked(""), ["Home folder"]);
        assert_eq!(ticked(&Location::Computer.address()), [Location::Computer.title()]);
        assert_eq!(ticked("/srv/Films"), ["Films"]);
    }
}
