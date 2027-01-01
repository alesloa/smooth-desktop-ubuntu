//! Colour labels of folders. A folder with one is a favourite: it shows its colour on its tab and in the side pane, which lists
//! all of them under "Favorites". `folder-labels.txt` has one `colour<TAB>folder` in each line.
use crate::Host;
use smooth_kit::gtk::{self, gdk, graphene, gsk, prelude::*};
use smooth_kit::menu::{Item, Row};
use smooth_kit::theme::{self, rgb};
use smooth_kit::{store, t, tf, Color};
use std::cell::RefCell;
use std::io::{self, Write};
use std::path::{Component, Path, PathBuf};
use std::rc::Rc;

/// In the order of the menu: the name in the file and the colour, strong enough for light and dark windows.
pub const COLORS: [(&str, u32); 7] = [("red", 0xE5484D), ("orange", 0xF76B15), ("yellow", 0xE2B203), ("green", 0x30A46C), ("blue", 0x3B82F6), ("purple", 0x8E4EC6), ("gray", 0x8B8D98)];
const FILE: &str = "folder-labels.txt";

/// The place in `COLORS`, and the folder.
pub type Label = (usize, PathBuf);

type Heard = Rc<dyn Fn()>;
thread_local! {
    static NOW: RefCell<Option<Vec<Label>>> = const { RefCell::new(None) };
    static ON_CHANGE: RefCell<Vec<Heard>> = const { RefCell::new(vec![]) };
}

pub fn color_name(i: usize) -> &'static str {
    match i {
        0 => t!("Красная", "Red", ar: "أحمر", ja: "赤", pt: "Vermelha", zh: "红色", es: "Roja", de: "Rot", fr: "Rouge", tr: "Kırmızı", tw: "紅色", ko: "빨강", uk: "Червона", pl: "Czerwona"),
        1 => {
            t!("Оранжевая", "Orange", ar: "برتقالي", ja: "オレンジ", pt: "Laranja", zh: "橙色", es: "Naranja", de: "Orange", fr: "Orange", tr: "Turuncu", tw: "橙色", ko: "주황", uk: "Помаранчева", pl: "Pomarańczowa")
        }
        2 => t!("Жёлтая", "Yellow", ar: "أصفر", ja: "黄", pt: "Amarela", zh: "黄色", es: "Amarilla", de: "Gelb", fr: "Jaune", tr: "Sarı", tw: "黃色", ko: "노랑", uk: "Жовта", pl: "Żółta"),
        3 => t!("Зелёная", "Green", ar: "أخضر", ja: "緑", pt: "Verde", zh: "绿色", es: "Verde", de: "Grün", fr: "Verte", tr: "Yeşil", tw: "綠色", ko: "초록", uk: "Зелена", pl: "Zielona"),
        4 => t!("Синяя", "Blue", ar: "أزرق", ja: "青", pt: "Azul", zh: "蓝色", es: "Azul", de: "Blau", fr: "Bleue", tr: "Mavi", tw: "藍色", ko: "파랑", uk: "Синя", pl: "Niebieska"),
        5 => {
            t!("Фиолетовая", "Purple", ar: "بنفسجي", ja: "紫", pt: "Roxa", zh: "紫色", es: "Morada", de: "Violett", fr: "Violette", tr: "Mor", tw: "紫色", ko: "보라", uk: "Фіолетова", pl: "Fioletowa")
        }
        _ => t!("Серая", "Gray", ar: "رمادي", ja: "グレー", pt: "Cinza", zh: "灰色", es: "Gris", de: "Grau", fr: "Grise", tr: "Gri", tw: "灰色", ko: "회색", uk: "Сіра", pl: "Szara"),
    }
}
pub fn menu_text() -> &'static str {
    t!("Цветная метка", "Color label", ar: "تسمية لونية", ja: "色ラベル", pt: "Etiqueta de cor", zh: "颜色标签", es: "Etiqueta de color", de: "Farbmarkierung", fr: "Étiquette de couleur", tr: "Renk etiketi", tw: "顏色標籤", ko: "색 라벨", uk: "Кольорова мітка", pl: "Etykieta koloru")
}
fn remove_text() -> &'static str {
    t!("Убрать метку", "Remove label", ar: "إزالة التسمية", ja: "ラベルを外す", pt: "Remover etiqueta", zh: "移除标签", es: "Quitar etiqueta", de: "Markierung entfernen", fr: "Retirer l’étiquette", tr: "Etiketi kaldır", tw: "移除標籤", ko: "라벨 제거", uk: "Прибрати мітку", pl: "Usuń etykietę")
}
pub fn favorites_text() -> &'static str {
    t!("Избранное", "Favorites", ar: "المفضلة", ja: "お気に入り", pt: "Favoritos", zh: "收藏", es: "Favoritos", de: "Favoriten", fr: "Favoris", tr: "Sık kullanılanlar", tw: "我的最愛", ko: "즐겨찾기", uk: "Вибране", pl: "Ulubione")
}

