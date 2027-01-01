//! The rows of each page.
use super::rows::{child_name, friendly, host_of, is_helper, proc_row, section, shown_mem, sort_pairs, sort_rows, tenths, with_sums, worst};
use super::search::Query;
use super::{fmt_cpu, fmt_cpu_time, fmt_disk, fmt_gpu, fmt_mem, fmt_net, rank_name, severity, state_name, Data, Page, Row};
use crate::data::Proc;
use crate::store::Rule;
use smooth_kit::{fmt, t, tf};
use std::collections::{BTreeMap, HashMap, HashSet};

pub struct BuildCtx<'a> {
    pub page: Page,
    pub search: &'a str,
    /// Keys of the groups that are open.
    pub expanded: &'a HashSet<String>,
    pub sort: (usize, bool),
}

pub fn build_rows(d: &Data, c: &BuildCtx) -> Vec<Row> {
    let q = c.search.trim().to_lowercase();
    let mut rows = match c.page {
        Page::Processes => return processes(d, c, &q),
        Page::Users => return users(d, c, &q),
        Page::Details => details(d, &q),
        Page::Services => services(d, &q),
        Page::Startup => startup(d, &q),
        Page::History => history(d, &q),
        Page::Minutes => minutes(d, &q),
        Page::Rules => rules(&d.rules, &q),
        Page::Performance | Page::Boost | Page::Settings => vec![],
    };
    sort_rows(&mut rows, c.sort, |r| r);
    rows
}

/// A thread of the kernel: a child of `kthreadd`, or that one itself.
fn of_kernel(p: &Proc) -> bool {
    p.pid == 2 || p.ppid == 2
}
fn seen(d: &Data) -> impl Iterator<Item = &Proc> {
    let all = d.show.kernel;
    d.snap.procs.iter().filter(move |p| all || !of_kernel(p))
}
/// Processes with the same key are one row.
fn group_key(p: &Proc) -> String {
    match &p.app {
        Some(a) => format!("app:{a}"),
        // `kworker/3:1-events` is one of many.
        None if of_kernel(p) => format!("kernel:{}", p.name.split('/').next().unwrap_or(&p.name)),
        None => p.name.to_lowercase(),
    }
}
fn flat(v: Vec<(Row, Vec<Row>)>) -> Vec<Row> {
    v.into_iter().flat_map(|(head, kids)| std::iter::once(head).chain(kids)).collect()
}

