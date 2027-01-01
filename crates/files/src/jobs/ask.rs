//! The questions: what to do with a name that is taken, with something that failed, with a password, and before deleting.
use super::parts::{self, label, lines, short};
use gtk::prelude::*;
use smooth_fs::ops::{Answer, Question, Trouble};
use smooth_fs::{prefs, Entry};
use smooth_kit::dialog::{self, Kind};
use smooth_kit::{async_channel, fmt, gtk, t, tf};
use std::cell::RefCell;

/// Before something goes to the trash (if the settings say so) or is gone for good. `true` is yes.
pub async fn may_delete(parent: &gtk::Window, files: &[Entry], forever: bool) -> bool {
    if files.is_empty() || (!forever && !prefs::settings().ask_before_trash) {
        return !files.is_empty();
    }
    yes(parent, &deleting(files, forever), if forever { Kind::Danger } else { Kind::Primary }).await
}
/// Before the trash is emptied. `n` is how many things are in it.
pub async fn may_empty(parent: &gtk::Window, n: usize) -> bool {
    yes(parent, &tf!("Очистить корзину ({})? Это нельзя отменить.", "Empty the trash ({} item(s))? This cannot be undone.", ar: "إفراغ سلة المحذوفات ({} عنصر)؟ لا يمكن التراجع عن هذا الإجراء.", ja: "ごみ箱を空にしますか ({} 個)? 元に戻せません。", pt: "Esvaziar a Lixeira ({} item(ns))? Isso não pode ser desfeito.", zh: "清空回收站（{} 个项目）？此操作无法撤消。", es: "¿Vaciar la Papelera de reciclaje ({} elemento(s))? No se puede deshacer.", de: "Papierkorb leeren ({} Elemente)? Das kann nicht rückgängig gemacht werden.", fr: "Vider la Corbeille ({} élément(s)) ? Cette action est irréversible.", tr: "Geri Dönüşüm Kutusu boşaltılsın mı ({} öğe)? Bu işlem geri alınamaz.", tw: "確定要清理資源回收筒（{} 個項目）嗎？此動作無法復原。", uk: "Очистити Кошик ({})? Цю дію неможливо скасувати.", pl: "Opróżnić Kosz (elementy: {})? Tego nie można cofnąć.", n), Kind::Danger).await
}
async fn yes(parent: &gtk::Window, text: &str, kind: Kind) -> bool {
    parts::sheet();
    let (win, body) = dialog::window(
        parent,
        t!("Удаление файлов", "Delete files", ar: "حذف الملف", ja: "ファイルの削除", pt: "Excluir arquivo", zh: "删除文件", es: "Eliminar archivo", de: "Datei löschen", fr: "Supprimer le fichier", tr: "Dosyayı sil", tw: "刪除檔案", ko: "파일 삭제", uk: "Видалення файлу", pl: "Usuwanie pliku"),
        420,
    );
    body.append(&lines(text, &["dim"]));
    let (yes, no) = (
        t!("Да", "Yes", ar: "نعم", ja: "はい", pt: "Sim", zh: "是", cs: "Ano", es: "Sí", de: "Ja", fr: "Oui", tr: "Evet", tw: "是", ko: "예", uk: "Так", pl: "Tak"),
        t!("Нет", "No", ar: "لا", ja: "いいえ", pt: "Não", zh: "否", cs: "Ne", es: "No", de: "Nein", fr: "Non", tr: "Hayır", tw: "否", ko: "아니요", uk: "Ні", pl: "Nie"),
    );
    let class = if kind == Kind::Danger { "danger" } else { "primary" };
    pick(&win, &body, vec![(parts::button(yes, Some(class)), yes, true), (parts::button(no, None), no, false)], 0, false).await
}
fn deleting(files: &[Entry], forever: bool) -> String {
    match (files, forever) {
        ([e], false) => {
            tf!("Переместить «{}» в корзину?", "Are you sure you want to move \"{}\" to the trash?", ar: "هل أنت متأكد أنك تريد نقل \"{}\" إلى سلة المحذوفات؟", ja: "「{}」をごみ箱に移動しますか?", pt: "Tem certeza de que deseja mover \"{}\" para a Lixeira?", zh: "确实要把“{}”移到回收站吗？", es: "¿Seguro que quieres mover \"{}\" a la Papelera de reciclaje?", de: "Möchten Sie \"{}\" wirklich in den Papierkorb verschieben?", fr: "Voulez-vous vraiment placer « {} » dans la Corbeille ?", tr: "\"{}\" öğesini Geri Dönüşüm Kutusu'na taşımak istediğinizden emin misiniz?", tw: "確定要將「{}」移至資源回收筒嗎？", ko: "\"{}\"을(를) 휴지통으로 이동하시겠습니까?", uk: "Перемістити «{}» до Кошика?", pl: "Czy na pewno chcesz przenieść „{}” do Kosza?", e.name)
        }
        ([e], true) => {
            tf!("Вы действительно хотите безвозвратно удалить «{}»?", "Are you sure you want to permanently delete \"{}\"?", ar: "هل أنت متأكد أنك تريد حذف \"{}\" نهائيًا؟", ja: "「{}」を完全に削除してもよろしいですか?", pt: "Tem certeza de que deseja excluir \"{}\" permanentemente?", zh: "确实要永久删除“{}”吗？", es: "¿Seguro que quieres eliminar \"{}\" de forma permanente?", de: "Möchten Sie \"{}\" wirklich endgültig löschen?", fr: "Voulez-vous vraiment supprimer définitivement « {} » ?", tr: "\"{}\" öğesini kalıcı olarak silmek istediğinizden emin misiniz?", tw: "確定要永久刪除「{}」嗎？", ko: "\"{}\"을(를) 영구적으로 삭제하시겠습니까?", uk: "Ви дійсно хочете назавжди видалити «{}»?", pl: "Czy na pewno chcesz trwale usunąć „{}”?", e.name)
        }
        (_, false) => {
            tf!("Переместить эти элементы ({}) в корзину?", "Are you sure you want to move these {} items to the trash?", ar: "هل أنت متأكد أنك تريد نقل هذه العناصر الـ{} إلى سلة المحذوفات؟", ja: "これらの {} 個の項目をごみ箱に移動しますか?", pt: "Tem certeza de que deseja mover estes {} itens para a Lixeira?", zh: "确实要把这 {} 个项目移到回收站吗？", es: "¿Seguro que quieres mover estos {} elementos a la Papelera de reciclaje?", de: "Möchten Sie diese {} Elemente wirklich in den Papierkorb verschieben?", fr: "Voulez-vous vraiment placer ces {} éléments dans la Corbeille ?", tr: "Bu {} öğeyi Geri Dönüşüm Kutusu'na taşımak istediğinizden emin misiniz?", tw: "確定要將這 {} 個項目移至資源回收筒嗎？", ko: "이 {}개 항목을 휴지통으로 이동하시겠습니까?", uk: "Перемістити ці елементи ({}) до Кошика?", pl: "Czy na pewno chcesz przenieść te elementy ({}) do Kosza?", files.len())
        }
        (_, true) => {
            tf!("Вы действительно хотите безвозвратно удалить эти элементы ({})?", "Are you sure you want to permanently delete these {} items?", ar: "هل أنت متأكد أنك تريد حذف هذه العناصر الـ{} نهائيًا؟", ja: "これらの {} 個の項目を完全に削除してもよろしいですか?", pt: "Tem certeza de que deseja excluir estes {} itens permanentemente?", zh: "确定要永久删除这 {} 个项目吗？", es: "¿Seguro que quieres eliminar estos {} elementos de forma permanente?", de: "Möchten Sie diese {} Elemente wirklich endgültig löschen?", fr: "Voulez-vous vraiment supprimer définitivement ces {} éléments ?", tr: "Bu {} öğeyi kalıcı olarak silmek istediğinizden emin misiniz?", tw: "確定要永久刪除這 {} 個項目嗎？", ko: "이 {}개 항목을 영구적으로 삭제하시겠습니까?", uk: "Ви дійсно хочете назавжди видалити ці елементи ({})?", pl: "Czy na pewno chcesz trwale usunąć te elementy ({})?", files.len())
        }
    }
}

