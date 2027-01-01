//! The columns of `Details`: their widths, their titles and what stands in them.
use smooth_fs::listing::SortBy;
use smooth_fs::{info, Entry, Location};
use smooth_kit::{fmt, t};

/// The titles, with the strip below them that looks like the list.
pub const TITLES: f64 = 34.0;
pub const ALL: [SortBy; 7] = [SortBy::Name, SortBy::Modified, SortBy::Type, SortBy::Size, SortBy::Created, SortBy::Place, SortBy::Deleted];
/// How close to a divider counts as on it.
pub const GRIP: f64 = 5.0;

pub fn title(by: SortBy) -> &'static str {
    match by {
        SortBy::Name => t!("Имя", "Name", ar: "الاسم", ja: "名前", pt: "Nome", zh: "名称", es: "Nombre", de: "Name", fr: "Nom", tr: "Ad", tw: "名稱", ko: "이름", uk: "Ім'я", pl: "Nazwa", it: "Nome"),
        SortBy::Modified => {
            t!("Дата изменения", "Date modified", ar: "تاريخ التعديل", ja: "更新日時", pt: "Data de modificação", zh: "修改日期", es: "Fecha de modificación", de: "Änderungsdatum", fr: "Date de modification", tr: "Değiştirilme tarihi", tw: "修改日期", uk: "Дата змінення", pl: "Data modyfikacji")
        }
        SortBy::Type => t!("Тип", "Type", ar: "النوع", ja: "種類", pt: "Tipo", zh: "类型", es: "Tipo", de: "Typ", fr: "Type", tr: "Tür", tw: "類型", ko: "유형", uk: "Тип", pl: "Typ"),
        SortBy::Size => {
            t!("Размер", "Size", ar: "الحجم", ja: "サイズ", pt: "Tamanho", zh: "大小", es: "Tamaño", de: "Größe", fr: "Taille", tr: "Boyut", tw: "大小", ko: "크기", uk: "Розмір", pl: "Rozmiar")
        }
        SortBy::Created => {
            t!("Дата создания", "Date created", ja: "作成日時", pt: "Data de criação", zh: "创建日期", es: "Fecha de creación", de: "Erstelldatum", fr: "Date de création", tr: "Oluşturma tarihi", tw: "建立日期", uk: "Дата створення", pl: "Data utworzenia")
        }
        SortBy::Place => {
            t!("Расположение", "Location", ja: "場所", pt: "Local", zh: "位置", es: "Ubicación", de: "Ort", fr: "Emplacement", tr: "Konum", tw: "位置", uk: "Розташування", pl: "Lokalizacja")
        }
        SortBy::Deleted => {
            t!("Дата удаления", "Date deleted", ja: "削除日", pt: "Data de exclusão", zh: "删除日期", es: "Fecha de eliminación", de: "Löschdatum", fr: "Date de suppression", tr: "Silinme tarihi", tw: "刪除日期", uk: "Дата видалення", pl: "Data usunięcia")
        }
    }
}
/// What a place shows if nobody has chosen: search and the trash need to say where a file is from.
pub fn fits(by: SortBy, at: &Location) -> bool {
    match by {
        SortBy::Deleted => *at == Location::Trash,
        SortBy::Place => !matches!(at, Location::Folder(_)),
        _ => true,
    }
}
/// `size`: of a folder, once it is known.
pub fn text(e: &Entry, by: SortBy, size: Option<u64>) -> String {
    let date = |t: i64| if t == 0 { String::new() } else { fmt::friendly(t) };
    match by {
        SortBy::Name => e.name.clone(),
        SortBy::Modified => date(e.modified),
        SortBy::Type => info::kind(e),
        SortBy::Size if e.folder => size.map(fmt::size).unwrap_or_default(),
        SortBy::Size => fmt::size(e.size),
        SortBy::Created => date(e.created),
        SortBy::Place => e.origin.as_deref().unwrap_or(&e.path).parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default(),
        SortBy::Deleted => date(e.deleted),
    }
}

/// What a column may not go below: a name needs more to be read.
pub fn least(by: SortBy) -> f64 {
    if by == SortBy::Name {
        160.0
    } else {
        70.0
    }
}
/// Which ones stay in a list too narrow for all.
fn rank(by: SortBy) -> usize {
    [SortBy::Size, SortBy::Modified, SortBy::Deleted, SortBy::Type, SortBy::Place, SortBy::Created, SortBy::Name].iter().position(|b| *b == by).unwrap_or(9)
}

