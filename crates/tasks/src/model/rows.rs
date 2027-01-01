//! One row for one or more processes, and the order of rows.
use super::{fmt_cpu, fmt_disk, fmt_gpu, fmt_mem, fmt_net, Data, Row};
use crate::data::{Proc, State};
use crate::suspect::Reason;
use crate::sys::services::Service;
use smooth_kit::{t, tf};
use std::collections::{HashMap, HashSet};

/// What an app or a process is called in the list.
pub(super) fn friendly(p: &Proc) -> &str {
    p.app_name.as_deref().filter(|n| !n.is_empty()).unwrap_or(&p.name)
}
/// The same for one of several: its window tells more than its name.
pub(super) fn child_name(p: &Proc) -> String {
    p.title.clone().filter(|t| !t.is_empty()).unwrap_or_else(|| p.name.clone())
}
pub fn severity(sev: u8) -> &'static str {
    match sev {
        3.. => t!("⚠ Высокая", "⚠ High", ar: "⚠ عالية", ja: "⚠ 高", pt: "⚠ Alta", zh: "⚠ 高", es: "⚠ Alta", de: "⚠ Hoch", fr: "⚠ Élevée", tr: "↑ Yüksek", tw: "⚠ 高", uk: "⚠ Висока", pl: "⚠ Wysoki"),
        2 => {
            t!("▲ Средняя", "▲ Medium", ar: "▲ متوسطة", ja: "▲ 中", pt: "▲ Média", zh: "▲ 中", es: "▲ Media", de: "▲ Mittel", fr: "▲ Moyenne", tr: "→ Orta", tw: "▲ 中", uk: "▲ Середня", pl: "▲ Średni")
        }
        1 => t!("● Низкая", "● Low", ar: "● منخفضة", ja: "● 低", pt: "● Baixa", zh: "● 低", es: "● Baja", de: "● Niedrig", fr: "● Faible", tr: "↓ Düşük", tw: "● 低", uk: "● Низька", pl: "● Niski"),
        0 => "",
    }
}
pub fn severity_word(sev: u8) -> &'static str {
    match sev {
        3.. => t!("Высокая", "High", ar: "عالية", ja: "高", pt: "Alta", zh: "高", es: "Alta", de: "Hoch", fr: "Élevée", tr: "Yüksek", tw: "高", uk: "Висока", pl: "Wysoki"),
        2 => t!("Средняя", "Medium", ar: "متوسط", ja: "中", pt: "Média", zh: "中", es: "Media", de: "Mittel", fr: "Moyenne", tr: "Orta", tw: "中", uk: "Середня", pl: "Średni"),
        _ => t!("Низкая", "Low", ar: "منخفضة", ja: "低", pt: "Baixa", zh: "低", es: "Baja", de: "Niedrig", fr: "Faible", tr: "Düşük", tw: "低", uk: "Низька", pl: "Niski"),
    }
}
pub fn state_name(s: State) -> &'static str {
    match s {
        State::Running => {
            t!("Выполняется", "Running", ar: "قيد التشغيل", ja: "実行中", pt: "Em execução", zh: "正在运行", es: "En ejecución", de: "Wird ausgeführt", fr: "En cours d’exécution", tr: "Çalışıyor", tw: "執行中", uk: "Виконується", pl: "Uruchomione")
        }
        State::Sleeping => t!("Ждёт", "Waiting", de: "Wartet", es: "En espera", fr: "En attente", pl: "Czeka", pt: "Aguardando", it: "In attesa", uk: "Чекає", ja: "待機中", zh: "等待中"),
        State::Blocked => {
            t!("Ждёт диск", "Waiting for disk", de: "Wartet auf Datenträger", es: "Espera al disco", fr: "Attend le disque", pl: "Czeka na dysk", pt: "Aguardando o disco", it: "Attende il disco", uk: "Чекає на диск", ja: "ディスク待ち", zh: "等待磁盘")
        }
        State::Stopped => {
            t!("Приостановлен", "Suspended", ar: "معلّق", ja: "中断中", pt: "Suspenso", zh: "已挂起", es: "Suspendido", de: "Angehalten", fr: "Suspendu", tr: "Askıya alınmış", tw: "已暫停", uk: "Призупинено", pl: "Wstrzymany")
        }
        State::Zombie => t!("Завершён", "Ended", de: "Beendet", es: "Terminado", fr: "Terminé", pl: "Zakończony", pt: "Encerrado", it: "Terminato", uk: "Завершено", ja: "終了済み", zh: "已结束"),
    }
}
/// From here on a process only gets what others leave over.
pub(crate) const LOW: i32 = 10;
/// The name of a rank, with the number behind it where it is none of those that can be chosen.
pub fn rank_name(nice: i32) -> String {
    let ranks = crate::sys::process::ranks();
    if let Some(r) = ranks.iter().find(|r| r.1 == nice) {
        return r.0.to_string();
    }
    let i = match nice {
        ..=-15 => 0,
        -14..=-8 => 1,
        -7..=-1 => 2,
        0 => 3,
        1..LOW => 4,
        _ => 5,
    };
    format!("{} ({nice})", ranks[i].0)
}