/// Shows the question of a job. Gives back the answer, and whether it holds for all that come.
pub(super) async fn question(parent: &gtk::Window, q: &Question, slot: &Slot) -> (Answer, bool) {
    match &q.trouble {
        Trouble::Exists { old } => exists((parent, slot), &q.item, old, q.more).await,
        Trouble::Failed { why, admin } => failed((parent, slot), &q.item, why, *admin, q.more).await,
        Trouble::Password { wrong } => password((parent, slot), &q.item, *wrong).await,
    }
}
/// The question a job has open. Closing it stops the job.
pub(super) type Slot = RefCell<Option<gtk::Window>>;
type On<'a> = (&'a gtk::Window, &'a Slot);

/// The answers a taken name has, from left to right. The second number is the one Enter stands for: it harms nothing.
fn choices(new: &Entry, old: &Entry) -> (Vec<Answer>, usize) {
    if new.folder && old.folder {
        (vec![Answer::Merge, Answer::Replace, Answer::KeepBoth, Answer::Skip], 3)
    } else {
        (vec![Answer::Replace, Answer::KeepBoth, Answer::Skip], 2)
    }
}
fn said(a: &Answer) -> &'static str {
    match a {
        Answer::Replace | Answer::ReplaceOlder => {
            t!("Заменить", "Replace", ar: "استبدال", ja: "置き換える", pt: "Substituir", zh: "替换", cs: "Nahradit", es: "Reemplazar", de: "Ersetzen", fr: "Remplacer", tr: "Değiştir", tw: "取代", ko: "바꾸기", uk: "Замінити", pl: "Zastąp")
        }
        Answer::KeepBoth => {
            t!("Оставить оба", "Keep both", de: "Beide behalten", es: "Conservar ambos", fr: "Conserver les deux", pt: "Manter ambos", it: "Mantieni entrambi", uk: "Залишити обидва", pl: "Zachowaj oba", ja: "両方を保持", zh: "保留两者", tw: "保留兩者")
        }
        Answer::Merge => t!("Объединить", "Merge", de: "Zusammenführen", es: "Combinar", fr: "Fusionner", pt: "Mesclar", it: "Unisci", uk: "Об’єднати", pl: "Scal", ja: "統合", zh: "合并", tw: "合併"),
        Answer::Skip => {
            t!("Пропустить", "Skip", ar: "تخطي", ja: "スキップ", pt: "Ignorar", zh: "跳过", cs: "Přeskočit", es: "Omitir", de: "Überspringen", fr: "Ignorer", tr: "Atla", tw: "略過", ko: "건너뛰기", uk: "Пропустити", pl: "Pomiń")
        }
        Answer::Retry => {
            t!("Повторить", "Retry", ar: "إعادة المحاولة", ja: "再試行", pt: "Tentar de novo", zh: "重试", cs: "Zkusit znovu", es: "Reintentar", de: "Wiederholen", fr: "Réessayer", tr: "Yeniden dene", tw: "重試", ko: "다시 시도", uk: "Повторити", pl: "Ponów")
        }
        Answer::Admin => {
            t!("С правами администратора", "As administrator", de: "Als Administrator", es: "Como administrador", fr: "En tant qu’administrateur", pt: "Como administrador", it: "Come amministratore", uk: "З правами адміністратора", pl: "Jako administrator", ja: "管理者として", zh: "以管理员身份", tw: "以系統管理員身分")
        }
        Answer::Password(_) => t!("ОК", "OK", ar: "موافق", ja: "OK", pt: "OK", zh: "确定", es: "Aceptar", tw: "確定", uk: "ОК", de: "In Ordnung", pl: "OK"),
        Answer::Stop => parts::cancel(),
    }
}

