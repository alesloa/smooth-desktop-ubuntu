//! The columns as somebody has arranged them.
use super::*;
use table::Shown;

impl App {
    /// All columns of the page in their order, the hidden ones too.
    fn order(&self, page: Page) -> order::Order {
        let mut o = order::parse(&self.kept(page).columns);
        // What a newer version has more is as it usually is.
        o.extend(model::usual(page));
        order::whole(Some(&o), model::columns(page).len())
    }
    pub(super) fn shown_columns(&self, d: &Data, page: Page) -> Vec<Shown> {
        let (cols, kept) = (model::columns(page), self.kept(page));
        order::shown(&self.order(page))
            .into_iter()
            .filter(|&i| d.show.suspicious || page != Page::Processes || i != 7)
            .map(|idx| {
                let col = cols[idx];
                let w = kept.widths.get(&idx.to_string()).copied().unwrap_or(col.w);
                Shown { idx, col, w, head: col.metric.map(|m| model::total(&d.snap, m, d.show.net_bytes)) }
            })
            .collect()
    }
    pub(super) fn head_menu(&self) -> Vec<smooth_kit::menu::Row<Act>> {
        use smooth_kit::menu::{Item, Row};
        let page = self.page.get();
        let shown = order::shown(&self.order(page));
        // The name always stays, so it is not in the list.
        let mut v: Vec<Row<Act>> = model::columns(page).iter().enumerate().skip(1).map(|(i, c)| Item::new(c.title, Act::Column(i)).checked(shown.contains(&i)).into()).collect();
        v.push(Row::Line);
        v.push(Item::new(t!("Вернуть колонки по умолчанию", "Reset columns", ar: "إعادة تعيين الأعمدة", ja: "列を既定に戻す", pt: "Restaurar colunas", zh: "恢复默认列", es: "Restablecer columnas", de: "Spalten zurücksetzen", fr: "Réinitialiser les colonnes", tr: "Sütunları sıfırla", tw: "重設欄位", cs: "Obnovit sloupce", ko: "열 초기화", uk: "Скинути стовпці", pl: "Przywróć domyślne kolumny"), Act::ResetColumns).sign("arrow_reset").into());
        v
    }
    pub(super) fn toggle_column(&self, i: usize) {
        let page = self.page.get();
        let mut o = self.order(page);
        order::toggle(&mut o, i);
        // Sorted by a column that is gone, the list would look like it is in no order.
        let lost = !order::shown(&o).contains(&self.sort().0);
        self.keep(page, |k| {
            k.columns = order::render(&o);
            if lost {
                k.sort = Some((0, false));
            }
        });
        self.rebuild();
    }
    pub(super) fn reset_columns(&self) {
        self.keep(self.page.get(), |k| (k.columns, k.widths) = Default::default());
        self.rebuild();
    }
    pub(super) fn move_column(&self, from: usize, gap: usize) {
        let page = self.page.get();
        let mut o = self.order(page);
        order::move_to(&mut o, from, gap);
        self.keep(page, |k| k.columns = order::render(&o));
        self.rebuild();
    }
    /// A second time turns the order around. Numbers begin with the largest.
    pub(super) fn sort_by(&self, i: usize) {
        let (page, now) = (self.page.get(), self.sort());
        let down = if now.0 == i { !now.1 } else { model::columns(page).get(i).is_some_and(|c| c.align == model::Align::Right) };
        self.keep(page, |k| k.sort = Some((i, down)));
        self.rebuild_anew();
    }
}