pub(super) fn worst(d: &Data, p: &Proc) -> u8 {
    d.reasons.get(&p.pid).into_iter().flatten().map(|r| r.weight).max().unwrap_or(0).min(3)
}
pub(super) fn tip_for(reasons: &HashMap<u32, Vec<Reason>>, procs: &[&Proc]) -> String {
    let mut by_text: Vec<(u8, &str, Vec<u32>)> = vec![];
    for p in procs {
        for r in reasons.get(&p.pid).into_iter().flatten() {
            match by_text.iter_mut().find(|e| e.1 == r.text) {
                Some(e) => e.2.push(p.pid),
                None => by_text.push((r.weight, &r.text, vec![p.pid])),
            }
        }
    }
    if by_text.is_empty() {
        return String::new();
    }
    by_text.sort_by_key(|e| std::cmp::Reverse(e.0));
    let all = by_text.len();
    let mut s = String::from(
        t!("Почему помечено:", "Why flagged:", ar: "سبب وضع العلامة:", ja: "フラグが付いた理由:", pt: "Por que foi sinalizado:", zh: "标记原因：", es: "Por qué se marcó:", de: "Grund der Markierung:", fr: "Pourquoi signalé :", tr: "İşaretlenme nedeni:", tw: "標記原因：", uk: "Чому позначено:", pl: "Powód oznaczenia:"),
    );
    for (sev, text, pids) in by_text.into_iter().take(6) {
        let who = match pids.len() {
            1 if procs.len() > 1 => format!(" [PID {}]", pids[0]),
            1 => String::new(),
            n => {
                tf!(" (процессов: {})", " (processes: {})", ar: " (العمليات: {})", ja: " (プロセス: {})", pt: " (processos: {})", zh: " （进程数：{}）", es: " (procesos: {})", de: " (Prozesse: {})", fr: " (processus : {})", tr: " (işlemler: {})", tw: " （處理程序數：{}）", uk: " (процесів: {})", pl: " (procesy: {})", n)
            }
        };
        s += &format!("\n{}: {text}{who}", severity_word(sev));
    }
    if all > 6 {
        s += &tf!("\n… и ещё причин: {}", "\n… and {} more reasons", ar: "\n… و{} من الأسباب الأخرى", ja: "\n… ほか {} 件の理由", pt: "\n… e mais {} motivos", zh: "\n…以及另外 {} 个原因", es: "\n… y {} motivos más", de: "\n… und {} weitere Gründe", fr: "\n… et {} autres raisons", tr: "\n· ve {} neden daha", tw: "\n…以及另外 {} 個原因", uk: "\n… і ще причин: {}", pl: "\n… i jeszcze {} powodów", all - 6);
    }
    s
}

