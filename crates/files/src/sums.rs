//! Sums of a file, compared with the one on the clipboard.
use crate::jobs::parts::{self, lines, short};
use gtk::prelude::*;
use smooth_fs::checksum::{self, Kind};
use smooth_fs::{Cancel, Entry};
use smooth_kit::{async_channel, dialog, glib, gtk, icon, t, task};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

/// A file that is done within this time shows its sum at once, without a bar before.
const QUIET: Duration = Duration::from_millis(400);
/// The one most sites give comes first.
const KINDS: [Kind; 4] = [Kind::Sha256, Kind::Sha1, Kind::Sha512, Kind::Md5];

/// What the window says below a sum.
#[derive(Debug, PartialEq)]
enum Verdict {
    Same,
    Other,
    /// There is none of this kind to compare with.
    Nothing,
}
fn verdict(sum: &str, clip: Option<&str>) -> Verdict {
    match clip {
        Some(c) if c.len() == sum.len() => {
            if c.eq_ignore_ascii_case(sum) {
                Verdict::Same
            } else {
                Verdict::Other
            }
        }
        _ => Verdict::Nothing,
    }
}

struct Sums {
    file: Entry,
    at: Cell<usize>,
    /// Those that are known, in the order of `KINDS`.
    known: RefCell<[Option<Result<String, String>>; 4]>,
    clip: RefCell<Option<String>>,
    stop: RefCell<Cancel>,
    sum: gtk::Label,
    sign: gtk::Label,
    says: gtk::Label,
    clipboard: gtk::Label,
    bar: gtk::ProgressBar,
    copy: gtk::Button,
}

pub fn open(parent: &gtk::Window, file: Entry) {
    parts::sheet();
    let (win, body) = dialog::window(
        parent,
        t!("Контрольная сумма", "Checksum", de: "Prüfsumme", es: "Suma de comprobación", fr: "Somme de contrôle", pt: "Soma de verificação", it: "Checksum", uk: "Контрольна сума", pl: "Suma kontrolna", ja: "チェックサム", zh: "校验和", tw: "總和檢查碼"),
        520,
    );
    body.append(&short(&file.name, &["dim"]));
    let sum = lines("", &["sum"]);
    sum.set_selectable(true);
    sum.set_focusable(false);
    sum.set_wrap_mode(gtk::pango::WrapMode::Char);
    sum.set_valign(gtk::Align::Start);
    sum.set_height_request(36);
    let (sign, says, clipboard) = (icon::label("checkmark_circle", 20), lines("", &[]), lines("", &["dim", "small"]));
    sign.set_valign(gtk::Align::Start);
    clipboard.set_wrap_mode(gtk::pango::WrapMode::Char);
    let bar = gtk::ProgressBar::new();
    bar.add_css_class("job");
    let (copy, close) = (
        parts::button(
            t!("Копировать", "Copy", ar: "نسخ", ja: "コピー", pt: "Copiar", zh: "复制", es: "Copiar", de: "Kopieren", fr: "Copier", tr: "Kopyala", tw: "複製", ko: "복사", uk: "Копіювати", pl: "Kopiuj"),
            None,
        ),
        parts::button(parts::close(), Some("primary")),
    );
    let s = Rc::new(Sums { file, at: Cell::new(0), known: RefCell::default(), clip: RefCell::default(), stop: RefCell::default(), sum, sign, says, clipboard, bar, copy });
    let slot = gtk::Box::new(gtk::Orientation::Vertical, 0);
    body.append(&slot);
    body.append(&s.sum);
    body.append(&s.bar);
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    row.append(&s.sign);
    row.append(&s.says);
    body.append(&row);
    body.append(&s.clipboard);
    body.append(&parts::foot(&[&s.copy, &close]));
    let me = Rc::downgrade(&s);
    s.copy.connect_clicked(move |b| {
        if let Some(s) = me.upgrade() {
            b.clipboard().set_text(&s.sum.text());
        }
    });
    let me = win.downgrade();
    close.connect_clicked(move |_| me.upgrade().iter().for_each(|w| w.close()));
    // Enter must not copy over the sum that is compared.
    win.set_default_widget(Some(&close));
    let me = s.clone();
    win.connect_close_request(move |_| {
        me.stop.borrow().cancel();
        glib::Propagation::Proceed
    });
    s.show();
    win.present();
    gtk::prelude::GtkWindowExt::set_focus(&win, Some(&close));
    let board = win.clipboard();
    task::spawn(async move {
        let text = board.read_text_future().await.ok().flatten().map(|t| t.trim().to_string());
        let kind = text.as_deref().and_then(checksum::kind_of);
        s.clip.replace(text.filter(|_| kind.is_some()));
        let at = kind.and_then(|k| KINDS.iter().position(|n| *n == k)).unwrap_or(0);
        let me = Rc::downgrade(&s);
        slot.append(&parts::modes(&KINDS.map(Kind::name), at, move |i| me.upgrade().iter().for_each(|s| s.turn(i))));
        s.turn(at);
    });
}

