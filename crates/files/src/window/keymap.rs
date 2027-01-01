//! Keys that somebody has changed. What is not in the file has its usual ones, those of `keys`.
use super::keys::{self, Focus, ALT, CTRL, PLAIN, SHIFT};
use crate::Cmd;
use smooth_kit::gtk::gdk::{Key, ModifierType as M};
use smooth_kit::{store, t};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

const FILE: &str = "files-keys.toml";
const CTRL_SHIFT: M = CTRL.union(SHIFT);

/// By the name of the action, such as `new_tab = "Ctrl+Shift+n"`.
pub type Keys = BTreeMap<String, String>;
pub type Press = (Key, M);

pub struct Action {
    pub id: &'static str,
    pub name: &'static str,
    cmd: Cmd,
    usual: Option<Press>,
}

/// What can have other keys: the list of the original, and the terminal.
pub fn actions() -> Vec<Action> {
    [
        ("new_tab", t!("Новая вкладка", "New tab", ja: "新しいタブ", pt: "Nova aba", zh: "新建标签页", tw: "新增分頁", uk: "Нова вкладка", es: "Nueva pestaña", fr: "Nouvel onglet", de: "Neuer Tab", tr: "Yeni sekme", ar: "علامة تبويب جديدة", pl: "Nowa karta"), Cmd::NewTab, Some((Key::t, CTRL))),
        ("close_tab", t!("Закрыть вкладку", "Close tab", ja: "タブを閉じる", pt: "Fechar aba", zh: "关闭标签页", tw: "關閉分頁", uk: "Закрити вкладку", es: "Cerrar pestaña", fr: "Fermer l’onglet", de: "Tab schließen", tr: "Sekmeyi kapat", ar: "إغلاق علامة التبويب", pl: "Zamknij kartę"), Cmd::CloseTab, Some((Key::w, CTRL))),
        ("reopen_tab", t!("Открыть закрытую вкладку", "Reopen closed tab", ja: "閉じたタブを開く", pt: "Reabrir aba fechada", zh: "重新打开关闭的标签页", tw: "重新開啟關閉的分頁", uk: "Відкрити закриту вкладку", es: "Reabrir pestaña cerrada", fr: "Rouvrir l’onglet fermé", de: "Geschlossenen Tab wieder öffnen", tr: "Kapatılan sekmeyi yeniden aç", ar: "إعادة فتح علامة التبويب المغلقة", pl: "Otwórz ponownie zamkniętą kartę"), Cmd::ReopenTab, Some((Key::t, CTRL_SHIFT))),
        ("next_tab", t!("Следующая вкладка", "Next tab", ja: "次のタブ", pt: "Próxima aba", zh: "下一个标签页", tw: "下一個分頁", uk: "Наступна вкладка", es: "Pestaña siguiente", fr: "Onglet suivant", de: "Nächster Tab", tr: "Sonraki sekme", ar: "علامة التبويب التالية", pl: "Następna karta"), Cmd::NextTab(1), Some((Key::Tab, CTRL))),
        ("new_folder", t!("Новая папка", "New folder", ja: "新しいフォルダー", pt: "Nova pasta", zh: "新建文件夹", tw: "新增資料夾", uk: "Нова тека", es: "Nueva carpeta", fr: "Nouveau dossier", de: "Neuer Ordner", tr: "Yeni klasör", ar: "مجلد جديد", pl: "Nowy folder"), Cmd::NewFolder, Some((Key::n, CTRL_SHIFT))),
        ("search", t!("Поиск в папке", "Search", ja: "検索", pt: "Pesquisar", zh: "搜索", tw: "搜尋", uk: "Пошук у теці", es: "Buscar", fr: "Rechercher", de: "Suchen", tr: "Ara", ar: "البحث", pl: "Szukaj"), Cmd::Search, Some((Key::f, CTRL))),
        ("address", t!("Адресная строка", "Address bar", ja: "アドレスバー", pt: "Barra de endereços", zh: "地址栏", tw: "位址列", uk: "Адресний рядок", es: "Barra de direcciones", fr: "Barre d’adresse", de: "Adressleiste", tr: "Adres çubuğu", ar: "شريط العناوين", pl: "Pasek adresu"), Cmd::Address, Some((Key::l, CTRL))),
        ("toggle_hidden", t!("Скрытые файлы", "Hidden files", ja: "隠しファイル", pt: "Arquivos ocultos", zh: "显示/隐藏隐藏文件", tw: "顯示/隱藏隱藏檔案", uk: "Приховані файли", es: "Archivos ocultos", fr: "Fichiers masqués", de: "Ausgeblendete Dateien", tr: "Gizli dosyalar", ar: "الملفات المخفية", pl: "Ukryte pliki"), Cmd::Hidden, Some((Key::h, CTRL))),
        ("toggle_view", t!("Список / эскизы", "List / thumbnails", ja: "一覧 / サムネイル", pt: "Lista / miniaturas", zh: "列表/缩略图视图", tw: "清單 / 縮圖", uk: "Список / ескізи", es: "Lista / miniaturas", fr: "Liste / miniatures", de: "Liste / Miniaturansichten", tr: "Liste / küçük resimler", ar: "قائمة / صور مصغرة", pl: "Lista / miniatury"), Cmd::ToggleView, Some((Key::m, CTRL))),
        ("rename", t!("Переименовать", "Rename", ja: "名前の変更", pt: "Renomear", zh: "重命名", tw: "重新命名", uk: "Перейменувати", es: "Renombrar", fr: "Renommer", de: "Umbenennen", tr: "Yeniden adlandır", ar: "إعادة تسمية", pl: "Zmień nazwę"), Cmd::Rename, Some((Key::F2, PLAIN))),
        ("delete", t!("Удалить", "Delete", ja: "削除", pt: "Excluir", zh: "删除", tw: "刪除", uk: "Видалити", es: "Eliminar", fr: "Supprimer", de: "Löschen", tr: "Sil", ar: "حذف", pl: "Usuń"), Cmd::Trash, Some((Key::Delete, PLAIN))),
        ("undo", t!("Отменить действие", "Undo", ja: "元に戻す", pt: "Desfazer", zh: "撤销", tw: "復原", uk: "Скасувати дію", es: "Deshacer", fr: "Annuler", de: "Rückgängig", tr: "Geri al", ar: "تراجع", pl: "Cofnij"), Cmd::Undo, Some((Key::z, CTRL))),
        ("redo", t!("Повторить действие", "Redo", ja: "やり直す", pt: "Refazer", zh: "重做", tw: "重做", uk: "Повторити дію", es: "Rehacer", fr: "Rétablir", de: "Wiederholen", tr: "Yinele", ar: "إعادة", pl: "Ponów"), Cmd::Redo, Some((Key::y, CTRL))),
        ("copy_path", t!("Копировать путь", "Copy path", ja: "パスをコピー", pt: "Copiar caminho", zh: "复制路径", tw: "複製路徑", uk: "Копіювати шлях", es: "Copiar ruta", fr: "Copier le chemin", de: "Pfad kopieren", tr: "Yolu kopyala", ar: "نسخ المسار", pl: "Kopiuj ścieżkę"), Cmd::CopyPath, Some((Key::c, CTRL_SHIFT))),
        ("paste_link", t!("Вставить ярлык", "Paste link", ja: "ショートカットの貼り付け", pt: "Colar atalho", zh: "粘贴快捷方式", tw: "貼上捷徑", uk: "Вставити ярлик", es: "Pegar acceso directo", fr: "Coller le raccourci", de: "Verknüpfung einfügen", tr: "Kısayol yapıştır", ar: "لصق الاختصار", pl: "Wklej skrót"), Cmd::PasteLinks, Some((Key::v, CTRL_SHIFT))),
        ("refresh", t!("Обновить", "Refresh", ja: "更新", pt: "Atualizar", zh: "刷新", tw: "重新整理", uk: "Оновити", es: "Actualizar", fr: "Actualiser", de: "Aktualisieren", tr: "Yenile", ar: "التحديث", pl: "Odśwież"), Cmd::Reload, Some((Key::F5, PLAIN))),
        ("quick_look", t!("Быстрый просмотр", "Quick look", ja: "クイックルック", pt: "Visualização rápida", zh: "快速预览", tw: "快速預覽", uk: "Швидкий перегляд", es: "Vista rápida", fr: "Aperçu rapide", de: "Schnellansicht", tr: "Hızlı bakış", ar: "معاينة سريعة", pl: "Szybki podgląd"), Cmd::QuickLook, Some((Key::space, PLAIN))),
        ("parent", t!("На уровень вверх", "Up one folder", ja: "上のフォルダーへ", pt: "Subir uma pasta", zh: "返回上级文件夹", tw: "移至上一層資料夾", uk: "На рівень угору", es: "Subir una carpeta", fr: "Dossier parent", de: "Übergeordneter Ordner", tr: "Üst klasör", ar: "الصعود مجلدًا واحدًا", pl: "Folder wyżej"), Cmd::Up, Some((Key::Up, ALT))),
        ("back", t!("Назад", "Back", ja: "戻る", pt: "Voltar", zh: "后退", tw: "上一頁", uk: "Назад", es: "Atrás", fr: "Précédent", de: "Zurück", tr: "Geri", ar: "رجوع", pl: "Wstecz"), Cmd::Back, Some((Key::Left, ALT))),
        ("forward", t!("Вперёд", "Forward", ja: "進む", pt: "Avançar", zh: "前进", tw: "下一頁", uk: "Уперед", es: "Adelante", fr: "Suivant", de: "Vorwärts", tr: "İleri", ar: "إلى الأمام", pl: "Dalej"), Cmd::Forward, Some((Key::Right, ALT))),
        ("properties", t!("Свойства", "Properties", ja: "プロパティ", pt: "Propriedades", zh: "属性", tw: "內容", uk: "Властивості", es: "Propiedades", fr: "Propriétés", de: "Eigenschaften", tr: "Özellikler", ar: "خصائص", pl: "Właściwości"), Cmd::Properties, Some((Key::Return, ALT))),
        ("fullscreen", t!("Во весь экран", "Fullscreen", ja: "全画面表示", pt: "Tela cheia", zh: "全屏", tw: "全螢幕", uk: "На весь екран", es: "Pantalla completa", fr: "Plein écran", de: "Vollbild", tr: "Tam ekran", ar: "ملء الشاشة", pl: "Pełny ekran"), Cmd::Fullscreen, Some((Key::F11, PLAIN))),
        ("terminal", super::names::terminal(), Cmd::Terminal, None),
    ]
    .into_iter()
    .map(|(id, name, cmd, usual)| Action { id, name, cmd, usual })
    .collect()
}