/// What the processes of a row take together.
pub(super) struct Sums {
    pub cpu: f32,
    pub mem: u64,
    pub disk: Option<f64>,
    pub net: Option<f64>,
    pub gpu: Option<f32>,
}
impl Sums {
    pub fn of(procs: &[&Proc]) -> Sums {
        let add = |f: fn(&Proc) -> Option<f64>| procs.iter().filter_map(|p| f(p)).reduce(|a, b| a + b);
        Sums {
            cpu: procs.iter().map(|p| p.cpu).sum(),
            mem: procs.iter().map(|p| p.mem).sum(),
            disk: add(|p| p.disk),
            net: add(|p| p.net),
            gpu: add(|p| p.gpu.map(f64::from)).map(|v| v.min(100.0) as f32),
        }
    }
    /// Texts, heat and sort keys for the five columns in a row.
    fn cells(&self, net_bytes: bool) -> [(String, Option<(f32, f32)>, f64); 5] {
        let opt = |v: Option<f64>| v.unwrap_or(0.0);
        [
            (fmt_cpu(self.cpu), Some((self.cpu, 40.0)), tenths(self.cpu.into())),
            (fmt_mem(self.mem), Some((self.mem as f32, 1.5e9)), shown_mem(self.mem)),
            (fmt_disk(self.disk), Some((opt(self.disk) as f32, 5e6)), self.disk.map_or(f64::NAN, |v| tenths(v / 1_048_576.0))),
            (fmt_net(self.net, net_bytes), Some((opt(self.net) as f32, 5e6)), self.net.map_or(f64::NAN, |v| tenths(v * 8.0 / 1e6))),
            (fmt_gpu(self.gpu), Some((self.gpu.unwrap_or(0.0), 40.0)), f64::from(self.gpu.unwrap_or(0.0)).round()),
        ]
    }
}
/// The five columns with sums, with `before` on their left.
pub(super) fn with_sums(d: &Data, before: Vec<(String, f64)>, members: &[&Proc]) -> Row {
    let mut r = Row { pids: members.iter().map(|p| p.pid).collect(), ..Default::default() };
    for (text, v) in before {
        r.cells.push(text);
        r.sortv.push(v);
        r.heat.push(None);
    }
    for (text, heat, v) in Sums::of(members).cells(d.show.net_bytes) {
        r.cells.push(text);
        r.sortv.push(v);
        r.heat.push(heat);
    }
    r
}
fn status(members: &[&Proc]) -> &'static str {
    if members.iter().all(|p| p.state == State::Stopped) {
        t!("Приостановлен", "Suspended", ar: "معلّق", ja: "中断中", pt: "Suspenso", zh: "已挂起", es: "Suspendido", de: "Angehalten", fr: "Suspendu", tr: "Askıya alınmış", tw: "已暫停", uk: "Призупинено", pl: "Wstrzymany")
    } else if members.iter().all(|p| p.state == State::Zombie) {
        state_name(State::Zombie)
    } else if members.iter().all(|p| p.nice >= LOW) {
        t!("Эффективность", "Efficiency", ar: "الكفاءة", ja: "効率", pt: "Eficiência", zh: "能效", es: "Eficiencia", de: "Effizienz", fr: "Efficacité", tr: "Verimlilik", tw: "效率", uk: "Ефективність", pl: "Wydajność energetyczna")
    } else {
        ""
    }
}
/// A row of the page Processes.
pub(super) fn proc_row(d: &Data, key: String, name: String, members: &[&Proc]) -> Row {
    let sev = if d.show.suspicious { members.iter().map(|p| worst(d, p)).max().unwrap_or(0) } else { 0 };
    let mut r = with_sums(d, vec![(name, f64::NAN), (status(members).into(), f64::NAN)], members);
    let first = members[0];
    let same = |f: fn(&Proc) -> &str| if members.iter().all(|p| f(p) == f(first)) { f(first).to_string() } else { String::new() };
    let one = members.len() == 1;
    for (text, v) in [
        (severity(sev).to_string(), f64::from(sev)),
        (if one { first.pid.to_string() } else { String::new() }, if one { first.pid.into() } else { f64::NAN }),
        (same(|p| &p.user), f64::NAN),
        (same(|p| p.unit.as_deref().unwrap_or("")), f64::NAN),
        (if one { first.cmd.clone() } else { String::new() }, f64::NAN),
    ] {
        r.cells.push(text);
        r.sortv.push(v);
        r.heat.push(None);
    }
    r.key = key;
    r.icon = members.iter().find_map(|p| p.icon.clone());
    r.sev = sev;
    if sev > 0 {
        r.tip = tip_for(&d.reasons, members);
    }
    r
}