/// The same folder, however it was written. A line of the file has no room for a name with a line break.
fn normal(p: &Path) -> Option<PathBuf> {
    let fits = p.is_absolute() && p.to_str().is_some_and(|s| !s.contains(['\n', '\r'])) && !p.components().any(|c| c == Component::ParentDir);
    fits.then(|| p.components().collect())
}
fn parse(text: &str) -> Vec<Label> {
    let mut all: Vec<Label> = vec![];
    for l in text.lines() {
        let Some((name, path)) = l.split_once('\t') else { continue };
        let Some(color) = COLORS.iter().position(|c| c.0 == name) else { continue };
        let Some(path) = normal(Path::new(path)) else { continue };
        if !all.iter().any(|l| l.1 == path) {
            all.push((color, path));
        }
    }
    all
}
fn format(all: &[Label]) -> String {
    all.iter().map(|(c, p)| format!("{}\t{}\n", COLORS[*c].0, p.display())).collect()
}
/// The folder gets the colour, or loses its label. It keeps its place in the list.
fn put(all: &mut Vec<Label>, folder: PathBuf, color: Option<usize>) {
    match (all.iter().position(|l| l.1 == folder), color) {
        (Some(i), Some(c)) => all[i].0 = c,
        (Some(i), None) => _ = all.remove(i),
        (None, Some(c)) => all.push((c, folder)),
        (None, None) => {}
    }
}
/// Puts the one at `from` into the gap before the one at `gap`.
fn reorder(all: &mut Vec<Label>, from: usize, gap: usize) {
    if from < all.len() {
        let one = all.remove(from);
        all.insert(if gap > from { gap - 1 } else { gap }.min(all.len()), one);
    }
}

