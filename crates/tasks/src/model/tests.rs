use super::order::shown;
use super::rows::{host_of, section};
use super::*;
use crate::data::{Proc, State};
use std::collections::HashSet;

fn proc(pid: u32, name: &str, title: Option<&str>) -> Proc {
    Proc {
        pid,
        ppid: 1,
        name: name.into(),
        exe: Some(format!("/opt/such/{name}").into()),
        cmd: format!("/opt/such/{name} --run"),
        title: title.map(String::from),
        user: "me".into(),
        started: 1000,
        mem: 50 << 20,
        ..Default::default()
    }
}
fn data(procs: Vec<Proc>) -> Data {
    let titles = procs.iter().any(|p| p.title.is_some());
    Data { snap: Arc::new(Snapshot { procs, titles, ..Default::default() }), ..Default::default() }
}
fn system() -> Data {
    let mut d = data(vec![
        proc(11, "note", Some("shopping")),
        proc(12, "note", None),
        proc(13, "note", None),
        Proc { unit: Some("sound.service".into()), ..proc(21, "daemon", None) },
        Proc { unit: Some("update.service".into()), ..proc(22, "daemon", None) },
        proc(31, "host", None),
        Proc { ppid: 31, ..proc(32, "WebKitWebProcess", None) },
    ]);
    let s = |id: &str, about: &str, pid| Service { id: id.into(), about: about.into(), pid, running: pid != 0, ..Default::default() };
    d.services = Some(vec![s("sound.service", "Plays music", 21), s("update.service", "Update service", 22), s("fax.service", "Fax", 0)]);
    d
}
fn build(d: &Data, page: Page, search: &str, open: &[&str]) -> Vec<Row> {
    let expanded = open.iter().map(|s| s.to_string()).collect();
    build_rows(d, &BuildCtx { page, search, expanded: &expanded, sort: (0, false) }).into_iter().filter(|r| !r.header).collect()
}
fn keys(d: &Data, page: Page, search: &str, open: &[&str]) -> Vec<String> {
    build(d, page, search, open).into_iter().map(|r| r.key).collect()
}