/// Helpers that work for the program that started them and have no name anybody knows.
pub(super) fn is_helper(p: &Proc) -> bool {
    p.app.is_none() && (p.name.starts_with("WebKit") || p.name.contains("crashpad"))
}
/// They are counted with it: up the chain of parents to the first other program.
pub(super) fn host_of<'a>(by_pid: &HashMap<u32, &'a Proc>, mut p: &'a Proc) -> &'a Proc {
    for _ in 0..8 {
        match by_pid.get(&p.ppid) {
            // What pid 1 took over has no host any more.
            Some(&parent) if is_helper(p) && parent.pid > 1 => p = parent,
            _ => break,
        }
    }
    p
}

/// A heading and its rows, or nothing where there are no rows.
pub(super) fn section(title: &str, key: &str, n: usize, rows: Vec<Row>) -> Vec<Row> {
    if rows.is_empty() {
        return vec![];
    }
    let head = Row { key: key.into(), header: true, cells: vec![format!("{title} ({n})")], ..Default::default() };
    std::iter::once(head).chain(rows).collect()
}
/// The row to land on when the keys point at `t`: `t` itself, or the nearest one that is no heading, on the way first.
pub fn skip_header(rows: &[Row], t: usize, down: bool) -> usize {
    let after = |from: usize| (from..rows.len()).find(|&i| !rows[i].header);
    let before = |to: usize| (0..to.min(rows.len())).rev().find(|&i| !rows[i].header);
    if down { after(t).or_else(|| before(t)) } else { before(t + 1).or_else(|| after(t + 1)) }.unwrap_or(t)
}

/// Sort keys are rounded as the cell is: 0.01 % and 0.02 % both read `0%`, and going by digits nobody sees would swap
/// such rows with every reading.
pub(super) fn tenths(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}
pub(super) fn shown_mem(bytes: u64) -> f64 {
    let mb = bytes as f64 / 1_048_576.0;
    if mb >= 100.0 {
        mb.round()
    } else {
        tenths(mb)
    }
}
/// By a column. Processes that are equal there go by name and number, so that the many at 0 % stay where they are. A
/// number nobody knows is last in both directions.
pub(super) fn sort_rows<T>(rows: &mut [T], (ci, desc): (usize, bool), row: impl Fn(&T) -> &Row) {
    if rows.len() < 2 {
        return;
    }
    let number = |x: &T| row(x).sortv.get(ci).copied().unwrap_or(f64::NAN);
    let text = |x: &T| row(x).cells.get(ci).map(|s| s.to_lowercase());
    if rows.iter().any(|x| !row(x).pids.is_empty()) {
        rows.sort_by_cached_key(|x| (row(x).cells.first().map(|s| s.to_lowercase()), row(x).pids.iter().min().copied()));
    }
    if rows.iter().all(|x| number(x).is_nan()) {
        if desc {
            rows.sort_by_cached_key(|x| std::cmp::Reverse(text(x)));
        } else {
            rows.sort_by_cached_key(text);
        }
        return;
    }
    rows.sort_by(|a, b| {
        let (x, y) = (number(a), number(b));
        x.is_nan().cmp(&y.is_nan()).then(if desc { y.total_cmp(&x) } else { x.total_cmp(&y) })
    });
}
pub(super) fn sort_pairs(v: &mut [(Row, Vec<Row>)], sort: (usize, bool)) {
    sort_rows(v, sort, |pair| &pair.0);
    for (_, kids) in v {
        sort_rows(kids, sort, |r| r);
    }
}

