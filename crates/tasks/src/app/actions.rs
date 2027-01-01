//! What a menu, a button or a key asks for.
use super::*;
use crate::sys::services::Do;

#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    Run,
    Refresh,
    Speed(u64),
    Export,
    CopyRows,
    More,
    Go(Page),
    Column(usize),
    ResetColumns,
    Toggle(String),
    /// All groups open, or none.
    Open(bool),
    Sections,
    // Processes.
    End,
    EndNow,
    EndTree,
    /// Or let it go on.
    Stop(bool),
    Efficiency,
    Rank(i32),
    /// `None` asks which.
    Cores(Option<Vec<usize>>),
    Folder,
    CopyCommand,
    Web,
    Properties,
    Details,
    Service,
    Lock,
    SignOut,
    // The other lists.
    ServiceDo(Do),
    Log,
    Startup(bool),
    StartupAdd,
    StartupRemove,
    RuleLower,
    RuleNotify,
    RuleRank(i32),
    /// For this program; empty asks for it.
    RuleNew(String),
    RuleEdit,
    RuleToggle,
    RuleDelete,
    Days(u32),
    Forget,
}

impl App {
    pub(super) fn act(&self, act: Act) {
        match act {
            Act::More => {}
            Act::Run => self.ask_run(),
            Act::Refresh => self.read_soon(),
            Act::Speed(ms) => store::change(|s| s.every = ms),
            Act::Sections => store::change(|s| s.sections = !s.sections),
            Act::Export => self.export(),
            Act::Go(p) => self.show_page(p),
            Act::Column(i) => self.toggle_column(i),
            Act::ResetColumns => self.reset_columns(),
            Act::Toggle(k) => self.toggle(&k),
            Act::Open(on) => {
                // A group shows that it is one only in the list, so that is where they are from.
                let keys = self.table.shown(|_, rows| rows.iter().filter(|r| r.expandable).map(|r| r.key.clone()).collect::<Vec<_>>());
                let mut e = self.expanded.borrow_mut();
                keys.into_iter().for_each(|k| {
                    if on {
                        e.insert(k);
                    } else {
                        e.remove(&k);
                    }
                });
                drop(e);
                self.rebuild();
            }
            Act::Days(n) => {
                self.days.set(n);
                self.show_page(Page::History);
                self.read_lists(true);
            }
            Act::Forget => self.forget(),
            Act::StartupAdd => self.ask_startup(),
            Act::RuleNew(name) => self.ask_rule(None, name),
            _ if self.table.chosen().is_empty() => self.toast(t!("Сначала выберите строку в списке", "Select a row in the list first", ja: "先にリストで行を選択してください", pt: "Selecione primeiro uma linha na lista", zh: "请先在列表中选择一行", es: "Primero selecciona una fila de la lista", de: "Wählen Sie zuerst eine Zeile in der Liste aus", fr: "Sélectionnez d’abord une ligne dans la liste", tr: "Önce listeden bir satır seçin", tw: "請先在清單中選取一列", uk: "Спочатку виберіть рядок у списку", ar: "حدّد صفًا في القائمة أولًا", pl: "Najpierw zaznacz wiersz na liście")),
            Act::CopyRows => {
                let text = self.table.shown(|cols, _| {
                    let cols: Vec<usize> = cols.iter().map(|c| c.idx).collect();
                    self.table.chosen().iter().map(|r| joined(&r.cells, &cols)).collect::<Vec<_>>().join("\n")
                });
                self.copy(&text, t!("Скопировано", "Copied", ar: "نُسخ", ja: "コピーしました", pt: "Copiado", zh: "已复制", es: "Copiado", de: "Kopiert", fr: "Copié", tr: "Kopyalandı", tw: "已複製", uk: "Скопійовано", pl: "Skopiowano"));
            }
            other => self.act_rows(other),
        }
    }
    pub(super) fn copy(&self, text: &str, said: &str) {
        self.w.win.clipboard().set_text(text);
        self.toast(said);
    }