async fn exists(on: On<'_>, new: &Entry, old: &Entry, more: bool) -> (Answer, bool) {
    let title = if old.folder {
        t!("Папка уже существует", "Folder already exists", de: "Ordner ist bereits vorhanden", es: "La carpeta ya existe", fr: "Le dossier existe déjà", pt: "A pasta já existe", it: "La cartella esiste già", uk: "Папка вже існує", pl: "Folder już istnieje", ja: "フォルダーは既に存在します", zh: "文件夹已存在", tw: "資料夾已存在")
    } else {
        t!("Файл уже существует", "File already exists", ar: "الملف موجود مسبقًا", ja: "ファイルは既に存在します", pt: "O arquivo já existe", zh: "文件已存在", cs: "Soubor již existuje", es: "El archivo ya existe", de: "Datei ist bereits vorhanden", fr: "Le fichier existe déjà", tr: "Dosya zaten var", tw: "檔案已存在", ko: "파일이 이미 있습니다", uk: "Файл уже існує", pl: "Plik już istnieje")
    };
    let (win, body) = window(on, title, 484);
    body.append(&short(&old.name, &["dim"]));
    let both = gtk::Box::builder().spacing(12).homogeneous(true).build();
    both.append(&side(t!("Уже в папке", "In the folder now", de: "Jetzt im Ordner", es: "Ya en la carpeta", fr: "Déjà dans le dossier", pt: "Já na pasta", it: "Già nella cartella", uk: "Вже в папці", pl: "Już w folderze", ja: "フォルダー内の項目", zh: "文件夹中已有", tw: "資料夾中已有"), old, new));
    both.append(&side(
        t!("Новый", "The new one", de: "Neu", es: "El nuevo", fr: "Le nouveau", pt: "O novo", it: "Il nuovo", uk: "Новий", pl: "Nowy", ja: "新しい項目", zh: "新的", tw: "新的"),
        new,
        old,
    ));
    body.append(&both);
    let all = check(
        &body,
        more,
        t!("Применить ко всем оставшимся конфликтам", "Apply to all remaining conflicts", ar: "تطبيق على كل التعارضات المتبقية", ja: "残りの競合すべてに適用", pt: "Aplicar a todos os conflitos restantes", zh: "应用于所有剩余冲突", cs: "Použít pro všechny zbývající konflikty", es: "Aplicar a todos los conflictos restantes", de: "Auf alle verbleibenden Konflikte anwenden", fr: "Appliquer à tous les conflits restants", tr: "Kalan tüm çakışmalara uygula", tw: "套用至所有剩餘衝突", ko: "남은 모든 충돌에 적용", uk: "Застосувати до всіх решти конфліктів", pl: "Zastosuj do wszystkich pozostałych konfliktów"),
    );
    let older = check(
        &body,
        more && !old.folder,
        t!("Заменять только более старые", "Replace only what is older", de: "Nur Älteres ersetzen", es: "Reemplazar solo lo más antiguo", fr: "Remplacer seulement les plus anciens", pt: "Substituir somente o mais antigo", it: "Sostituisci solo i più vecchi", uk: "Замінювати лише старіші", pl: "Zastępuj tylko starsze", ja: "古いものだけを置き換える", zh: "仅替换较旧的", tw: "僅取代較舊的"),
    );
    // Older than what? That only makes sense for all of them.
    if let (Some(all), Some(older)) = (&all, &older) {
        older.set_margin_start(26);
        all.bind_property("active", older, "sensitive").sync_create().build();
    }
    let (mut list, enter) = choices(new, old);
    list.push(Answer::Stop);
    let a = answer(&win, &body, &list, enter).await;
    let all = all.is_some_and(|c| c.is_active());
    if a == Answer::Replace && all && older.is_some_and(|c| c.is_active()) {
        (Answer::ReplaceOlder, true)
    } else {
        (a, all)
    }
}
/// One of the two that want the name: how it looks, and what it has more of than the other in bold.
fn side(head: &str, e: &Entry, other: &Entry) -> gtk::Box {
    let card = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(4).build();
    card.add_css_class("card");
    let inner = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(4).margin_top(12).margin_bottom(12).margin_start(12).margin_end(12).build();
    inner.append(&label(head, &["strong"]));
    let pic = parts::picture(e, 96);
    pic.set_margin_top(6);
    pic.set_margin_bottom(6);
    inner.append(&pic);
    let more = |text: String, on: bool| inner.append(&label(&text, if on { &["small", "strong"] } else { &["small", "dim"] }));
    if !e.folder {
        more(fmt::size(e.size), e.size > other.size);
    }
    if e.modified != 0 {
        more(fmt::friendly(e.modified), e.modified > other.modified);
    }
    let at = e.path.parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
    inner.append(&short(&at, &["small", "dim"]));
    card.append(&inner);
    card
}