thread_local!(static NOW: RefCell<Option<Rc<Keys>>> = const { RefCell::new(None) });
pub fn now() -> Rc<Keys> {
    NOW.with_borrow_mut(|n| n.get_or_insert_with(|| Rc::new(store::load(FILE))).clone())
}
/// `None` gives the usual keys back.
pub fn set(id: &str, to: Option<Press>) {
    let mut all = (*now()).clone();
    match to {
        Some(p) => all.insert(id.into(), write(p)),
        None => all.remove(id),
    };
    keep(all);
}
pub fn forget() {
    keep(Keys::new());
}
fn keep(all: Keys) {
    store::save(FILE, &all);
    NOW.set(Some(Rc::new(all)));
}

/// The keys of an action now, as a menu shows them.
pub fn of(id: &str) -> String {
    let own = now();
    actions().iter().find(|a| a.id == id).and_then(|a| has(&own, a)).map(said).unwrap_or_default()
}
fn has(own: &Keys, a: &Action) -> Option<Press> {
    own.get(a.id).map_or(a.usual, |w| own_key(w).or(a.usual))
}

/// What the file says, which somebody can have written by hand: a plain letter must not delete anything.
fn own_key(word: &str) -> Option<Press> {
    read(word).filter(|p| fits(*p))
}
/// Whether nobody needs these keys to type or to go through the files.
fn fits((key, mods): Press) -> bool {
    let alone = (Key::F1..=Key::F12).contains(&key) || matches!(key, Key::Delete | Key::Insert);
    let walks = matches!(key, Key::Up | Key::Down | Key::Left | Key::Right | Key::Home | Key::End | Key::space) && !mods.contains(ALT);
    (alone || mods.intersects(CTRL | ALT)) && !walks && key != Key::Escape
}