    fn export(&self) {
        let page = self.page.get();
        if !page.has_table() {
            return self.toast(t!("На этой странице нечего экспортировать", "Nothing to export on this page", ar: "لا شيء لتصديره في هذه الصفحة", ja: "このページにはエクスポートするものがありません", pt: "Nada para exportar nesta página", zh: "此页面没有可导出的内容", es: "No hay nada que exportar en esta página", de: "Auf dieser Seite gibt es nichts zu exportieren", fr: "Rien à exporter sur cette page", tr: "Bu sayfada dışa aktarılacak bir şey yok", tw: "此頁面沒有可匯出的內容", uk: "На цій сторінці нічого експортувати", pl: "Na tej stronie nie ma czego eksportować"));
        }
        let text = self.table.shown(|cols, rows| {
            let cols: Vec<(usize, &str)> = cols.iter().map(|c| (c.idx, c.col.title)).collect();
            csv(&cols, rows)
        });
        let now = glib::DateTime::now_local().and_then(|d| d.format("%Y%m%d-%H%M%S")).map(String::from).unwrap_or_default();
        let filter = gtk::FileFilter::new();
        filter.add_pattern("*.csv");
        filter.set_name(Some("CSV"));
        let ask = gtk::FileDialog::builder().title(t!("Экспорт в CSV", "Export to CSV", ar: "تصدير إلى CSV", ja: "CSV にエクスポート", pt: "Exportar para CSV", zh: "导出为 CSV", es: "Exportar a CSV", de: "Als CSV exportieren", fr: "Exporter au format CSV", tr: "CSV'ye aktar", tw: "匯出為 CSV", uk: "Експорт у CSV", pl: "Eksportuj do CSV")).initial_name(format!("{}-{now}.csv", page.id())).default_filter(&filter).build();
        let a = self.rc();
        task::spawn(async move {
            let Some(path) = ask.save_future(Some(&a.w.win)).await.ok().and_then(|f| f.path()) else { return };
            let to = path.clone();
            match task::background(move || std::fs::write(to, text)).await {
                Ok(Ok(())) => a.toast(&tf!("Сохранено: {}", "Saved: {}", ar: "حُفظ: {}", ja: "保存しました: {}", pt: "Salvo: {}", zh: "已保存：{}", es: "Guardado: {}", de: "Gespeichert: {}", fr: "Enregistré : {}", tr: "Kaydedildi: {}", tw: "已儲存：{}", uk: "Збережено: {}", pl: "Zapisano: {}", path.display())),
                Ok(Err(e)) => a.toast(&tf!("Не удалось сохранить CSV: {e}", "Could not save CSV: {e}", ar: "تعذّر حفظ CSV: {e}", ja: "CSV を保存できませんでした: {e}", pt: "Não foi possível salvar o CSV: {e}", zh: "无法保存 CSV：{e}", es: "No se pudo guardar el CSV: {e}", de: "CSV konnte nicht gespeichert werden: {e}", fr: "Impossible d’enregistrer le CSV : {e}", tr: "CSV kaydedilemedi: {e}", tw: "無法儲存 CSV：{e}", uk: "Не вдалося зберегти CSV: {e}", pl: "Nie udało się zapisać pliku CSV: {e}")),
                Err(_) => {}
            }
        });
    }
}

/// The cells of a row as they are on the screen, one tab between two columns.
fn joined(cells: &[String], cols: &[usize]) -> String {
    cols.iter().map(|&i| cells.get(i).map_or("", String::as_str)).collect::<Vec<_>>().join("\t")
}
/// With the mark at the front that tells a spreadsheet that it is UTF-8.
fn csv(cols: &[(usize, &str)], rows: &[Row]) -> String {
    let quoted = |s: &str| format!("\"{}\"", s.replace('"', "\"\""));
    let mut out = String::from("\u{feff}");
    out += &cols.iter().map(|c| quoted(c.1)).collect::<Vec<_>>().join(";");
    for r in rows.iter().filter(|r| !r.header) {
        out += "\r\n";
        out += &cols.iter().map(|c| quoted(r.cells.get(c.0).map_or("", String::as_str))).collect::<Vec<_>>().join(";");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_copied_row_is_what_is_on_the_screen() {
        let cells: Vec<String> = ["a", "b", "c"].map(String::from).into();
        assert_eq!(joined(&cells, &[2, 0]), "c\ta");
        assert_eq!(joined(&cells, &[0, 7]), "a\t", "a column that has no cell");
    }
    #[test]
    fn a_table_goes_into_a_file_without_its_headings() {
        let row = |name: &str, header| Row { cells: vec![name.into(), "1".into()], header, ..Default::default() };
        let text = csv(&[(1, "N"), (0, "Name")], &[row("Apps", true), row("say \"hi\"; now", false)]);
        assert_eq!(text, "\u{feff}\"N\";\"Name\"\r\n\"1\";\"say \"\"hi\"\"; now\"");
    }
}