async fn failed(on: On<'_>, e: &Entry, why: &str, admin: bool, more: bool) -> (Answer, bool) {
    let title = tf!("Не получилось: «{}»", "This did not work with \"{}\"", de: "Das ging nicht mit „{}“", es: "No se pudo con «{}»", fr: "Échec avec « {} »", pt: "Não deu certo com \"{}\"", it: "Non riuscito con \"{}\"", uk: "Не вдалося: «{}»", pl: "Nie udało się z „{}”", ja: "「{}」を処理できませんでした", zh: "无法处理“{}”", tw: "無法處理「{}」", e.name);
    let (win, body) = window(on, &title, 484);
    if !why.is_empty() {
        body.append(&lines(why, &[]));
    }
    body.append(&short(&e.path.to_string_lossy(), &["dim"]));
    let all = check(
        &body,
        more,
        t!("Так же для всех остальных", "Do the same for all others", de: "Für alle weiteren ebenso", es: "Hacer lo mismo con los demás", fr: "Faire de même pour tous les autres", pt: "Fazer o mesmo com os demais", it: "Fai lo stesso per tutti gli altri", uk: "Так само для всіх інших", pl: "Tak samo dla pozostałych", ja: "残りすべてに適用", zh: "对其余项目执行相同操作", tw: "對其餘項目執行相同操作"),
    );
    let mut list = vec![Answer::Retry, Answer::Skip, Answer::Stop];
    if admin {
        list.insert(0, Answer::Admin);
    }
    let a = answer(&win, &body, &list, 0).await;
    // To try again helps one file at a time.
    let all = a != Answer::Retry && all.is_some_and(|c| c.is_active());
    (a, all)
}