#[test]
fn every_page_has_a_name_and_fitting_columns() {
    for (p, id, _) in PAGES {
        assert_eq!((Page::parse(id), p.id()), (Some(p), id));
        assert!(!p.title().is_empty());
        if p.has_table() {
            assert!(shown(&usual(p)).contains(&default_sort(p).0), "{p:?}");
            assert!(columns(p).iter().filter(|c| c.w == 0.0).count() <= 1, "{p:?}");
        }
    }
    assert_eq!((Page::parse("--Details"), Page::parse("x")), (Some(Page::Details), None));
}
#[test]
fn rows_have_a_cell_for_each_column() {
    let mut d = system();
    d.startup = Some(vec![Item { id: "a".into(), name: "A".into(), ..Default::default() }]);
    d.history = Some(vec![Past { app: "a".into(), ..Default::default() }]);
    d.rules = vec![Rule { program: "a".into(), ..Default::default() }];
    d.minutes = Some(vec![Default::default()]);
    for p in PAGES.map(|p| p.0).into_iter().chain([Page::Minutes]).filter(|p| p.has_table()) {
        let n = columns(p).len();
        let rows = build(&d, p, "", &["note", "user:me"]);
        assert!(!rows.is_empty(), "{p:?}");
        assert!(rows.iter().all(|r| r.cells.len() == n && r.sortv.len() == n && r.heat.len() == n), "{p:?}");
        let keys: HashSet<&str> = rows.iter().map(|r| r.key.as_str()).collect();
        assert_eq!(keys.len(), rows.len(), "{p:?}: each key once");
    }
}
#[test]
fn ctrl_tab_goes_round_all_pages() {
    let mut p = Page::Processes;
    for n in PAGES.iter().cycle().skip(1).take(PAGES.len()) {
        assert_eq!((p.next(false), n.0.next(true)), (n.0, p));
        p = n.0;
    }
    assert_eq!(p, Page::Processes);
}
#[test]
fn helpers_belong_to_their_app() {
    let p = |pid, ppid, name: &str| Proc { pid, ppid, name: name.into(), ..Default::default() };
    let w = "WebKitWebProcess";
    let procs = [p(10, 1, "app"), p(2, 10, w), p(3, 2, w), p(4, 99, w), p(5, 10, "child"), p(6, 1, w)];
    let by_pid = procs.iter().map(|p| (p.pid, p)).collect();
    let host = |i: usize| host_of(&by_pid, &procs[i]).pid;
    assert_eq!((host(2), host(3), host(4), host(5)), (10, 4, 5, 6));
}
#[test]
fn sections_have_a_heading_only_when_they_have_rows() {
    assert!(section("S", "s", 0, vec![]).is_empty());
    let rows = section("Apps", "section:apps", 2, vec![r("a", 0), r("b", 0)]);
    assert_eq!(rows.len(), 3);
    assert!(rows[0].header && !rows[1].header && !rows[2].header);
    assert_eq!(rows[0].cells[0], "Apps (2)");
}
#[test]
fn keys_skip_the_headings() {
    let head = |k: &str| Row { key: k.into(), header: true, ..Default::default() };
    let rows = vec![head("h1"), r("a", 0), r("b", 0), head("h2"), r("c", 0)];
    assert_eq!(skip_header(&rows, 0, true), 1, "Home lands on the first process");
    assert_eq!(skip_header(&rows, 0, false), 1, "Up from the first process stays on it");
    assert_eq!(skip_header(&rows, 3, true), 4);
    assert_eq!(skip_header(&rows, 3, false), 2);
    assert_eq!(skip_header(&rows, 2, true), 2);
    assert_eq!(skip_header(&rows, 4, true), 4);
    assert_eq!(skip_header(&[head("h")], 0, true), 0);
}
#[test]
fn apps_come_first_and_each_section_is_sorted() {
    let mut d = system();
    let s = Arc::get_mut(&mut d.snap).unwrap();
    for (i, p) in s.procs.iter_mut().enumerate() {
        p.cpu = i as f32;
    }
    let exp = HashSet::new();
    let rows = build_rows(&d, &BuildCtx { page: Page::Processes, search: "", expanded: &exp, sort: default_sort(Page::Processes) });
    let order: Vec<&str> = rows.iter().map(|r| r.key.as_str()).collect();
    assert_eq!(order, ["section:apps", "note", "section:background", "host", "daemon"]);
    let found = build_rows(&d, &BuildCtx { page: Page::Processes, search: "22", expanded: &exp, sort: default_sort(Page::Processes) });
    assert_eq!(found[0].key, "section:background");
    d.show.sections = false;
    assert!(build_rows(&d, &BuildCtx { page: Page::Processes, search: "", expanded: &exp, sort: default_sort(Page::Processes) }).iter().all(|r| !r.header));
}
#[test]
fn without_windows_an_app_is_what_stands_in_the_menu() {
    let app = |id: &str, shown, p| Proc { app: Some(format!("org.example.{id}")), app_name: Some(id.into()), shown, ..p };
    let d = data(vec![app("Mail", true, proc(5, "mail", None)), app("Mail", false, proc(6, "helper", None)), app("Portal", false, proc(7, "portal", None)), proc(8, "sync", None)]);
    let rows = build_rows(&d, &BuildCtx { page: Page::Processes, search: "", expanded: &HashSet::new(), sort: (0, false) });
    assert_eq!(rows.iter().map(|r| r.cells[0].as_str()).collect::<Vec<_>>(), ["Apps (1)", "Mail (2)", "Background processes (2)", "Portal", "sync"]);
}
#[test]
fn with_windows_an_app_is_what_has_one() {
    let app = |id: &str, p| Proc { app: Some(format!("org.example.{id}")), app_name: Some(id.into()), shown: true, ..p };
    // The window of Mail belongs to its second process; Chat is only in the tray.
    let mut d = data(vec![app("Mail", proc(5, "mail", None)), app("Mail", proc(6, "view", Some("Inbox"))), app("Chat", proc(7, "chat", None)), proc(8, "tool", Some(""))]);
    let names = |d: &Data| build_rows(d, &BuildCtx { page: Page::Processes, search: "", expanded: &HashSet::new(), sort: (0, false) }).into_iter().map(|r| r.cells[0].clone()).collect::<Vec<_>>();
    assert_eq!(names(&d), ["Apps (2)", "Mail (2)", "tool", "Background processes (1)", "Chat"]);
    let s = Arc::make_mut(&mut d.snap);
    s.procs.iter_mut().for_each(|p| p.title = None);
    assert_eq!(names(&d)[0], "Background processes (3)", "the answer was that there are no windows");
}
#[test]
fn a_group_opens_on_the_processes_that_were_found() {
    let d = system();
    let find = |q: &str| keys(&d, Page::Processes, q, &[]);
    assert_eq!(find("12"), ["note", "note#12"], "by number");
    assert_eq!(find("SHOPPING"), ["note", "note#11"], "by the title of a window");
    assert_eq!(find("note"), ["note"], "all of them: the group stays closed");
    assert_eq!(find("host"), ["host"], "the helpers come with their app");
    assert_eq!(find("32"), ["host", "host#32"]);
    let open = build(&d, Page::Processes, "12", &["note"]);
    assert_eq!(open.len(), 4);
    assert_eq!((open[0].pids.len(), open[0].expanded), (3, true));
    assert_eq!(keys(&d, Page::Users, "12", &[]), ["user:me", "user:me#12"]);
    assert_eq!(keys(&d, Page::Users, "me", &[]), ["user:me"], "the account itself");
}
#[test]
fn a_service_finds_its_process() {
    let d = system();
    for q in ["update.service", "update serv"] {
        assert_eq!(keys(&d, Page::Processes, q, &[]), ["daemon", "daemon#22"]);
        assert_eq!(keys(&d, Page::Details, q, &[]), ["22"]);
    }
    assert!(keys(&d, Page::Processes, "fax", &[]).is_empty(), "a stopped service has no process");
    assert_eq!(keys(&d, Page::Services, "22", &[]), ["update.service"]);
}
#[test]
fn paths_are_searched_only_by_something_like_a_path() {
    let d = system();
    assert_eq!(keys(&d, Page::Details, "such/note", &[]).len(), 3);
    assert_eq!(keys(&d, Page::Details, "\"/opt/such/note\"", &[]).len(), 3);
    assert!(keys(&d, Page::Details, "such", &[]).is_empty());
}
#[test]
fn a_suspicious_process_is_found_by_its_label() {
    let mut d = system();
    d.reasons.insert(21, vec![Reason { text: "odd".into(), weight: 3 }]);
    assert_eq!(keys(&d, Page::Processes, "HIGH", &[]), ["daemon", "daemon#21"]);
    assert!(keys(&d, Page::Processes, "medium", &[]).is_empty());
    let row = &build(&d, Page::Processes, "high", &[])[0];
    assert_eq!((row.sev, row.tip.as_str()), (3, "Why flagged:\nHigh: odd [PID 21]"));
    d.show.suspicious = false;
    assert!(build(&d, Page::Processes, "", &[]).iter().all(|r| r.sev == 0 && r.tip.is_empty()));
}
#[test]
fn threads_of_the_kernel_are_shown_when_wanted() {
    let k = |pid, name: &str| Proc { pid, ppid: 2, name: name.into(), ..Default::default() };
    let mut d = data(vec![Proc { ppid: 0, ..k(2, "kthreadd") }, k(30, "kworker/1:0"), k(31, "kworker/2:0"), proc(40, "app", None)]);
    assert_eq!(keys(&d, Page::Details, "", &[]), ["40"]);
    d.show.kernel = true;
    assert_eq!(keys(&d, Page::Details, "", &[]).len(), 4);
    assert!(keys(&d, Page::Processes, "", &[]).contains(&"kernel:kworker".to_string()));
}
#[test]
fn rules_say_what_they_do() {
    let rule = |p: &str| Rule { program: p.into(), enabled: true, nice: Some(-10), ..Default::default() };
    let mut d = Data { rules: vec![rule("one"), rule("two")], ..Default::default() };
    let found = build(&d, Page::Rules, "two", &[]);
    assert_eq!(found.iter().map(|r| (r.key.as_str(), r.cells[0].as_str())).collect::<Vec<_>>(), [("1", "two")], "the key stays the number of the rule");
    assert_eq!(found[0].cells[1..3], ["While the process is running", "Priority: High"]);
    d.rules[1] = Rule { enabled: true, program: "*".into(), above: 25.0, secs: 60, ..Default::default() };
    assert_eq!(build(&d, Page::Rules, "", &[])[0].cells[..3], ["any", "CPU > 25% for over 60 s", "Notify"]);
    d.rules[1] = Rule { cores: Some(vec![3, 0, 1, 2, 6]), end: true, ..Default::default() };
    assert_eq!(build(&d, Page::Rules, "", &[])[0].cells[1..3], ["Disabled", "CPU cores: 0–3, 6, End task"]);
}
#[test]
fn startup_is_searched_by_publisher_and_command() {
    let item = |name: &str, publisher: &str, command: &str| Item { id: name.into(), name: name.into(), publisher: publisher.into(), command: command.into(), ..Default::default() };
    let d = Data { startup: Some(vec![item("Notes", "Contoso", "notes"), item("Other", "", "/opt/such/file")]), ..Default::default() };
    assert_eq!(keys(&d, Page::Startup, "contoso", &[]), ["Notes"]);
    assert_eq!(keys(&d, Page::Startup, "such", &[]), ["Other"]);
}
#[test]
fn states_are_shown() {
    let mut d = system();
    let s = Arc::get_mut(&mut d.snap).unwrap();
    s.procs.iter_mut().take(3).for_each(|p| p.state = State::Stopped);
    s.procs[5].nice = 19;
    s.procs[6].nice = 19;
    let at = |k: &str| build(&d, Page::Processes, "", &[]).into_iter().find(|r| r.key == k).unwrap().cells[1].clone();
    assert_eq!((at("note"), at("host"), at("daemon")), ("Suspended".into(), "Efficiency".into(), String::new()));
}
#[test]
fn numbers_are_written_as_people_read_them() {
    assert_eq!((fmt_cpu(2.04), fmt_cpu(0.01)), ("2.0%".into(), "0%".into()));
    assert_eq!(fmt_mem(3_746_000_000), "3,572 MB");
    assert_eq!(fmt_mem(73 * 1_048_576 + 100_000), "73.1 MB");
    assert_eq!((fmt_disk(Some(0.0)), fmt_disk(None)), ("0 MB/s".into(), "—".into()));
    assert_eq!(fmt_net(Some(14.275e6), false), "114 Mbps");
    let nic = |kind: &str, down| crate::data::Nic { kind: kind.into(), down, speed: 1_000_000_000, ..Default::default() };
    let s = crate::data::Snapshot { nics: vec![nic("Wi-Fi", 12.5e6), nic("VPN", 12e6)], ..Default::default() };
    assert_eq!(total(&s, Metric::Net, false), ("100 Mbps".into(), 10.0), "what a VPN moves is not counted twice");
    assert_eq!((fmt_net(None, false), fmt_net(Some(1e6), false), fmt_net(Some(1_048_576.0), true)), ("—".into(), "8.0 Mbps".into(), "1.0 MB/s".into()));
    assert_eq!((thousands(999), thousands(1_234_567)), ("999".into(), "1,234,567".into()));
    assert_eq!(fmt_cpu_time(3725.0), "1:02:05");
}
#[test]
fn an_empty_list_says_why() {
    assert_eq!(empty_text(false, ""), "Loading…");
    assert_eq!(empty_text(true, " "), "No data");
    assert_eq!(empty_text(false, "abc"), "Loading…");
    assert_eq!(empty_text(true, "abc"), "Nothing found");
}
/// Idle processes in another order when `turned`: what two readings of a quiet system give.
fn idle(n: u32, kinds: u32, turned: bool) -> Data {
    let mut procs: Vec<Proc> = (1..=n).map(|i| Proc { user: "u".into(), ..proc(i * 4, &format!("app{:02}", i % kinds), None) }).collect();
    if turned {
        procs.reverse();
    }
    data(procs)
}
#[test]
fn equal_rows_keep_their_places_from_reading_to_reading() {
    let (one, two) = (idle(120, 40, false), idle(120, 40, true));
    for page in [Page::Processes, Page::Users, Page::Details] {
        let exp = HashSet::from(["app07".to_string(), "user:u".to_string()]);
        let keys = |d: &Data| build_rows(d, &BuildCtx { page, search: "", expanded: &exp, sort: default_sort(page) }).into_iter().map(|r| r.key).collect::<Vec<_>>();
        assert_eq!(keys(&one), keys(&two), "{page:?}");
    }
}
fn r(key: &str, depth: u8) -> Row {
    Row { key: key.into(), depth, ..Default::default() }
}
#[test]
fn held_rows_stay_while_the_list_changes() {
    let old: Vec<String> = ["b", "a", "c"].iter().map(|s| s.to_string()).collect();
    let keys = |v: Vec<Row>| v.into_iter().map(|r| r.key).collect::<Vec<_>>();
    assert_eq!(keys(keep_order(vec![r("a", 0), r("c", 0), r("b", 0)], &old)), ["b", "a", "c"]);
    // A group that opens has its processes right below it, not at the end.
    let rows = vec![r("a", 0), r("a#2", 1), r("c", 0), r("b", 0), r("new", 0), r("new2", 0)];
    assert_eq!(keys(keep_order(rows, &old)), ["b", "a", "a#2", "c", "new", "new2"]);
}
#[test]
fn minutes_are_a_view_of_the_history_with_the_newest_on_top() {
    let m = |at: i64, cpu, top: &str| (format!("at {at}"), Minute { at, secs: 60.0, cpu, mem: 41.6, disk: 2048, net: 0, top: top.into() });
    let d = Data { minutes: Some(vec![m(1_700_000_040, 3.0, "Files"), m(1_700_000_100, 91.24, "cc1plus"), m(1_699_999_980, 0.0, "")]), ..Default::default() };
    let rows = |search, sort| build_rows(&d, &BuildCtx { page: Page::Minutes, search, expanded: &HashSet::new(), sort });
    let keys = |search, sort| rows(search, sort).into_iter().map(|r| r.key).collect::<Vec<_>>();
    assert_eq!(keys("", default_sort(Page::Minutes)), ["1700000100", "1700000040", "1699999980"]);
    assert_eq!(keys("", (1, true)), ["1700000100", "1700000040", "1699999980"]);
    assert_eq!((keys("CC1", (0, true)), keys("at 17000000", (0, false))), (vec!["1700000100".into()], vec!["1700000040".to_string()]));
    assert_eq!(rows("cc1", (0, true))[0].cells, ["at 1700000100", "91.2%", "42%", "2.00 KB", "0 B", "cc1plus"]);
    // On the left it is the history, and that is where the next start begins.
    assert_eq!((Page::Minutes.listed(), Page::Minutes.id(), Page::parse("minutes")), (Page::History, "minutes", None));
    assert_eq!((Page::Minutes.next(false), Page::Minutes.title()), (Page::History.next(false), Page::History.title()));
}