fn processes(d: &Data, c: &BuildCtx, q: &str) -> Vec<Row> {
    let query = Query::new(d, q);
    let mut groups: BTreeMap<String, Vec<&Proc>> = BTreeMap::new();
    let by_pid: HashMap<u32, &Proc> = d.snap.procs.iter().map(|p| (p.pid, p)).collect();
    for p in seen(d) {
        groups.entry(group_key(host_of(&by_pid, p))).or_default().push(p);
    }
    let hit = [0, 1, 2, 3].map(|s| d.show.suspicious && !q.is_empty() && severity(s).to_lowercase().contains(q));
    // Where nobody tells us about windows, an app is what stands in the menu of apps.
    let (mut apps, mut others) = (vec![], vec![]);
    for (key, mut members) in groups {
        // The app gives the group its name, and always the same process of it.
        members.sort_by_key(|p| (is_helper(p), p.pid));
        let found: Vec<&Proc> = members.iter().copied().filter(|p| query.finds(p) || hit[usize::from(worst(d, p))]).collect();
        if found.is_empty() {
            continue;
        }
        let many = members.len() > 1;
        // A search that found only some of the processes opens the group on them. Helpers come with their app.
        let own = |v: &[&Proc]| v.iter().filter(|p| is_helper(p) == is_helper(members[0])).count();
        let part = own(&found) < own(&members);
        let named = members.iter().find(|p| p.app_name.is_some()).unwrap_or(&members[0]);
        let base = friendly(named);
        let open = c.expanded.contains(&key);
        let mut head = proc_row(d, key.clone(), if many { format!("{base} ({})", members.len()) } else { base.to_string() }, &members);
        (head.expandable, head.expanded) = (many, many && (open || part));
        let kids = if head.expanded { children(d, &key, if open { &members } else { &found }) } else { vec![] };
        let app = members.iter().any(|p| if d.snap.titles { p.title.is_some() } else { p.shown });
        if app && d.show.sections { &mut apps } else { &mut others }.push((head, kids));
    }
    sort_pairs(&mut apps, c.sort);
    sort_pairs(&mut others, c.sort);
    if !d.show.sections {
        return flat(others);
    }
    let (a, o) = (apps.len(), others.len());
    let mut rows = section(
        t!("Приложения", "Apps", de: "Apps", es: "Aplicaciones", fr: "Applications", pl: "Aplikacje", pt: "Aplicativos", it: "App", uk: "Програми", ja: "アプリ", zh: "应用", tw: "應用程式", tr: "Uygulamalar"),
        "section:apps",
        a,
        flat(apps),
    );
    rows.extend(section(t!("Фоновые процессы", "Background processes", ar: "العمليات في الخلفية", ja: "バックグラウンド プロセス", pt: "Processos em segundo plano", zh: "后台进程", es: "Procesos en segundo plano", de: "Hintergrundprozesse", fr: "Processus en arrière-plan", tr: "Arka plan işlemleri", tw: "背景處理程序", uk: "Фонові процеси", pl: "Procesy w tle"), "section:background", o, flat(others)));
    rows
}
fn children(d: &Data, key: &str, procs: &[&Proc]) -> Vec<Row> {
    procs.iter().map(|p| Row { depth: 1, ..proc_row(d, format!("{key}#{}", p.pid), child_name(p), &[p]) }).collect()
}

fn users(d: &Data, c: &BuildCtx, q: &str) -> Vec<Row> {
    let query = Query::new(d, q);
    let mut groups: BTreeMap<&str, Vec<&Proc>> = BTreeMap::new();
    for p in seen(d) {
        groups.entry(&p.user).or_default().push(p);
    }
    let mut out = vec![];
    for (user, mut members) in groups {
        members.sort_by_key(|p| p.pid);
        let here = d.sessions.iter().filter(|s| s.user == user).max_by_key(|s| (s.own, s.active));
        let real = here.map(|s| s.real_name.trim()).filter(|r| !r.is_empty() && *r != user);
        let name = real.map_or_else(|| user.to_string(), |r| format!("{r} ({user})"));
        let named = name.to_lowercase().contains(q);
        let found: Vec<&Proc> = members.iter().copied().filter(|p| named || query.finds(p)).collect();
        if found.is_empty() {
            continue;
        }
        let key = format!("user:{user}");
        let open = c.expanded.contains(&key);
        let status = match here {
            Some(s) if s.remote => t!("Удалённо", "Remote", de: "Remote", es: "Remoto", fr: "À distance", pl: "Zdalnie", pt: "Remoto", it: "Remoto", uk: "Віддалено", ja: "リモート", zh: "远程"),
            Some(s) if s.active => {
                t!("В системе", "Signed in", de: "Angemeldet", es: "Sesión iniciada", fr: "Connecté", pl: "Zalogowano", pt: "Conectado", it: "Connesso", uk: "У системі", ja: "サインイン中", zh: "已登录")
            }
            Some(_) => {
                t!("Отключён", "In the background", de: "Im Hintergrund", es: "En segundo plano", fr: "En arrière-plan", pl: "W tle", pt: "Em segundo plano", it: "In background", uk: "У фоні", ja: "バックグラウンド", zh: "后台")
            }
            None => "",
        };
        let mut head = with_sums(d, vec![(name, f64::NAN), (status.into(), f64::NAN), (members.len().to_string(), members.len() as f64)], &members);
        head.icon = here.and_then(|s| s.face.as_ref()).map(|f| f.to_string_lossy().into_owned());
        (head.key, head.expandable, head.expanded) = (key.clone(), true, open || found.len() < members.len());
        let kids = if head.expanded {
            let kid = |p: &&Proc| {
                let mut r = with_sums(d, vec![(child_name(p), f64::NAN), (state_name(p.state).into(), f64::NAN), (String::new(), f64::NAN)], &[p]);
                (r.key, r.depth, r.icon) = (format!("{key}#{}", p.pid), 1, p.icon.clone());
                r
            };
            if open { &members } else { &found }.iter().map(kid).collect()
        } else {
            vec![]
        };
        out.push((head, kids));
    }
    sort_pairs(&mut out, c.sort);
    flat(out)
}