/// What a key does. An action with keys of its own no longer hears the usual ones.
pub fn cmd(own: &Keys, key: Key, mods: M, at: Focus) -> Option<Cmd> {
    if own.is_empty() {
        return keys::cmd(key, mods, at);
    }
    let all = actions();
    let got = clean(key, mods);
    let changed = |a: &&Action| own.get(a.id).is_some_and(|w| own_key(w).is_some());
    if at != Focus::Typing || !keys::stays(got.0, got.1) {
        if let Some(a) = all.iter().filter(changed).find(|a| has(own, a) == Some(got)) {
            return Some(a.cmd.clone());
        }
    }
    keys::cmd(key, mods, at).filter(|c| !all.iter().filter(changed).any(|a| a.cmd == *c))
}

/// Why an action cannot have these keys.
#[derive(Debug, PartialEq)]
pub enum No {
    /// They would be missing where somebody types or goes through the files.
    Unfit,
    /// Something else has them, with its name if it is in the list.
    Taken(Option<&'static str>),
}
pub fn may(own: &Keys, id: &str, p: Press) -> Result<(), No> {
    let (key, mods) = p;
    if !fits(p) {
        return Err(No::Unfit);
    }
    let all = actions();
    if let Some(a) = all.iter().find(|a| a.id != id && has(own, a) == Some(p)) {
        return Err(No::Taken(Some(a.name)));
    }
    // A second key of an action in the list, such as F3, is free as soon as the action has others.
    match cmd(own, key, mods, Focus::Files) {
        Some(c) if !all.iter().any(|a| a.id == id && a.cmd == c) => Err(No::Taken(all.iter().find(|a| a.cmd == c).map(|a| a.name))),
        _ => Ok(()),
    }
}

/// The same key with and without Shift, and on both parts of the keyboard.
pub fn clean(key: Key, mods: M) -> Press {
    let key = match key.to_lower() {
        Key::ISO_Left_Tab => Key::Tab,
        Key::KP_Enter => Key::Return,
        Key::KP_Delete => Key::Delete,
        k => k,
    };
    (key, mods & (CTRL | ALT | SHIFT))
}
const MODS: [(M, &str); 3] = [(CTRL, "Ctrl+"), (ALT, "Alt+"), (SHIFT, "Shift+")];
fn write((key, mods): Press) -> String {
    let name = key.name().unwrap_or_default();
    MODS.iter().filter(|m| mods.contains(m.0)).map(|m| m.1).chain([name.as_str()]).collect()
}
fn read(mut word: &str) -> Option<Press> {
    let mut mods = PLAIN;
    for (m, name) in MODS {
        if let Some(rest) = word.strip_prefix(name) {
            mods |= m;
            word = rest;
        }
    }
    Key::from_name(word).map(|k| clean(k, mods))
}
pub fn said((key, mods): Press) -> String {
    let name = match key {
        Key::Up => "↑".into(),
        Key::Down => "↓".into(),
        Key::Left => "←".into(),
        Key::Right => "→".into(),
        Key::Delete => "Del".into(),
        Key::Return => "Enter".into(),
        Key::space => t!("Пробел", "Space", de: "Leertaste", es: "Espacio", fr: "Espace", pl: "Spacja").into(),
        k => match k.to_unicode().filter(|c| !c.is_control() && !c.is_whitespace()) {
            Some(c) => c.to_uppercase().to_string(),
            None => k.name().unwrap_or_default().to_string(),
        },
    };
    MODS.iter().filter(|m| mods.contains(m.0)).map(|m| m.1).chain([name.as_str()]).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn own(all: &[(&str, &str)]) -> Keys {
        all.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect()
    }

    #[test]
    fn the_list_says_what_the_keys_do() {
        for a in actions() {
            if let Some((k, m)) = a.usual {
                assert_eq!(keys::cmd(k, m, Focus::Files), Some(a.cmd.clone()), "{}", a.id);
                assert_eq!(read(&write((k, m))), Some((k, m)), "{}", a.id);
            }
        }
        assert_eq!([said((Key::t, CTRL_SHIFT)), said((Key::Left, ALT)), said((Key::Delete, PLAIN)), said((Key::F2, PLAIN))], ["Ctrl+Shift+T", "Alt+←", "Del", "F2"]);
    }
    #[test]
    fn changed_keys_take_the_place_of_the_usual_ones() {
        let o = own(&[("search", "Ctrl+e"), ("terminal", "F12"), ("rename", "nonsense")]);
        let does = |k, m| cmd(&o, k, m, Focus::Files);
        assert_eq!(does(Key::E, CTRL | M::LOCK_MASK), Some(Cmd::Search), "with Caps Lock");
        assert_eq!((does(Key::f, CTRL), does(Key::F3, PLAIN)), (None, None), "both usual ones are free");
        assert_eq!(does(Key::F12, PLAIN), Some(Cmd::Terminal));
        assert_eq!(does(Key::F2, PLAIN), Some(Cmd::Rename), "a line that makes no sense changes nothing");
        assert_eq!(does(Key::t, CTRL), Some(Cmd::NewTab));
        assert_eq!(cmd(&own(&[("search", "Ctrl+d")]), Key::d, CTRL, Focus::Typing), None, "a field keeps its own keys");
    }
    #[test]
    fn a_plain_letter_in_the_file_deletes_nothing() {
        for (word, key) in [("a", Key::a), ("Shift+a", Key::a), ("Escape", Key::Escape), ("Return", Key::Return), ("Down", Key::Down)] {
            let o = own(&[("delete", word)]);
            let mods = if word.starts_with("Shift") { SHIFT } else { PLAIN };
            assert_ne!(cmd(&o, key, mods, Focus::Files), Some(Cmd::Trash), "{word}");
            assert_eq!(cmd(&o, Key::Delete, PLAIN, Focus::Files), Some(Cmd::Trash), "{word}");
        }
    }
    #[test]
    fn no_key_gets_lost() {
        let none = Keys::new();
        let may = |o: &Keys, id, k, m| super::may(o, id, (k, m));
        assert_eq!(may(&none, "search", Key::e, CTRL), Ok(()));
        assert_eq!(may(&none, "search", Key::F3, PLAIN), Ok(()), "its second key");
        assert_eq!(may(&none, "search", Key::c, CTRL), Err(No::Taken(None)), "copying");
        assert_eq!(may(&none, "search", Key::F2, PLAIN), Err(No::Taken(actions().iter().find(|a| a.id == "rename").map(|a| a.name))));
        assert_eq!(may(&own(&[("rename", "F8")]), "search", Key::F2, PLAIN), Ok(()), "free by now");
        for (k, m) in [(Key::a, PLAIN), (Key::a, SHIFT), (Key::Down, PLAIN), (Key::Down, CTRL), (Key::Escape, CTRL), (Key::Return, PLAIN)] {
            assert_eq!(may(&none, "search", k, m), Err(No::Unfit), "{k:?}");
        }
    }
}
