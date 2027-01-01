//! Who may do what with a file, in words instead of numbers.
use smooth_fs::Entry;
use smooth_kit::t;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    None,
    Read,
    Write,
}
pub const LEVELS: [Level; 3] = [Level::None, Level::Read, Level::Write];
/// Owner, group, all others: how far their bits are from the right.
pub const WHO: [u32; 3] = [6, 3, 0];

impl Level {
    pub fn of(mode: u32, who: u32) -> Level {
        match mode >> who & 0o6 {
            0 | 1 => Level::None,
            m if m & 2 != 0 => Level::Write,
            _ => Level::Read,
        }
    }
    /// The bits and which of them count. Of a folder the third one counts as well: without it nobody gets in.
    pub fn bits(self, who: u32, folder: bool) -> (u32, u32) {
        let (mode, mask) = match (self, folder) {
            (Level::None, true) => (0, 7),
            (Level::Read, true) => (5, 7),
            (Level::Write, true) => (7, 7),
            (Level::None, false) => (0, 6),
            (Level::Read, false) => (4, 6),
            (Level::Write, false) => (6, 6),
        };
        (mode << who, mask << who)
    }
    pub fn name(self, folder: bool) -> &'static str {
        match (self, folder) {
            (Level::None, _) => {
                t!("Нет доступа", "No access", de: "Kein Zugriff", es: "Sin acceso", fr: "Aucun accès", pt: "Sem acesso", it: "Nessun accesso", uk: "Немає доступу", pl: "Brak dostępu", ja: "アクセスなし", zh: "无法访问", tw: "無法存取")
            }
            (Level::Read, false) => {
                t!("Только чтение", "Read only", de: "Nur lesen", es: "Solo lectura", fr: "Lecture seule", pt: "Somente leitura", it: "Sola lettura", uk: "Лише читання", pl: "Tylko odczyt", ja: "読み取り専用", zh: "只读", tw: "唯讀")
            }
            (Level::Write, false) => {
                t!("Чтение и запись", "Read and write", de: "Lesen und schreiben", es: "Lectura y escritura", fr: "Lecture et écriture", pt: "Leitura e gravação", it: "Lettura e scrittura", uk: "Читання й запис", pl: "Odczyt i zapis", ja: "読み取りと書き込み", zh: "读取和写入", tw: "讀取和寫入")
            }
            (Level::Read, true) => {
                t!("Просмотр файлов", "See the files", de: "Dateien ansehen", es: "Ver los archivos", fr: "Voir les fichiers", pt: "Ver os arquivos", it: "Vedere i file", uk: "Перегляд файлів", pl: "Przeglądanie plików", ja: "ファイルを見る", zh: "查看文件", tw: "檢視檔案")
            }
            (Level::Write, true) => {
                t!("Создание и удаление файлов", "Add and delete files", de: "Dateien anlegen und löschen", es: "Crear y eliminar archivos", fr: "Créer et supprimer des fichiers", pt: "Criar e excluir arquivos", it: "Creare ed eliminare file", uk: "Створення й видалення файлів", pl: "Tworzenie i usuwanie plików", ja: "ファイルの作成と削除", zh: "创建和删除文件", tw: "建立和刪除檔案")
            }
        }
    }
}
/// What all of them have in common, `None` if they differ.
pub fn common<T: PartialEq>(files: &[Entry], f: impl Fn(&Entry) -> T) -> Option<T> {
    let first = f(files.first()?);
    files.iter().all(|e| f(e) == first).then_some(first)
}
/// Whether the bits that let it run are set.
pub fn runs(e: &Entry) -> bool {
    e.mode & 0o111 != 0
}
/// Who may read a program may run it.
pub fn run_bits(e: &Entry, on: bool) -> u32 {
    if on {
        (e.mode & 0o444) >> 2 | 0o100
    } else {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_and_bits_fit_together() {
        for who in WHO {
            for l in LEVELS {
                for folder in [false, true] {
                    let (mode, mask) = l.bits(who, folder);
                    assert_eq!(Level::of(mode, who), l);
                    assert_eq!(mode & !mask, 0);
                }
            }
        }
        assert_eq!(WHO.map(|w| Level::of(0o754, w)), [Level::Write, Level::Read, Level::Read]);
        assert_eq!(WHO.map(|w| Level::of(0o710, w)), [Level::Write, Level::None, Level::None]);
    }
    #[test]
    fn whoever_reads_a_program_may_run_it() {
        let e = |mode| Entry { mode, ..Entry::default() };
        assert_eq!((run_bits(&e(0o644), true), run_bits(&e(0o600), true), run_bits(&e(0o755), false)), (0o111, 0o100, 0));
        assert_eq!(common(&[e(1), e(1)], |e| e.mode), Some(1));
        assert_eq!(common(&[e(1), e(2)], |e| e.mode), None);
    }
}
