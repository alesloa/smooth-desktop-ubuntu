//! What the View menu can turn on beside the settings in `prefs`. Kept with `kit::store`.
use serde::{Deserialize, Serialize};
use smooth_kit::{store, t};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Extras {
    /// A box on each file, to choose many without a key.
    pub boxes: bool,
    /// Every other row of the details has another colour.
    pub stripes: bool,
    /// The name is as wide as the longest one, and the rest of the row stays empty.
    pub fitted: bool,
    /// The wheel glides.
    pub smooth: bool,
    /// Pictures in the side pane, not signs.
    pub coloured: bool,
    /// A small sign on a file says what kind it is.
    pub badges: bool,
}
impl Default for Extras {
    fn default() -> Extras {
        Extras { boxes: false, stripes: false, fitted: false, smooth: true, coloured: false, badges: false }
    }
}
const FILE: &str = "files-view.toml";

type Heard = Rc<dyn Fn(Extras)>;
thread_local! {
    static NOW: Cell<Option<Extras>> = const { Cell::new(None) };
    static ON_CHANGE: RefCell<Vec<Heard>> = const { RefCell::new(vec![]) };
}
pub fn extras() -> Extras {
    NOW.get().unwrap_or_else(|| {
        let e = store::load(FILE);
        NOW.set(Some(e));
        e
    })
}
/// Changes, keeps and tells everybody who listens.
pub fn change(f: impl FnOnce(&mut Extras)) {
    let was = extras();
    let mut e = was;
    f(&mut e);
    if e == was {
        return;
    }
    NOW.set(Some(e));
    store::save(FILE, &e);
    ON_CHANGE.with_borrow(Clone::clone).iter().for_each(|f| f(e));
}
pub fn on_change(f: impl Fn(Extras) + 'static) {
    ON_CHANGE.with_borrow_mut(|l| l.push(Rc::new(f)));
}

/// A row of the View menu: its words, its sign, and the setting behind it.
pub type Switch = (&'static str, &'static str, fn(&mut Extras) -> &mut bool);
pub fn switches() -> [Switch; 6] {
    [
        (
            t!("Флажки элементов", "Item check boxes", ja: "項目チェック ボックス", pt: "Caixas de seleção de item", zh: "项目复选框", es: "Casillas de elemento", de: "Elementkontrollkästchen", fr: "Cases à cocher des éléments", tr: "Öğe onay kutuları", tw: "項目核取方塊", ko: "항목 확인란", uk: "Прапорці елементів", ar: "مربعات اختيار العناصر", pl: "Pola wyboru elementów"),
            "checkbox_checked",
            |e| &mut e.boxes,
        ),
        (
            t!("Чередование строк", "Alternating row colors", ja: "行の背景色を交互に変える", pt: "Cores alternadas nas linhas", zh: "交替行颜色", cs: "Střídavé barvy řádků", es: "Colores de fila alternos", de: "Abwechselnde Zeilenfarben", fr: "Couleurs de ligne alternées", tr: "Değişken satır renkleri", tw: "交替列色彩", ko: "교대 행 색상", uk: "Чергування кольорів рядків", pl: "Naprzemienne kolory wierszy"),
            "navigation",
            |e| &mut e.stripes,
        ),
        (
            t!("Столбцы по ширине содержимого", "Size columns to fit", ja: "列のサイズを内容に合わせる", pt: "Dimensionar colunas para caber", zh: "将列调整为合适的大小", cs: "Přizpůsobit šířku sloupců obsahu", es: "Ajustar el tamaño de las columnas", de: "Spaltenbreite an Inhalt anpassen", fr: "Ajuster la taille des colonnes", tr: "Sütunları sığacak şekilde boyutlandır", tw: "將欄位調整為適當大小", ko: "열 크기를 내용에 맞추기", uk: "Стовпці за шириною вмісту", pl: "Dopasuj szerokość kolumn"),
            "column_triple",
            |e| &mut e.fitted,
        ),
        (
            t!("Плавная прокрутка", "Smooth scrolling", ja: "スムーズ スクロール", pt: "Rolagem suave", zh: "平滑滚动", cs: "Plynulé posouvání", es: "Desplazamiento suave", de: "Sanftes Scrollen", fr: "Défilement fluide", tr: "Yumuşak kaydırma", tw: "平滑捲動", ko: "부드러운 스크롤", uk: "Плавне прокручування", pl: "Płynne przewijanie"),
            "arrow_sort",
            |e| &mut e.smooth,
        ),
        (
            t!("Цветные значки в левой панели", "Colored icons in the left pane", ja: "左ペインに色付きアイコンを表示", pt: "Ícones coloridos no painel esquerdo", zh: "左侧窗格使用彩色图标", cs: "Barevné ikony v levém panelu", es: "Íconos de colores en el panel izquierdo", de: "Farbige Symbole im linken Bereich", fr: "Icônes en couleur dans le volet gauche", tr: "Sol bölmede renkli simgeler", tw: "左側窗格使用彩色圖示", ko: "왼쪽 창에 컬러 아이콘 표시", uk: "Кольорові значки на лівій панелі", pl: "Kolorowe ikony w lewym panelu"),
            "color",
            |e| &mut e.coloured,
        ),
        (
            t!("Пиктограммы типа файла", "File type badges", ja: "ファイルの種類バッジ", pt: "Emblemas de tipo de arquivo", zh: "文件类型角标", cs: "Odznaky typu souboru", es: "Insignias de tipo de archivo", de: "Dateityp-Symbole", fr: "Badges de type de fichier", tr: "Dosya türü rozetleri", tw: "檔案類型圖示標記", ko: "파일 형식 배지", uk: "Піктограми типу файлу", pl: "Plakietki typów plików"),
            "document",
            |e| &mut e.badges,
        ),
    ]
}
pub fn apply_all_text() -> &'static str {
    t!("Применить ко всем папкам", "Apply to all folders", ar: "تطبيق على كل المجلدات", ja: "すべてのフォルダーに適用", pt: "Aplicar a todas as pastas", zh: "应用到所有文件夹", cs: "Použít na všechny složky", es: "Aplicar a todas las carpetas", de: "Für alle Ordner übernehmen", fr: "Appliquer à tous les dossiers", tr: "Tüm klasörlere uygula", tw: "套用到所有資料夾", ko: "모든 폴더에 적용", uk: "Застосувати до всіх тек", pl: "Zastosuj do wszystkich folderów")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_switch_is_kept_and_read_again() {
        let usual = Extras::default();
        assert!(usual.smooth && !usual.boxes && !usual.stripes && !usual.fitted && !usual.coloured && !usual.badges);
        for (name, _, field) in switches() {
            let mut e = usual;
            *field(&mut e) ^= true;
            assert_ne!(e, usual, "{name}");
            NOW.set(None);
            crate::home::with(|| {
                assert_eq!(extras(), usual, "{name}: no file yet");
                change(|e| *field(e) ^= true);
                NOW.set(None);
                assert_eq!(extras(), e, "{name}: read from the file");
            });
        }
    }
    #[test]
    fn who_listens_hears_of_a_change_once() {
        crate::home::with(|| {
            NOW.set(None);
            let heard = Rc::new(Cell::new(0));
            let h = heard.clone();
            on_change(move |e| h.set(h.get() + if e.boxes { 1 } else { 100 }));
            change(|e| e.boxes = true);
            change(|e| e.boxes = true);
            assert_eq!(heard.get(), 1);
        });
    }
}