/// A row without groups and heat, from its texts and the numbers to sort by.
fn plain<const N: usize>(key: String, cells: [(String, f64); N]) -> Row {
    let (cells, sortv) = cells.into_iter().unzip();
    Row { key, cells, sortv, heat: vec![None; N], ..Default::default() }
}
fn text(s: impl Into<String>) -> (String, f64) {
    (s.into(), f64::NAN)
}

fn details(d: &Data, q: &str) -> Vec<Row> {
    let query = Query::new(d, q);
    let find = |p: &&Proc| query.finds(p) || query.finds_args(&p.cmd) || p.user.to_lowercase() == q;
    seen(d)
        .filter(find)
        .map(|p| {
            let cells = [
                text(&p.name),
                (p.pid.to_string(), p.pid.into()),
                text(state_name(p.state)),
                text(&p.user),
                (fmt_cpu(p.cpu), tenths(p.cpu.into())),
                (fmt_mem(p.mem), shown_mem(p.mem)),
                (fmt_mem(p.virt), shown_mem(p.virt)),
                (fmt_disk(p.disk), p.disk.map_or(f64::NAN, |v| tenths(v / 1_048_576.0))),
                // The highest rank is the most of it.
                (rank_name(p.nice), f64::from(-p.nice)),
                (p.threads.to_string(), p.threads.into()),
                text(&p.cmd),
                (p.ppid.to_string(), p.ppid.into()),
                (fmt_cpu(p.avg), tenths(p.avg.into())),
                (fmt_net(p.net, d.show.net_bytes), p.net.map_or(f64::NAN, |v| tenths(v * 8.0 / 1e6))),
                (fmt_gpu(p.gpu), f64::from(p.gpu.unwrap_or(0.0)).round()),
                (if p.started > 0 { fmt::friendly(p.started) } else { String::new() }, p.started as f64),
                text(p.unit.as_deref().unwrap_or("")),
                text(p.boxed.unwrap_or("")),
                text(p.exe.as_deref().map(|e| e.to_string_lossy()).unwrap_or_default()),
            ];
            Row { icon: p.icon.clone(), pids: vec![p.pid], ..plain(p.pid.to_string(), cells) }
        })
        .collect()
}