/// Keeps the order somebody is looking at and pointing at while the numbers change, so that no row goes away from under
/// the pointer. New rows come right below their group (keys are `group#pid`), new groups at the end of their section, and
/// every row stays under the heading it was made under.
pub fn keep_order(rows: Vec<Row>, order: &[String]) -> Vec<Row> {
    let pos: HashMap<&str, usize> = order.iter().enumerate().map(|(i, k)| (k.as_str(), i)).collect();
    let mut section = 0;
    let mut ranked: Vec<((usize, usize), Row)> = rows
        .into_iter()
        .map(|r| {
            section += usize::from(r.header);
            let parent = || r.key.rsplit_once('#').filter(|_| r.depth > 0).and_then(|(p, _)| pos.get(p));
            let rank = if r.header {
                0
            } else if let Some(&p) = pos.get(r.key.as_str()) {
                p * 2 + 1
            } else if let Some(&p) = parent() {
                p * 2 + 2
            } else {
                usize::MAX
            };
            ((section, rank), r)
        })
        .collect();
    ranked.sort_by_key(|(rank, _)| *rank);
    ranked.into_iter().map(|(_, r)| r).collect()
}

/// These processes and all they have started, without what the session needs. A number can have belonged to another
/// process before: nothing is older than what it was started by.
pub fn tree(procs: &[Proc], roots: &[u32]) -> Vec<u32> {
    let began: HashMap<u32, i64> = procs.iter().map(|p| (p.pid, p.started)).collect();
    let mut kids: HashMap<u32, Vec<u32>> = HashMap::new();
    for p in procs.iter().filter(|p| !p.vital && began.get(&p.ppid).is_some_and(|&b| p.started >= b)) {
        kids.entry(p.ppid).or_default().push(p.pid);
    }
    let (mut out, mut seen) = (roots.to_vec(), roots.iter().copied().collect::<HashSet<_>>());
    let mut i = 0;
    while i < out.len() {
        let more: Vec<u32> = kids.get(&out[i]).into_iter().flatten().copied().filter(|&p| seen.insert(p)).collect();
        out.extend(more);
        i += 1;
    }
    out
}

/// What the session or the computer cannot do without, of what these services run.
pub fn held_up_by(procs: &[Proc], services: &[Service]) -> Vec<Proc> {
    procs.iter().filter(|p| p.vital && services.iter().any(|s| s.pid == p.pid)).cloned().collect()
}