/// The widths in a list with room for `avail`. They always fill it: the name takes what the others leave. When it gets narrow
/// the others shrink together, and then go one after the other.
pub fn fit(avail: f64, columns: &[(SortBy, i32)]) -> Vec<f64> {
    let name = columns.iter().position(|c| c.0 == SortBy::Name);
    let want: Vec<f64> = columns.iter().map(|c| f64::from(c.1).max(least(c.0))).collect();
    let others = || (0..columns.len()).filter(|i| Some(*i) != name);
    let sum: f64 = others().map(|i| want[i]).sum();
    let floor: f64 = others().map(|i| least(columns[i].0)).sum();
    let room = (avail - if name.is_some() { least(SortBy::Name) } else { 0.0 }).max(0.0);
    let mut w = vec![0.0; columns.len()];
    if room >= sum {
        others().for_each(|i| w[i] = want[i]);
    } else if room >= floor {
        let part = (room - floor) / (sum - floor).max(1.0);
        others().for_each(|i| {
            let least = least(columns[i].0);
            w[i] = (least + (want[i] - least) * part).floor()
        });
    } else {
        let mut left = room;
        let mut order: Vec<usize> = others().collect();
        order.sort_by_key(|i| rank(columns[*i].0));
        for i in order {
            let least = least(columns[i].0);
            if least <= left {
                w[i] = least;
                left -= least;
            }
        }
    }
    let rest = avail - w.iter().sum::<f64>();
    // Without a name the last one does it.
    if let Some(i) = name.or(columns.len().checked_sub(1)) {
        w[i] += rest.max(0.0);
    }
    w
}
/// The widths after the divider right of `k` was dragged so that the column is `target` wide. One that grows takes the room
/// from those right of it until they are at their least; one that shrinks gives it to the next one. The sum stays.
pub fn resized(from: &[f64], least: &[f64], k: usize, target: f64) -> Vec<f64> {
    let mut w = from.to_vec();
    if k + 1 >= w.len() {
        return w;
    }
    let new = target.max(least[k]);
    let mut need = new - w[k];
    if need <= 0.0 {
        w[k] = new;
        w[k + 1] -= need;
        return w;
    }
    for j in k + 1..w.len() {
        let give = need.min((w[j] - least[j]).max(0.0));
        w[j] -= give;
        w[k] += give;
        need -= give;
    }
    w
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Spot {
    Title(usize),
    /// Right of this column.
    Divider(usize),
}
pub fn spot(x: f64, widths: &[f64]) -> Option<Spot> {
    let mut left = 0.0;
    for (i, w) in widths.iter().enumerate() {
        let right = left + w;
        if *w > 0.0 {
            // The right edge of the last one is that of the list.
            if (x - right).abs() <= GRIP && widths[i + 1..].iter().any(|w| *w > 0.0) {
                return Some(Spot::Divider(i));
            }
            if x >= left && x < right {
                return Some(Spot::Title(i));
            }
        }
        left = right;
    }
    None
}
/// Where a title lands that is dropped at `x`: before this column.
pub fn gap(x: f64, widths: &[f64]) -> usize {
    let mut left = 0.0;
    widths
        .iter()
        .take_while(|w| {
            let mid = left + **w / 2.0;
            left += **w;
            x > mid
        })
        .count()
}
pub fn moved<T>(list: &mut Vec<T>, from: usize, gap: usize) {
    let one = list.remove(from);
    list.insert(if gap > from { gap - 1 } else { gap }.min(list.len()), one);
}

#[cfg(test)]
mod tests {
    use super::*;
    use SortBy::*;

    const COLUMNS: [(SortBy, i32); 4] = [(Name, 360), (Modified, 150), (Type, 140), (Size, 90)];

    #[test]
    fn the_name_takes_what_the_others_leave() {
        assert_eq!(fit(850.0, &COLUMNS), [470.0, 150.0, 140.0, 90.0]);
        assert_eq!(fit(540.0, &COLUMNS), [160.0, 150.0, 140.0, 90.0]);
        for avail in [1200.0, 540.0, 480.0, 380.0, 320.0, 250.0, 100.0] {
            assert!((fit(avail, &COLUMNS).iter().sum::<f64>() - avail).abs() < 0.01, "{avail}");
        }
    }
    #[test]
    fn a_narrow_list_drops_whole_columns() {
        assert_eq!(fit(320.0, &COLUMNS), [180.0, 70.0, 0.0, 70.0]);
        assert_eq!(fit(240.0, &COLUMNS), [170.0, 0.0, 0.0, 70.0]);
    }
    #[test]
    fn dragging_there_and_back_restores_the_widths() {
        let (from, min) = ([400.0, 120.0, 80.0, 60.0], [200.0, 100.0, 60.0, 50.0]);
        assert_eq!(resized(&from, &min, 0, 440.0), [440.0, 100.0, 60.0, 60.0]);
        assert_eq!(resized(&from, &min, 0, 400.0), from);
        assert_eq!(resized(&from, &min, 1, 90.0), [400.0, 100.0, 100.0, 60.0], "not below its least");
        assert_eq!(resized(&from, &min, 2, 900.0), [400.0, 120.0, 90.0, 50.0], "the next one is at its least");
        assert_eq!(resized(&from, &min, 3, 90.0), from, "the last edge is that of the list");
    }
    #[test]
    fn titles_and_dividers_are_told_apart() {
        let w = [400.0, 0.0, 80.0, 60.0];
        assert_eq!(spot(10.0, &w), Some(Spot::Title(0)));
        assert_eq!(spot(397.0, &w), Some(Spot::Divider(0)));
        assert_eq!(spot(403.0, &w), Some(Spot::Divider(0)), "the hidden one has none");
        assert_eq!(spot(538.0, &w), Some(Spot::Title(3)));
    }
    #[test]
    fn a_title_lands_where_it_is_dropped() {
        let w = [400.0, 100.0, 80.0];
        let mut l = vec!["a", "b", "c"];
        moved(&mut l, 2, gap(50.0, &w));
        assert_eq!(l, ["c", "a", "b"]);
        moved(&mut l, 0, gap(900.0, &w));
        assert_eq!(l, ["a", "b", "c"]);
        moved(&mut l, 1, gap(460.0, &w));
        assert_eq!(l, ["a", "b", "c"], "behind itself");
    }
}