/// An error: the file is there but cannot be read now, so it must not be replaced.
fn read() -> io::Result<Vec<Label>> {
    let file = store::dir().join(FILE);
    match std::fs::read(&file) {
        Ok(bytes) => {
            // A line that is no text says nothing about the others. The next change writes the file anew, so it is kept as `.bad`.
            let good: Vec<&str> = bytes.split(|b| *b == b'\n').filter_map(|l| std::str::from_utf8(l).ok()).collect();
            if std::str::from_utf8(&bytes).is_err() {
                let _ = std::fs::write(file.with_extension("bad"), &bytes);
            }
            Ok(parse(&good.join("\n")))
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(vec![]),
        Err(e) => Err(e),
    }
}
/// Whoever reads the file sees all of the old list or all of the new one.
fn write(all: &[Label]) -> io::Result<()> {
    let (file, tmp) = (store::dir().join(FILE), store::dir().join("folder-labels.tmp"));
    std::fs::create_dir_all(store::dir())?;
    let mut f = std::fs::File::create(&tmp)?;
    f.write_all(format(all).as_bytes()).and_then(|_| f.sync_all()).and_then(|_| std::fs::rename(&tmp, file))
}
fn update(f: impl FnOnce(&mut Vec<Label>)) -> io::Result<()> {
    let was = read()?;
    let mut all = was.clone();
    f(&mut all);
    if all != was {
        write(&all)?;
    }
    NOW.set(Some(all));
    ON_CHANGE.with_borrow(Clone::clone).iter().for_each(|f| f());
    Ok(())
}

/// All of them, in the order of the side pane.
pub fn all() -> Vec<Label> {
    NOW.with_borrow_mut(|n| n.get_or_insert_with(|| read().unwrap_or_default()).clone())
}
/// The label of exactly this folder, not of the folders in it.
pub fn of(folder: &Path) -> Option<usize> {
    let folder = normal(folder)?;
    all().iter().find(|l| l.1 == folder).map(|l| l.0)
}
pub fn set(folder: &Path, color: Option<usize>) -> io::Result<()> {
    let folder = normal(folder).ok_or(io::ErrorKind::InvalidInput)?;
    update(|all| put(all, folder, color))
}
/// Into the gap before the one at `gap` in "Favorites".
pub fn move_to(folder: &Path, gap: usize) -> io::Result<()> {
    update(|all| all.iter().position(|l| l.1 == folder).into_iter().for_each(|from| reorder(all, from, gap)))
}
pub fn on_change(f: impl Fn() + 'static) {
    ON_CHANGE.with_borrow_mut(|l| l.push(Rc::new(f)));
}
/// Says so when it could not be kept.
pub fn told(host: &Rc<dyn Host>, done: io::Result<()>) {
    if let Err(e) = done {
        host.toast(&tf!("Не удалось сохранить метку: {}", "Couldn't save the label: {}", ar: "تعذر حفظ التسمية: {}", ja: "ラベルを保存できませんでした: {}", pt: "Não foi possível salvar a etiqueta: {}", zh: "无法保存标签：{}", es: "No se pudo guardar la etiqueta: {}", de: "Markierung konnte nicht gespeichert werden: {}", fr: "Impossible d’enregistrer l’étiquette : {}", tr: "Etiket kaydedilemedi: {}", tw: "無法儲存標籤：{}", ko: "라벨을 저장할 수 없습니다: {}", uk: "Не вдалося зберегти мітку: {}", pl: "Nie udało się zapisać etykiety: {}", e));
    }
}

/// A style class for each colour, on a `spot` or a sign.
pub fn class(color: usize) -> String {
    format!("label-{}", COLORS[color].0)
}
/// A round spot, 8 pixels wide.
pub fn spot(color: Option<usize>) -> gtk::Box {
    let b = gtk::Box::builder().width_request(8).height_request(8).halign(gtk::Align::Center).valign(gtk::Align::Center).can_target(false).build();
    paint_spot(&b, color);
    b
}
pub fn paint_spot(b: &gtk::Box, color: Option<usize>) {
    b.set_css_classes(&["spot"]);
    color.iter().for_each(|c| b.add_css_class(&class(*c)));
    b.set_visible(color.is_some());
}
pub fn css(_: &theme::Pal) -> String {
    let one = |(name, c): &(&str, u32)| {
        format!(".smooth .spot.label-{name} {{ background: {0}; }}\n.smooth .icon.label-{name}, .smooth button.place.here .icon.label-{name} {{ color: {0}; }}\n", theme::css(rgb(*c)))
    };
    format!(".smooth .spot {{ border-radius: 4px; min-width: 8px; min-height: 8px; }}\n{}", COLORS.iter().map(one).collect::<String>())
}
/// A tick in a square of 16 pixels. The sign for it is too thin to be seen on a colour.
pub fn tick(s: &gtk::Snapshot, x: f32, y: f32, c: Color) {
    let way = gsk::PathBuilder::new();
    way.move_to(x + 4.6, y + 8.3);
    way.line_to(x + 7.0, y + 10.7);
    way.line_to(x + 11.4, y + 5.7);
    let pen = gsk::Stroke::new(1.6);
    pen.set_line_cap(gsk::LineCap::Round);
    pen.set_line_join(gsk::LineJoin::Round);
    s.append_stroke(&way.to_path(), &pen, &theme::rgba(c));
}
/// The spot for a menu, with a tick if it is the one the folder has.
fn picture(color: usize, ticked: bool) -> Option<gdk::Paintable> {
    if !gtk::is_initialized_main_thread() {
        return None;
    }
    let s = gtk::Snapshot::new();
    let round = graphene::Rect::new(1.5, 1.5, 13.0, 13.0);
    s.push_rounded_clip(&gsk::RoundedRect::from_rect(round, 6.5));
    s.append_color(&theme::rgba(rgb(COLORS[color].1)), &round);
    s.pop();
    if ticked {
        tick(&s, 0.0, 0.0, Color::WHITE);
    }
    s.to_paintable(Some(&graphene::Size::new(16.0, 16.0)))
}
/// The rows of "Color label" for a folder: the colours, and a way to take the label off again. `do_it` makes what a row does
/// out of a colour, or out of none.
pub fn rows<C>(folder: &Path, do_it: impl Fn(Option<usize>) -> C) -> Vec<Row<C>> {
    let now = of(folder);
    let mut rows: Vec<Row<C>> = (0..COLORS.len()).map(|c| Item::new(color_name(c), do_it(Some(c))).picture(picture(c, now == Some(c))).checked(now == Some(c)).into()).collect();
    if now.is_some() {
        rows.push(Row::Line);
        rows.push(Item::new(remove_text(), do_it(None)).sign("dismiss").into());
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(all: &[Label]) -> String {
        all.iter().map(|(c, p)| format!("{}{}", c, p.file_name().unwrap().to_string_lossy())).collect::<Vec<_>>().join(" ")
    }
    #[test]
    fn labels_survive_the_file() {
        let all = parse("red\t/home/user/Work\npink\t/nope\nno tab\nblue\t/srv/a b/Pictures\ngreen\t/home/user/Work/\nred\tnot/absolute\n");
        assert_eq!(all, [(0, PathBuf::from("/home/user/Work")), (4, PathBuf::from("/srv/a b/Pictures"))], "the first label of a folder counts");
        assert_eq!(parse(&format(&all)), all);
    }
    #[test]
    fn a_folder_has_one_label_and_keeps_its_place() {
        let mut all = parse("red\t/a\nblue\t/b\n");
        put(&mut all, "/a".into(), Some(3));
        put(&mut all, "/c".into(), Some(6));
        assert_eq!(names(&all), "3a 4b 6c");
        put(&mut all, "/b".into(), None);
        put(&mut all, "/gone".into(), None);
        assert_eq!(names(&all), "3a 6c");
    }
    #[test]
    fn a_favorite_lands_in_the_gap_it_is_dropped_into() {
        let dropped = |from, gap| {
            let mut all = parse("red\t/a\norange\t/b\ngreen\t/c\nblue\t/d\n");
            reorder(&mut all, from, gap);
            names(&all)
        };
        assert_eq!(dropped(0, 4), "1b 3c 4d 0a");
        assert_eq!(dropped(3, 0), "4d 0a 1b 3c");
        assert_eq!(dropped(1, 3), "0a 3c 1b 4d");
        assert_eq!(dropped(2, 1), "0a 3c 1b 4d");
        assert_eq!(dropped(1, 1), "0a 1b 3c 4d");
        assert_eq!(dropped(1, 2), "0a 1b 3c 4d");
        assert_eq!(dropped(9, 0), "0a 1b 3c 4d");
    }
    #[test]
    fn what_is_set_is_kept_and_read_again() {
        crate::home::with(|| {
            NOW.set(None);
            set(Path::new("/srv/Work"), Some(4)).unwrap();
            set(Path::new("/srv/Films"), Some(0)).unwrap();
            move_to(Path::new("/srv/Films"), 0).unwrap();
            NOW.set(None);
            assert_eq!(names(&all()), "0Films 4Work");
            assert_eq!((of(Path::new("/srv/Work/")), of(Path::new("/srv/Work/in it"))), (Some(4), None));
            set(Path::new("/srv/Work"), None).unwrap();
            NOW.set(None);
            assert_eq!(names(&all()), "0Films");
            let ticked = |p: &str| rows(Path::new(p), |c| c).iter().filter_map(|r| if let Row::Item(i) = r { Some((i.cmd?, i.checked)) } else { None }).collect::<Vec<_>>();
            let films = ticked("/srv/Films");
            assert_eq!((films[0], films[1], films[7]), ((Some(0), Some(true)), (Some(1), Some(false)), (None, None)));
            assert_eq!(ticked("/srv/Work").len(), 7, "nothing to take off");
            assert!(set(Path::new("/srv/a\nred\t/srv/b"), Some(1)).is_err(), "it would be two lines");
            assert_eq!(names(&all()), "0Films");
        });
    }
    #[test]
    fn a_broken_line_does_not_take_the_others_with_it() {
        crate::home::with(|| {
            NOW.set(None);
            let (file, text) = (store::dir().join(FILE), b"red\t/srv/Films\ngr\xff\xfeen\t/srv/x\r\nblue\t/srv/Work\r\n");
            std::fs::create_dir_all(store::dir()).unwrap();
            std::fs::write(&file, text).unwrap();
            assert_eq!(names(&all()), "0Films 4Work");
            set(Path::new("/srv/New"), Some(3)).unwrap();
            NOW.set(None);
            assert_eq!(names(&all()), "0Films 4Work 3New");
            assert_eq!(std::fs::read(file.with_extension("bad")).unwrap(), text, "nothing is thrown away");
        });
    }
}