/// The key of a service: two can have the same name, one of the system and one of the user.
pub(crate) fn service_key(s: &crate::sys::services::Service) -> String {
    format!("{}{}", if s.user { "user/" } else { "" }, s.id)
}
fn start_name(s: &str) -> &str {
    match s {
        "enabled" | "enabled-runtime" => {
            t!("Автоматически", "Automatic", de: "Automatisch", es: "Automático", fr: "Automatique", pl: "Automatycznie", pt: "Automático", it: "Automatico", uk: "Автоматично", ja: "自動", zh: "自动")
        }
        "disabled" => t!("Вручную", "Manual", de: "Manuell", es: "Manual", fr: "Manuel", pl: "Ręcznie", pt: "Manual", it: "Manuale", uk: "Вручну", ja: "手動", zh: "手动"),
        "static" | "indirect" | "generated" | "transient" | "alias" => {
            t!("По требованию", "When needed", de: "Bei Bedarf", es: "Cuando hace falta", fr: "À la demande", pl: "Na żądanie", pt: "Quando necessário", it: "Se serve", uk: "За потреби", ja: "必要時", zh: "按需")
        }
        "masked" | "masked-runtime" => {
            t!("Запрещена", "Blocked", de: "Gesperrt", es: "Bloqueado", fr: "Bloqué", pl: "Zablokowana", pt: "Bloqueado", it: "Bloccato", uk: "Заборонено", ja: "ブロック", zh: "已屏蔽")
        }
        other => other,
    }
}
fn services(d: &Data, q: &str) -> Vec<Row> {
    let find = |s: &&crate::sys::services::Service| q.is_empty() || s.id.to_lowercase().contains(q) || s.about.to_lowercase().contains(q) || s.pid != 0 && s.pid.to_string() == q;
    d.services
        .iter()
        .flatten()
        .filter(find)
        .map(|s| {
            let state = if s.failed {
                t!("Сбой", "Failed", de: "Fehler", es: "Error", fr: "Échec", pl: "Błąd", pt: "Falhou", it: "Errore", uk: "Збій", ja: "失敗", zh: "失败")
            } else if s.running {
                t!("Выполняется", "Running", ar: "قيد التشغيل", ja: "実行中", pt: "Em execução", zh: "正在运行", es: "En ejecución", de: "Wird ausgeführt", fr: "En cours d’exécution", tr: "Çalışıyor", tw: "執行中", uk: "Виконується", pl: "Uruchomione")
            } else {
                t!("Остановлена", "Stopped", ar: "متوقف", ja: "停止", pt: "Parado", zh: "已停止", es: "Detenido", de: "Beendet", fr: "Arrêté", tr: "Durmuş", tw: "已停止", uk: "Зупинено", pl: "Zatrzymane")
            };
            let cells = [
                text(s.id.strip_suffix(".service").unwrap_or(&s.id)),
                (if s.pid != 0 { s.pid.to_string() } else { String::new() }, if s.pid != 0 { s.pid.into() } else { f64::NAN }),
                text(&s.about),
                text(state),
                text(start_name(&s.start)),
                (s.mem.map(fmt_mem).unwrap_or_default(), s.mem.map_or(f64::NAN, shown_mem)),
                text(if s.user { t!("Пользователь", "User", ar: "المستخدم", ja: "ユーザー", pt: "Usuário", zh: "用户", es: "Usuario", de: "Benutzer", fr: "Utilisateur", tr: "Kullanıcı", tw: "使用者", uk: "Користувач", pl: "Użytkownik") } else { t!("Системная", "System", ar: "النظام", ja: "システム", pt: "Sistema", zh: "系统", es: "Sistema", fr: "Système", tr: "Sistem", tw: "系統", uk: "Системна", de: "System", pl: "Systemowy") }),
            ];
            Row { pids: if s.pid != 0 { vec![s.pid] } else { vec![] }, sev: if s.failed { 3 } else { 0 }, ..plain(service_key(s), cells) }
        })
        .collect()
}