/// Those of `procs` that have not ended since.
pub fn still_there(procs: Vec<Proc>, now: &[Proc]) -> Vec<Proc> {
    let now: HashMap<u32, &Proc> = now.iter().map(|p| (p.pid, p)).collect();
    procs.into_iter().filter(|p| now.get(&p.pid).is_some_and(|q| q.started == p.started && q.state != State::Zombie)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_sort_preserves_ties_and_keeps_children_with_their_group() {
        let named = |name: &str| Row { cells: vec![name.into()], sortv: vec![f64::NAN], ..Default::default() };
        let mut groups = [(named("alfa"), vec![named("a"), named("B"), named("b")]), (Row::default(), vec![]), (named("bravo"), vec![]), (named("ALFA"), vec![])];
        sort_pairs(&mut groups, (0, true));
        assert_eq!(groups.each_ref().map(|g| g.0.cells.first().map(String::as_str)), [Some("bravo"), Some("alfa"), Some("ALFA"), None]);
        let names = |kids: &[Row]| kids.iter().map(|r| r.cells[0].clone()).collect::<Vec<_>>();
        assert_eq!(names(&groups[1].1), ["B", "b", "a"]);
        sort_pairs(&mut groups, (0, false));
        assert!(groups[0].0.cells.is_empty());
        assert_eq!(names(&groups[1].1), ["a", "B", "b"]);
    }
    #[test]
    fn unknown_numbers_are_last_in_both_directions() {
        let num = |name: &str, v: f64| Row { key: name.into(), cells: vec![name.into(), String::new()], sortv: vec![f64::NAN, v], ..Default::default() };
        for (desc, want) in [(false, ["low", "high", "none", "none2"]), (true, ["high", "low", "none", "none2"])] {
            let mut rows = vec![num("none", f64::NAN), num("high", 9.0), num("none2", f64::NAN), num("low", 1.0)];
            sort_rows(&mut rows, (1, desc), |r| r);
            assert_eq!(rows.iter().map(|r| r.key.as_str()).collect::<Vec<_>>(), want);
        }
    }
    #[test]
    fn what_reads_the_same_sorts_the_same() {
        assert_eq!(tenths(0.01), tenths(0.049));
        assert!(tenths(0.06) > tenths(0.01));
        assert_eq!(shown_mem(200 << 20), shown_mem((200 << 20) + 9000));
        assert!(shown_mem(99 << 20) < shown_mem(100 << 20) && shown_mem(73 << 20) < shown_mem((73 << 20) + 200_000));
    }
    #[test]
    fn a_held_list_keeps_every_row_under_its_heading() {
        let head = |k: &str| Row { key: k.into(), header: true, ..Default::default() };
        let row = |k: &str, depth| Row { key: k.into(), depth, ..Default::default() };
        let order: Vec<String> = ["bg", "b", "a", "a#1", "tool"].map(String::from).to_vec();
        // Meanwhile "win" is new, "tool" got a window, and "a" has one more process.
        let rows = vec![head("windows"), row("tool", 0), row("win", 0), head("bg"), row("a", 0), row("a#1", 1), row("a#2", 1), row("b", 0), row("new", 0)];
        let got: Vec<String> = keep_order(rows, &order).into_iter().map(|r| r.key).collect();
        assert_eq!(got, ["windows", "tool", "win", "bg", "b", "a", "a#2", "a#1", "new"]);
    }
    #[test]
    fn a_tree_leaves_out_the_vital_and_reused_numbers() {
        let p = |pid, ppid, started, vital| Proc { pid, ppid, started, vital, ..Default::default() };
        let procs = [p(1, 0, 100, false), p(2, 1, 150, false), p(3, 2, 150, false), p(4, 1, 50, false), p(5, 1, 200, true), p(6, 5, 250, false), p(7, 99, 300, false)];
        let mut got = tree(&procs, &[1]);
        got.sort();
        assert_eq!(got, [1, 2, 3]);
        assert_eq!(tree(&procs, &[99]), [99]);
        assert_eq!(tree(&procs, &[1, 2]).len(), 3, "none of them twice");
    }
    #[test]
    fn a_service_that_holds_up_the_session_is_known() {
        let p = |pid, vital| Proc { pid, vital, ..Default::default() };
        let s = |pid| Service { pid, ..Default::default() };
        let procs = [p(1, true), p(20, true), p(30, false), p(40, true)];
        let of = |all: &[Service]| held_up_by(&procs, all).iter().map(|p| p.pid).collect::<Vec<_>>();
        assert_eq!(of(&[s(20), s(30), s(0)]), [20]);
        assert!(of(&[s(30), s(0)]).is_empty(), "one that can go, and one that does not run");
    }
    #[test]
    fn those_that_are_left_stay_meant_whatever_came_and_went() {
        let p = |pid, started| Proc { pid, started, ..Default::default() };
        let now = [p(1, 10), p(2, 99), Proc { state: State::Zombie, ..p(3, 10) }, p(5, 50)];
        let left = still_there(vec![p(1, 10), p(2, 10), p(3, 10), p(4, 10)], &now);
        assert_eq!(left.iter().map(|p| p.pid).collect::<Vec<_>>(), [1]);
    }
    #[test]
    fn ranks_between_the_known_ones_have_their_number() {
        assert_eq!(rank_name(0), "Normal");
        assert_eq!(rank_name(19), "Low");
        assert_eq!((rank_name(10), rank_name(-11), rank_name(3)), ("Low (10)".into(), "High (-11)".into(), "Below normal (3)".into()));
    }
}