impl Sums {
    fn turn(self: &Rc<Sums>, at: usize) {
        self.stop.borrow().cancel();
        self.at.set(at);
        self.show();
        if self.known.borrow()[at].is_some() {
            return;
        }
        let stop = Cancel::default();
        self.stop.replace(stop.clone());
        let (tx, rx) = async_channel::bounded::<u64>(1);
        let (me, path, all) = (self.clone(), self.file.path.clone(), self.file.size.max(1));
        let bar = self.bar.clone();
        bar.set_fraction(0.0);
        glib::timeout_add_local_once(QUIET, {
            let (me, stop) = (me.clone(), stop.clone());
            move || {
                if !stop.is() && me.known.borrow()[at].is_none() {
                    me.bar.set_visible(true);
                    me.says.set_text(t!("Вычисление контрольной суммы…", "Calculating the checksum…", ar: "جارٍ حساب المجموع الاختباري…", ja: "チェックサムを計算しています…", pt: "Calculando a soma de verificação…", zh: "正在计算校验和…", es: "Calculando la suma de comprobación…", de: "Prüfsumme wird berechnet…", fr: "Calcul de la somme de contrôle…", tr: "Sağlama toplamı hesaplanıyor…", tw: "正在計算總和檢查碼…", ko: "체크섬 계산 중…", uk: "Обчислення контрольної суми…", pl: "Obliczanie sumy kontrolnej…"));
                }
            }
        });
        task::spawn(async move {
            while let Ok(n) = rx.recv().await {
                bar.set_fraction((n as f64 / all as f64).min(1.0));
            }
        });
        task::spawn(async move {
            let s = stop.clone();
            let got = task::background(move || {
                checksum::sum(&path, KINDS[at], &s, &mut |n| {
                    let _ = tx.try_send(n);
                })
            })
            .await;
            if stop.is() {
                return;
            }
            stop.cancel();
            me.known.borrow_mut()[at] = Some(match got {
                Ok(Ok(sum)) => Ok(sum),
                Ok(Err(e)) => Err(e.to_string()),
                Err(_) => Err(String::new()),
            });
            me.show();
        });
    }
    fn show(&self) {
        let (known, clip) = (self.known.borrow(), self.clip.borrow());
        self.bar.set_visible(false);
        let (mut sum, mut sign, mut class, mut says, mut other) = ("", "", "dim", String::new(), String::new());
        match &known[self.at.get()] {
            None => {}
            Some(Err(why)) => {
                (sign, class) = ("error_circle", "bad");
                says = format!("{}\n{why}", t!("Не удалось вычислить контрольную сумму", "The checksum could not be calculated", ar: "تعذر حساب المجموع الاختباري", ja: "チェックサムを計算できませんでした", pt: "Não foi possível calcular a soma de verificação", zh: "无法计算校验和", es: "No se pudo calcular la suma de comprobación", de: "Die Prüfsumme konnte nicht berechnet werden", fr: "Impossible de calculer la somme de contrôle", tr: "Sağlama toplamı hesaplanamadı", tw: "無法計算總和檢查碼", ko: "체크섬을 계산할 수 없습니다", uk: "Не вдалося обчислити контрольну суму", pl: "Nie udało się obliczyć sumy kontrolnej")).trim().into();
            }
            Some(Ok(s)) => {
                sum = s;
                match verdict(s, clip.as_deref()) {
                    Verdict::Same => (sign, class, says) = ("checkmark_circle", "good", t!("Совпадает с контрольной суммой в буфере обмена", "Matches the checksum on the clipboard", ar: "يطابق المجموع الاختباري الموجود في الحافظة", ja: "クリップボードのチェックサムと一致します", pt: "Corresponde à soma de verificação na área de transferência", zh: "与剪贴板中的校验和一致", es: "Coincide con la suma de comprobación del portapapeles", de: "Stimmt mit der Prüfsumme in der Zwischenablage überein", fr: "Correspond à la somme de contrôle du Presse-papiers", tr: "Panodaki sağlama toplamıyla eşleşiyor", tw: "與剪貼簿中的總和檢查碼相符", ko: "클립보드의 체크섬과 일치합니다", uk: "Збігається з контрольною сумою в буфері обміну", pl: "Zgodna z sumą kontrolną w schowku").into()),
                    Verdict::Other => {
                        (sign, class, says) = ("warning", "bad", t!("Не совпадает с контрольной суммой в буфере обмена", "Does not match the checksum on the clipboard", ar: "لا يطابق المجموع الاختباري الموجود في الحافظة", ja: "クリップボードのチェックサムと一致しません", pt: "Não corresponde à soma de verificação na área de transferência", zh: "与剪贴板中的校验和不一致", es: "No coincide con la suma de comprobación del portapapeles", de: "Stimmt nicht mit der Prüfsumme in der Zwischenablage überein", fr: "Ne correspond pas à la somme de contrôle du Presse-papiers", tr: "Panodaki sağlama toplamıyla eşleşmiyor", tw: "與剪貼簿中的總和檢查碼不符", ko: "클립보드의 체크섬과 일치하지 않습니다", uk: "Не збігається з контрольною сумою в буфері обміну", pl: "Niezgodna z sumą kontrolną w schowku").into());
                        other = format!("{} {}", t!("В буфере обмена:", "On the clipboard:", ar: "في الحافظة:", ja: "クリップボード:", pt: "Na área de transferência:", zh: "剪贴板中：", es: "En el portapapeles:", de: "In der Zwischenablage:", fr: "Dans le Presse-papiers :", tr: "Panoda:", tw: "剪貼簿中：", ko: "클립보드:", uk: "У буфері обміну:", pl: "W schowku:"), clip.as_deref().unwrap_or_default());
                    }
                    Verdict::Nothing => says = t!("Чтобы проверить загрузку, скопируйте контрольную сумму с её сайта и выберите эту команду ещё раз.", "To check a download, copy the checksum from its site, then choose this command again.", ar: "للتحقق من تنزيل، انسخ المجموع الاختباري من موقعه، ثم اختر هذا الأمر مرة أخرى.", ja: "ダウンロードを確認するには、サイトのチェックサムをコピーしてから、このコマンドをもう一度選んでください。", pt: "Para verificar um download, copie a soma de verificação do site e escolha este comando novamente.", zh: "要检查下载的文件，请从其网站复制校验和，然后再次选择此命令。", es: "Para comprobar una descarga, copia la suma de comprobación de su sitio y vuelve a elegir este comando.", de: "Um einen Download zu prüfen, die Prüfsumme von der Website kopieren und diesen Befehl erneut wählen.", fr: "Pour vérifier un téléchargement, copiez la somme de contrôle depuis son site, puis choisissez à nouveau cette commande.", tr: "Bir indirmeyi denetlemek için sitesindeki sağlama toplamını kopyalayın, sonra bu komutu yeniden seçin.", tw: "若要檢查下載的檔案，請從其網站複製總和檢查碼，然後再次選擇此命令。", ko: "다운로드를 확인하려면 사이트에서 체크섬을 복사한 다음 이 명령을 다시 선택하세요.", uk: "Щоб перевірити завантаження, скопіюйте контрольну суму з його сайту й виберіть цю команду ще раз.", pl: "Aby sprawdzić pobrany plik, skopiuj sumę kontrolną z jego strony, a potem ponownie wybierz to polecenie.").into(),
                }
            }
        }
        self.sum.set_text(sum);
        self.copy.set_sensitive(!sum.is_empty());
        self.sign.set_visible(!sign.is_empty());
        if !sign.is_empty() {
            icon::set(&self.sign, sign, 20);
        }
        for w in [&self.sign, &self.says] {
            ["good", "bad", "dim"].iter().for_each(|c| w.remove_css_class(c));
            w.add_css_class(class);
        }
        self.says.set_text(&says);
        self.clipboard.set_text(&other);
        self.clipboard.set_visible(!other.is_empty());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_sums_of_one_kind_are_compared() {
        assert_eq!(verdict("ab12", Some("AB12")), Verdict::Same);
        assert_eq!(verdict("ab12", Some("ab13")), Verdict::Other);
        assert_eq!(verdict("ab12", Some("ab1234")), Verdict::Nothing);
        assert_eq!(verdict("ab12", None), Verdict::Nothing);
    }
}