fn startup(d: &Data, q: &str) -> Vec<Row> {
    let row = |s: &crate::sys::startup::Item| {
        let cells = [
            text(&s.name),
            text(&s.publisher),
            text(if s.enabled { t!("Включено", "Enabled", ar: "مفعّل", ja: "有効", pt: "Ativada", zh: "已启用", es: "Activada", de: "Aktiviert", fr: "Activée", tr: "Etkin", tw: "已啟用", ko: "사용", uk: "Увімкнено", pl: "Włączone") } else { t!("Отключено", "Disabled", ar: "معطّل", ja: "無効", pt: "Desativada", zh: "已禁用", es: "Deshabilitada", de: "Deaktiviert", fr: "Désactivé", tr: "Devre dışı", tw: "已停用", uk: "Вимкнено", pl: "Wyłączone") }),
            (s.impact.map_or("—".into(), |ms| tf!("+{} с", "+{} s", ar: "+{} ث", ja: "+{} 秒", pt: "+{} s", zh: "+{} 秒", es: "+{} s", tr: "+{} sn", tw: "+{} 秒", uk: "+{} с", de: "+{} s", pl: "+{} s", fmt::number(f64::from(ms) / 1000.0, 1))), s.impact.map_or(f64::NAN, f64::from)),
            text(&s.command),
        ];
        let needed = t!("Этот пункт нужен рабочему столу.", "The desktop needs this one.", de: "Der Desktop braucht diesen Eintrag.", es: "El escritorio necesita este elemento.", fr: "Le bureau a besoin de cet élément.", pl: "Pulpit potrzebuje tej pozycji.", pt: "A área de trabalho precisa deste item.", it: "Il desktop ha bisogno di questa voce.", uk: "Цей елемент потрібен робочому столу.");
        let tip = format!("{}{}", s.file.display(), if s.vital { format!("\n{needed}") } else { String::new() });
        Row { icon: s.icon.clone(), tip, ..plain(s.id.clone(), cells) }
    };
    d.startup.iter().flatten().map(row).filter(|r| q.is_empty() || [0, 1, 4].iter().any(|&i| r.cells[i].to_lowercase().contains(q))).collect()
}

fn history(d: &Data, q: &str) -> Vec<Row> {
    let row = |h: &crate::store::Past| {
        let cells = [
            text(if h.name.is_empty() { &h.app } else { &h.name }),
            (fmt_cpu_time(h.cpu), h.cpu.round()),
            (fmt_mem(h.mem), shown_mem(h.mem)),
            (fmt::size(h.disk), h.disk as f64),
            (fmt::size(h.net), h.net as f64),
        ];
        Row { icon: h.icon.clone(), ..plain(h.app.clone(), cells) }
    };
    d.history.iter().flatten().map(row).filter(|r| q.is_empty() || r.cells[0].to_lowercase().contains(q)).collect()
}

fn minutes(d: &Data, q: &str) -> Vec<Row> {
    let row = |(when, m): &(String, crate::store::Minute)| {
        let cells = [
            (when.clone(), m.at as f64),
            (fmt_cpu(m.cpu), m.cpu.into()),
            (fmt_gpu(Some(m.mem)), m.mem.round().into()),
            (fmt::size(m.disk), m.disk as f64),
            (fmt::size(m.net), m.net as f64),
            text(&m.top),
        ];
        plain(m.at.to_string(), cells)
    };
    let found = |r: &Row| q.is_empty() || [0, 5].iter().any(|&i| r.cells[i].to_lowercase().contains(q));
    d.minutes.iter().flatten().map(row).filter(found).collect()
}