async fn password(on: On<'_>, e: &Entry, wrong: bool) -> (Answer, bool) {
    let title = t!("Архив защищён паролем", "This archive has a password", de: "Dieses Archiv hat ein Kennwort", es: "Este archivo tiene contraseña", fr: "Cette archive a un mot de passe", pt: "Este arquivo tem senha", it: "Questo archivio ha una password", uk: "Архів захищено паролем", pl: "To archiwum ma hasło", ja: "このアーカイブにはパスワードがあります", zh: "此压缩文件有密码", tw: "此壓縮檔有密碼");
    let (win, body) = window(on, title, 420);
    body.append(&short(&e.name, &["dim"]));
    let field = gtk::PasswordEntry::builder().show_peek_icon(true).activates_default(true).build();
    body.append(&field);
    if wrong {
        body.append(&label(t!("Неверный пароль", "The password is wrong", de: "Das Kennwort ist falsch", es: "La contraseña no es correcta", fr: "Le mot de passe est incorrect", pt: "A senha está incorreta", it: "La password è errata", uk: "Неправильний пароль", pl: "Hasło jest nieprawidłowe", ja: "パスワードが正しくありません", zh: "密码错误", tw: "密碼錯誤"), &["bad"]));
    }
    let n = dialog::answer(&win, &body, &[(parts::cancel(), Kind::Plain), (said(&Answer::Password(String::new())), Kind::Primary)]).await;
    if n == Some(1) {
        (Answer::Password(field.text().into()), true)
    } else {
        (Answer::Stop, true)
    }
}

