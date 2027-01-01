//! New names for many files at once. Nothing in here touches a disk.
use crate::Entry;
use smooth_kit::{glib, t, tf};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq)]
pub struct Rules {
    /// `Holiday {n}`: `{name}`, `{n}`, `{n:3}`, `{ext}`, `{date}`. Empty keeps the name. Without `{ext}` the ending stays; if
    /// there is nothing in it that tells the files apart, a number comes after it: `Holiday (1).jpg`.
    pub pattern: String,
    pub first: u32,
    pub step: u32,
    /// Both of these are for the old name without its ending, and come before the pattern.
    pub find: String,
    pub replace: String,
    pub regex: bool,
    pub case: Case,
}
impl Default for Rules {
    fn default() -> Rules {
        Rules { pattern: String::new(), first: 1, step: 1, find: String::new(), replace: String::new(), regex: false, case: Case::Keep }
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Case {
    #[default]
    Keep,
    Lower,
    Upper,
    Title,
}

/// Name and ending with its dot. A folder and `.gitignore` have none.
fn split(name: &str, folder: bool) -> (&str, &str) {
    match name.rfind('.') {
        Some(dot) if !folder && dot > 0 => name.split_at(dot),
        _ => (name, ""),
    }
}
fn bad_name(name: &str) -> bool {
    name.trim().is_empty() || matches!(name, "." | "..") || name.contains(['/', '\0']) || name.len() > 255
}

enum Piece {
    Text(String),
    Name,
    Number(usize),
    Ending,
    Date,
}
fn pieces(pattern: &str) -> Result<Vec<Piece>, String> {
    let wrong = |what: &str| tf!("Неизвестно: {}", "Unknown: {}", de: "Unbekannt: {}", es: "Desconocido: {}", fr: "Inconnu : {}", pl: "Nieznane: {}", pt: "Desconhecido: {}", it: "Sconosciuto: {}", uk: "Невідомо: {}", ja: "不明: {}", zh: "未知：{}", what);
    let (mut all, mut rest) = (vec![], pattern);
    while let Some(i) = rest.find('{') {
        if i > 0 {
            all.push(Piece::Text(rest[..i].into()));
        }
        let end = rest[i..].find('}').ok_or_else(|| wrong(&rest[i..]))?;
        let word = &rest[i + 1..i + end];
        all.push(match word.split_once(':').unwrap_or((word, "")) {
            ("name", "") => Piece::Name,
            ("n", "") => Piece::Number(1),
            ("n", digits) => Piece::Number(digits.parse().ok().filter(|d| (1..=20).contains(d)).ok_or_else(|| wrong(&rest[i..=i + end]))?),
            ("ext", "") => Piece::Ending,
            ("date", "") => Piece::Date,
            _ => return Err(wrong(&rest[i..=i + end])),
        });
        rest = &rest[i + end + 1..];
    }
    if !rest.is_empty() {
        all.push(Piece::Text(rest.into()));
    }
    Ok(all)
}
fn cased(s: &str, case: Case) -> String {
    match case {
        Case::Keep => s.into(),
        Case::Lower => s.to_lowercase(),
        Case::Upper => s.to_uppercase(),
        Case::Title => {
            let mut begins = true;
            let mut out = String::with_capacity(s.len());
            for c in s.chars() {
                match begins {
                    true => out.extend(c.to_uppercase()),
                    false => out.extend(c.to_lowercase()),
                }
                // `don't` is one word.
                begins = !c.is_alphanumeric() && !matches!(c, '\'' | '’');
            }
            out
        }
    }
}

/// The new name of each, or why it cannot have it: two of the same name, a sign that is not allowed, a pattern that is wrong.
pub fn names(all: &[Entry], rules: &Rules) -> Vec<Result<String, String>> {
    names_among(all, rules, &HashSet::new())
}
/// The same, where other files are. `taken` is everything in the folders of these, and can have these too.
pub fn names_among(all: &[Entry], rules: &Rules, taken: &HashSet<PathBuf>) -> Vec<Result<String, String>> {
    let wrong = |why: String| all.iter().map(|_| Err(why.clone())).collect();
    let mut pattern = match pieces(&rules.pattern) {
        Ok(p) => p,
        Err(e) => return wrong(e),
    };
    if pattern.is_empty() {
        pattern.push(Piece::Name);
    } else if all.len() > 1 && !pattern.iter().any(|p| matches!(p, Piece::Name | Piece::Number(_))) {
        // Before the ending and its dot, if that is in the pattern.
        let made_of = pattern.len();
        let at = pattern.iter().position(|p| matches!(p, Piece::Ending)).unwrap_or(made_of);
        let dot = match pattern[..at].last_mut() {
            Some(Piece::Text(t)) if at < made_of && t.ends_with('.') => t.pop().is_some(),
            _ => false,
        };
        pattern.splice(at..at, [Piece::Text(" (".into()), Piece::Number(1), Piece::Text(if dot { ")." } else { ")" }.into())]);
    }
    let search = match rules.regex && !rules.find.is_empty() {
        true => match regex::Regex::new(&rules.find) {
            Ok(r) => Some(r),
            Err(_) => {
                return wrong(
                    tf!("Неверное выражение: {}", "This is no valid expression: {}", de: "Kein gültiger Ausdruck: {}", es: "Expresión no válida: {}", fr: "Expression incorrecte : {}", pl: "Nieprawidłowe wyrażenie: {}", pt: "Expressão inválida: {}", it: "Espressione non valida: {}", uk: "Неправильний вираз: {}", ja: "正しくない式です: {}", zh: "表达式无效：{}", rules.find),
                )
            }
        },
        false => None,
    };
    let own_ending = pattern.iter().any(|p| matches!(p, Piece::Ending));
    let made: Vec<String> = all
        .iter()
        .enumerate()
        .map(|(i, e)| {
            let (stem, ending) = split(&e.name, e.folder);
            let stem = match &search {
                Some(r) => r.replace_all(stem, rules.replace.as_str()).into_owned(),
                None if rules.find.is_empty() => stem.into(),
                None => stem.replace(&rules.find, &rules.replace),
            };
            let mut new = String::new();
            let mut end = None;
            for p in &pattern {
                match p {
                    Piece::Text(t) => new += t,
                    Piece::Name => new += &stem,
                    Piece::Number(digits) => new += &format!("{:0digits$}", rules.first as u64 + i as u64 * rules.step.max(1) as u64),
                    Piece::Ending => {
                        end.get_or_insert(new.len());
                        new += ending.trim_start_matches('.');
                    }
                    Piece::Date => new += &glib::DateTime::from_unix_local(e.modified).and_then(|d| d.format("%Y-%m-%d")).map(|d| d.to_string()).unwrap_or_default(),
                }
            }
            if own_ending {
                // What is before the ending has its case changed, the rest stays.
                let (a, b) = new.split_at(end.unwrap_or(new.len()));
                return cased(a, rules.case) + b;
            }
            let stem = cased(&new, rules.case);
            if stem.trim().is_empty() {
                String::new()
            } else {
                stem + ending
            }
        })
        .collect();

    let to: Vec<PathBuf> = all.iter().zip(&made).map(|(e, n)| if bad_name(n) { e.path.clone() } else { e.path.with_file_name(n) }).collect();
    let mut count: HashMap<&PathBuf, usize> = HashMap::new();
    to.iter().for_each(|p| *count.entry(p).or_default() += 1);
    let moving: HashSet<&PathBuf> = all.iter().zip(&made).filter(|(e, n)| e.name != **n).map(|(e, _)| &e.path).collect();
    let mut out = vec![];
    for ((e, new), to) in all.iter().zip(&made).zip(&to) {
        let changes = e.name != *new;
        out.push(if changes && bad_name(new) {
            Err(tf!("«{}» нельзя переименовать в «{}»", "\"{}\" can't be renamed to \"{}\"", ar: "لا يمكن إعادة تسمية \"{}\" إلى \"{}\"", ja: "「{}」を「{}」に変更することはできません", pt: "\"{}\" não pode ser renomeado para \"{}\"", zh: "无法将“{}”重命名为“{}”", es: "No se puede cambiar el nombre de \"{}\" a \"{}\"", de: "\"{}\" kann nicht in \"{}\" umbenannt werden", fr: "Impossible de renommer « {} » en « {} »", tr: "\"{}\" adı \"{}\" olarak değiştirilemez", tw: "無法將「{}」重新命名為「{}」", ko: "\"{}\"의 이름을 \"{}\"(으)로 바꿀 수 없습니다", uk: "«{}» не можна перейменувати на «{}»", pl: "Nie można zmienić nazwy „{}” na „{}”", e.name, new))
        } else if changes && e.path.ancestors().skip(1).any(|p| moving.contains(&p.to_path_buf())) {
            Err(tf!("Папка, в которой лежит этот объект, тоже переименовывается: {}", "The folder of this item is being renamed too: {}", ar: "يُعاد تسمية مجلد هذا العنصر أيضًا: {}", ja: "この項目のフォルダーも名前が変更されます: {}", pt: "A pasta deste item também está sendo renomeada: {}", zh: "此项目所在的文件夹也将被重命名：{}", es: "También se cambia el nombre de la carpeta de este elemento: {}", de: "Der Ordner dieses Elements wird ebenfalls umbenannt: {}", fr: "Le dossier de cet élément est aussi renommé : {}", tr: "Bu öğenin klasörü de yeniden adlandırılıyor: {}", tw: "此項目所在的資料夾也會重新命名：{}", ko: "이 항목이 있는 폴더의 이름도 바뀝니다: {}", uk: "Тека цього елемента теж перейменовується: {}", pl: "Zmieniana jest też nazwa folderu tego elementu: {}", e.name))
        } else if count[to] > 1 {
            Err(tf!("Одинаковое имя у нескольких объектов: {}", "Several items would get the same name: {}", ar: "ستحصل عدة عناصر على الاسم نفسه: {}", ja: "複数の項目が同じ名前になります: {}", pt: "Vários itens ficariam com o mesmo nome: {}", zh: "多个项目将使用相同的名称：{}", es: "Varios elementos tendrían el mismo nombre: {}", de: "Mehrere Elemente bekämen denselben Namen: {}", fr: "Plusieurs éléments auraient le même nom : {}", tr: "Birden çok öğe aynı adı alırdı: {}", tw: "多個項目會使用相同的名稱：{}", ko: "여러 항목의 이름이 같아집니다: {}", uk: "Кілька елементів матимуть однакове ім'я: {}", pl: "Kilka elementów miałoby tę samą nazwę: {}", new))
        } else if changes && taken.contains(to) && !moving.contains(to) {
            Err(format!("{}: {new}", t!("Уже существует", "Already exists", de: "Schon vorhanden", es: "Ya existe", fr: "Existe déjà", pl: "Już istnieje", pt: "Já existe", it: "Esiste già", uk: "Вже існує", tr: "Zaten var", ja: "既に存在します", zh: "已存在", tw: "已存在", ko: "이미 있음", ar: "موجود بالفعل")))
        } else {
            Ok(new.clone())
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn file(path: &str) -> Entry {
        let path = Path::new("/d").join(path);
        Entry { name: path.file_name().unwrap().to_string_lossy().into(), path, modified: 1_700_000_000, ..Entry::default() }
    }
    fn folder(path: &str) -> Entry {
        Entry { folder: true, ..file(path) }
    }
    fn files(all: &[&str]) -> Vec<Entry> {
        all.iter().map(|n| file(n)).collect()
    }
    fn pattern(p: &str) -> Rules {
        Rules { pattern: p.into(), ..Rules::default() }
    }
    fn replace(find: &str, with: &str) -> Rules {
        Rules { find: find.into(), replace: with.into(), ..Rules::default() }
    }
    fn good(all: &[Entry], r: &Rules) -> Vec<String> {
        names(all, r).into_iter().map(|n| n.unwrap()).collect()
    }
    fn why(all: &[Entry], r: &Rules) -> Vec<Option<String>> {
        names(all, r).into_iter().map(|n| n.err()).collect()
    }

    #[test]
    fn numbers_follow_the_list_and_keep_every_ending() {
        let mut all = files(&["z.jpg", "a.tar.gz", "README", ".gitignore"]);
        all.push(folder("v1.2"));
        assert_eq!(good(&all, &pattern("trip")), ["trip (1).jpg", "trip (2).gz", "trip (3)", "trip (4)", "trip (5)"]);
        assert_eq!(good(&all[..1], &pattern("trip")), ["trip.jpg"]);
    }
    #[test]
    fn patterns() {
        let all = files(&["a.JPG", "b.png"]);
        assert_eq!(good(&all, &Rules { first: 9, step: 2, ..pattern("{n:3} {name}") }), ["009 a.JPG", "011 b.png"]);
        assert_eq!(good(&all, &pattern("{name}{n}.x.{ext}")), ["a1.x.JPG", "b2.x.png"]);
        assert_eq!(good(&all, &pattern("Holiday.{ext}")), ["Holiday (1).JPG", "Holiday (2).png"]);
        assert_eq!(good(&all[..1], &pattern("{date}")).concat().len(), "2023-11-14.JPG".len());
        for wrong in ["{what}", "{n", "{n:x}", "{n:99}"] {
            assert!(names(&all, &pattern(wrong)).iter().all(|n| n.is_err()), "{wrong}");
        }
    }
    #[test]
    fn find_and_replace_leaves_endings_and_other_names_alone() {
        assert_eq!(good(&files(&["txt a.txt", "b.txt", "a txt.TXT"]), &replace("txt", "doc")), ["doc a.txt", "b.txt", "a doc.TXT"]);
        assert_eq!(good(&files(&["a.b.txt"]), &replace(".", "_")), ["a_b.txt"], "plain text, no pattern");
        let r = Rules { regex: true, ..replace(r"(\d+)-(\d+)", "$2.$1") };
        assert_eq!(good(&files(&["x 05-2026.txt"]), &r), ["x 2026.05.txt"]);
        assert!(names(&files(&["a"]), &Rules { regex: true, ..replace("(", "") })[0].is_err());
    }
    #[test]
    fn nothing_typed_or_nothing_found_keeps_all_names() {
        for r in [Rules::default(), replace("", "x"), replace("q", "x")] {
            assert_eq!(good(&files(&["a.txt", "b.txt"]), &r), ["a.txt", "b.txt"]);
        }
    }
    #[test]
    fn small_and_big_letters() {
        let all = files(&["my HOLIDAY don't.JPG"]);
        let with = |case| good(&all, &Rules { case, ..Rules::default() }).concat();
        assert_eq!((with(Case::Lower), with(Case::Upper), with(Case::Title)), ("my holiday don't.JPG".into(), "MY HOLIDAY DON'T.JPG".into(), "My Holiday Don't.JPG".into()));
    }
    #[test]
    fn names_that_cannot_be_are_refused() {
        for with in ["a/b", "", " ", "\0"] {
            let all = why(&files(&["x.txt", "y.txt"]), &replace("x", with));
            assert!(all[0].is_some() && all[1].is_none(), "{with:?}");
        }
        assert!(why(&files(&["x"]), &replace("x", ".."))[0].is_some());
        assert!(bad_name(&"n".repeat(256)) && !bad_name(&"n".repeat(255)) && !bad_name("a:b?"));
    }
    #[test]
    fn two_equal_results_are_refused() {
        let all = why(&files(&["a1.txt", "a.txt", "c.txt"]), &replace("1", ""));
        assert_eq!(all.iter().map(Option::is_some).collect::<Vec<_>>(), [true, true, false]);
        assert!(why(&files(&["a1.txt", "A.TXT"]), &replace("1", "")).iter().all(Option::is_none), "these are two names here");
    }
    #[test]
    fn a_name_in_use_is_refused_unless_its_owner_is_renamed_too() {
        let taken = |all: &[&str]| all.iter().map(|n| Path::new("/d").join(n)).collect::<HashSet<_>>();
        let all = names_among(&files(&["a.txt", "b.txt"]), &pattern("n"), &taken(&["n (2).txt", "a.txt", "b.txt"]));
        assert!(all[0].is_ok() && all[1].is_err());
        let swap = names_among(&files(&["n (2).txt", "n (1).txt"]), &pattern("n"), &taken(&["n (2).txt", "n (1).txt"]));
        assert_eq!(swap, [Ok("n (1).txt".into()), Ok("n (2).txt".into())]);
    }
    #[test]
    fn the_same_name_in_two_folders_is_no_conflict_but_a_renamed_folder_and_its_file_are() {
        assert_eq!(good(&files(&["one/xa", "two/xa"]), &replace("x", "")), ["a", "a"]);
        let nested = [folder("x"), file("x/xa")];
        assert!(why(&nested, &replace("x", "y"))[1].is_some());
        assert_eq!(good(&nested, &replace("a", "b")), ["x", "xb"], "the folder keeps its name");
    }
}