/// What a rule does, in words.
fn rule_does(r: &Rule) -> String {
    let mut v: Vec<String> = vec![];
    if let Some(n) = r.nice {
        v.push(format!("{}: {}", t!("Приоритет", "Priority", ar: "الأولوية", ja: "優先度", pt: "Prioridade", zh: "优先级", es: "Prioridad", de: "Priorität", fr: "Priorité", tr: "Öncelik", tw: "優先順序", uk: "Пріоритет", pl: "Priorytet"), rank_name(n)));
    }
    if let Some(c) = &r.cores {
        v.push(format!("{}: {}", t!("Ядра процессора", "CPU cores", ar: "أنوية CPU", ja: "CPU コア", pt: "Núcleos da CPU", zh: "CPU 核心", es: "Núcleos de CPU", de: "CPU-Kerne", fr: "Cœurs du processeur", tr: "CPU çekirdekleri", tw: "CPU 核心", uk: "Ядра процесора", pl: "Rdzenie procesora"), core_text(c)));
    }
    if r.end {
        v.push(t!("Снять задачу", "End task", ar: "إنهاء المهمة", ja: "タスクの終了", pt: "Finalizar tarefa", zh: "结束任务", es: "Finalizar tarea", de: "Task beenden", fr: "Terminer la tâche", tr: "Görevi sonlandır", tw: "結束工作", uk: "Зняти завдання", pl: "Zakończ zadanie").into());
    }
    if v.is_empty() {
        t!("Уведомить", "Notify", ar: "إعلام", ja: "通知", pt: "Avisar", zh: "通知", es: "Avisar", de: "Benachrichtigen", fr: "Avertir", tr: "Bildir", tw: "通知", uk: "Сповістити", pl: "Powiadom")
            .into()
    } else {
        v.join(", ")
    }
}
/// `0–3, 6`
pub(crate) fn core_text(c: &[usize]) -> String {
    let mut c = c.to_vec();
    c.sort_unstable();
    c.dedup();
    let mut runs: Vec<(usize, usize)> = vec![];
    for n in c {
        match runs.last_mut() {
            Some(r) if r.1 + 1 == n => r.1 = n,
            _ => runs.push((n, n)),
        }
    }
    runs.iter().map(|(a, b)| if a == b { a.to_string() } else { format!("{a}–{b}") }).collect::<Vec<_>>().join(", ")
}
fn rules(rules: &[Rule], q: &str) -> Vec<Row> {
    let row = |(i, r): (usize, &Rule)| {
        let when = if !r.enabled {
            t!("Отключено", "Disabled", ar: "معطّل", ja: "無効", pt: "Desativada", zh: "已禁用", es: "Deshabilitada", de: "Deaktiviert", fr: "Désactivé", tr: "Devre dışı", tw: "已停用", uk: "Вимкнено", pl: "Wyłączone").into()
        } else if r.above <= 0.0 {
            t!("Пока процесс запущен", "While the process is running", ar: "أثناء تشغيل العملية", ja: "プロセスの実行中", pt: "Enquanto o processo estiver em execução", zh: "进程运行时", es: "Mientras se ejecuta el proceso", de: "Solange der Prozess läuft", fr: "Pendant l’exécution du processus", tr: "İşlem çalışırken", tw: "處理程序執行時", ko: "프로세스 실행 중", uk: "Поки процес запущено", pl: "Dopóki proces działa").into()
        } else {
            tf!("ЦП > {:.0}% дольше {} с", "CPU > {:.0}% for over {} s", ar: "CPU > {:.0}% لأكثر من {} ث", ja: "CPU {:.0}% 超が {} 秒を超えて継続", pt: "CPU > {:.0}% por mais de {} s", zh: "CPU 超过 {:.0}% 持续 {} 秒以上", es: "CPU > {:.0}% durante más de {} s", de: "CPU > {:.0} % länger als {} s", fr: "Processeur > { :.0} % pendant plus de {} s", tr: "CPU %{:.0} düzeyini {} sn boyunca aştı", tw: "CPU 超過 {:.0}% 持續 {} 秒以上", uk: "ЦП > {:.0}% довше {} с", pl: "CPU > {:.0}% przez ponad {} s", r.above, r.secs)
        };
        let name = if r.program == "*" {
            t!("любой", "any", ar: "أي", ja: "任意", pt: "qualquer", zh: "任意", es: "cualquiera", de: "beliebig", fr: "toute", tr: "herhangi biri", tw: "任意", uk: "будь-який", pl: "dowolny").into()
        } else {
            r.program.clone()
        };
        // The key is the number of the rule, whatever the order and the search.
        plain(i.to_string(), [text(name), text(when), text(rule_does(r)), (r.hits.to_string(), r.hits.into())])
    };
    rules.iter().enumerate().map(row).filter(|r| q.is_empty() || r.cells.iter().any(|c| c.to_lowercase().contains(q))).collect()
}