fn window((parent, slot): On, title: &str, w: i32) -> (gtk::Window, gtk::Box) {
    let (win, body) = dialog::window(parent, title, w);
    // Work goes on for hours: the other windows can be used while a question waits.
    win.set_modal(false);
    slot.replace(Some(win.clone()));
    (win, body)
}
fn check(body: &gtk::Box, show: bool, text: &str) -> Option<gtk::CheckButton> {
    show.then(|| {
        let c = gtk::CheckButton::with_label(text);
        body.append(&c);
        c
    })
}
/// The first button stands out, Enter takes the one at `enter`. Closing the window stops the job.
async fn answer(win: &gtk::Window, body: &gtk::Box, list: &[Answer], enter: usize) -> Answer {
    let button = |(i, a): (usize, &Answer)| {
        let b = if *a == Answer::Admin { parts::signed("shield", said(a)) } else { parts::button(said(a), None) };
        if i == 0 {
            b.add_css_class("primary");
        }
        (b, said(a), a.clone())
    };
    pick(win, body, list.iter().enumerate().map(button).collect(), enter, Answer::Stop).await
}
/// Puts the buttons below and waits for one of them. `closed` is what it means when the window is closed.
async fn pick<T: Clone + 'static>(win: &gtk::Window, body: &gtk::Box, buttons: Vec<(gtk::Button, &str, T)>, enter: usize, closed: T) -> T {
    let (tx, rx) = async_channel::bounded(1);
    for (b, _, a) in &buttons {
        let (tx, w, a) = (tx.clone(), win.downgrade(), a.clone());
        b.connect_clicked(move |_| {
            let _ = tx.try_send(a.clone());
            w.upgrade().iter().for_each(|w| w.close());
        });
    }
    body.append(&parts::foot(&buttons.iter().map(|b| &b.0).collect::<Vec<_>>()));
    let end = closed.clone();
    win.connect_close_request(move |_| {
        let _ = tx.try_send(end.clone());
        gtk::glib::Propagation::Proceed
    });
    parts::keys(win, &buttons.iter().map(|(b, name, _)| (name.to_string(), b.clone())).collect::<Vec<_>>());
    win.set_default_widget(Some(&buttons[enter].0));
    win.set_focus_visible(true);
    gtk::prelude::GtkWindowExt::set_focus(win, Some(&buttons[enter].0));
    win.present();
    rx.recv().await.unwrap_or(closed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(name: &str, folder: bool) -> Entry {
        Entry { name: name.into(), folder, ..Entry::default() }
    }

    #[test]
    fn the_question_names_one_file_and_counts_several() {
        let v = [file("a.txt", false), file("b.txt", false)];
        assert_eq!(deleting(&v[..1], false), "Are you sure you want to move \"a.txt\" to the trash?");
        assert_eq!(deleting(&v, true), "Are you sure you want to permanently delete these 2 items?");
    }
    #[test]
    fn enter_never_replaces_anything() {
        for (a, b) in [(false, false), (true, false), (false, true), (true, true)] {
            let (list, enter) = choices(&file("a", a), &file("a", b));
            assert_eq!(list[enter], Answer::Skip);
            assert_eq!(list.contains(&Answer::Merge), a && b);
        }
    }
}
