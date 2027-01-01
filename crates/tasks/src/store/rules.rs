//! What is done about programs whenever they run.
use super::lock;
use crate::data::{Proc, Snapshot};
use crate::sys::process::{self, Signal};
use serde::{Deserialize, Serialize};
use smooth_kit::tf;
use std::collections::{HashMap, HashSet};
use std::sync::Mutex;
use std::time::{Duration, Instant};

const FILE: &str = "tasks-rules.toml";
/// The counts of a rule are no reason to write at once.
const SAVE: Duration = Duration::from_secs(120);
/// What a program gets to save its work.
const PATIENCE: Duration = Duration::from_secs(5);

/// What is done about a program whenever it runs.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Rule {
    /// The name of the program, in small letters. `*` is each one, for rules with a limit.
    pub program: String,
    pub enabled: bool,
    /// Only above this percentage of the processor, for so many seconds. 0 is always.
    pub above: f32,
    pub secs: u32,
    pub nice: Option<i32>,
    pub cores: Option<Vec<usize>>,
    pub end: bool,
    /// How often it did something.
    pub hits: u32,
}
impl Rule {
    /// `None`: one that makes no sense, such as a limit that is no number.
    fn sound(mut self) -> Option<Rule> {
        self.program = self.program.trim().to_lowercase();
        if let Some(c) = &mut self.cores {
            c.sort_unstable();
            c.dedup();
        }
        self.cores = self.cores.filter(|c| !c.is_empty());
        let fine = !self.program.is_empty() && self.above.is_finite() && self.above >= 0.0 && self.nice.is_none_or(|n| (-20..=19).contains(&n));
        fine.then_some(self)
    }
    fn limit(&self) -> bool {
        self.above > 0.0
    }
    fn matches(&self, p: &Proc) -> bool {
        // Without a limit, one for all of them would mean the whole computer.
        self.enabled && if self.program == "*" { self.limit() } else { self.program == p.name.to_lowercase() }
    }
    /// It does nothing but tell.
    fn tells(&self) -> bool {
        self.nice.is_none() && self.cores.is_none() && !self.end
    }
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct File {
    rule: Vec<Rule>,
}

/// A rule by its number, and a process by its number and its start.
type Key = (usize, u32, i64);
struct Book {
    all: Vec<Rule>,
    /// Counts up with each change by hand: then the numbers of the rules mean others.
    edition: u64,
    /// Seconds above the limit.
    over: HashMap<Key, f64>,
    /// Was refused, or was asked to end: it is not tried each second again.
    done: HashSet<Key>,
    ending: Vec<(Proc, Instant)>,
    /// The counts have changed since it was written.
    unsaved: bool,
    saved: Instant,
}
static BOOK: Mutex<Option<Book>> = Mutex::new(None);

#[derive(Clone, Debug, PartialEq)]
enum Todo {
    Rank(i32),
    Cores(Vec<usize>),
    End,
    Kill,
    Tell,
}
/// Lays hand on processes. Tests have one that only pretends.
trait Hand {
    /// It is like that already.
    fn holds(&self, p: &Proc, t: &Todo, limit: bool) -> bool;
    fn act(&self, p: &Proc, t: &Todo) -> bool;
}
struct Real;
impl Hand for Real {
    fn holds(&self, p: &Proc, t: &Todo, limit: bool) -> bool {
        match t {
            // A limit is there to slow down, and never makes one faster that was lowered further by hand.
            Todo::Rank(n) => process::nice(p.pid).is_none_or(|now| now == *n || now > *n && (limit && *n >= 0 || process::favoured(p.pid, *n))),
            Todo::Cores(c) => process::cores(p.pid) == *c,
            _ => false,
        }
    }
    fn act(&self, p: &Proc, t: &Todo) -> bool {
        match t {
            Todo::Rank(n) => match process::set_nice(p.pid, p.started, *n, false) {
                // A higher rank needs a password, and there is nobody here to ask.
                Err(e) if e.denied => process::favour(p.pid, p.started, *n).is_ok(),
                done => done.is_ok(),
            },
            Todo::Cores(c) => process::set_cores(p.pid, p.started, c).is_ok(),
            Todo::End => process::signal(p.pid, p.started, Signal::End, false).is_ok(),
            Todo::Kill => process::signal(p.pid, p.started, Signal::Kill, false).is_ok(),
            Todo::Tell => true,
        }
    }
}

impl Book {
    fn new(all: Vec<Rule>) -> Book {
        let all = all.into_iter().filter_map(Rule::sound).collect();
        Book { all, edition: 0, over: HashMap::new(), done: HashSet::new(), ending: vec![], unsaved: false, saved: Instant::now() }
    }
    fn read() -> Book {
        Book::new(smooth_kit::store::load::<File>(FILE).rule)
    }
    fn save(&mut self) {
        smooth_kit::store::save(FILE, &File { rule: self.all.clone() });
        (self.unsaved, self.saved) = (false, Instant::now());
    }
    /// What the rules want to have done after this reading.
    fn due(&mut self, s: &Snapshot, hand: &dyn Hand) -> Vec<(usize, Proc, Vec<Todo>)> {
        let here: HashSet<(u32, i64)> = s.procs.iter().map(|p| (p.pid, p.started)).collect();
        self.over.retain(|k, _| here.contains(&(k.1, k.2)));
        self.done.retain(|k| here.contains(&(k.1, k.2)));
        let Book { all, over, done, .. } = self;
        let mut due = vec![];
        for (i, r) in all.iter().enumerate().filter(|(_, r)| r.enabled) {
            // A program can have many processes, and is told of once.
            let mut told = r.tells() && !r.limit() && done.iter().any(|k| k.0 == i);
            for p in s.procs.iter().filter(|p| r.matches(p)) {
                // Those of the kernel all come from number 2.
                if p.vital || p.pid <= 2 || p.ppid == 2 || process::vital(&p.name) {
                    continue;
                }
                let key = (i, p.pid, p.started);
                // A rank that it always has goes before one for a limit, or the two would take turns.
                let fixed = || r.limit() && all.iter().any(|o| !o.limit() && o.nice.is_some() && o.matches(p));
                let mut todo: Vec<Todo> = vec![];
                todo.extend(r.nice.filter(|_| !fixed()).map(Todo::Rank));
                todo.extend(r.cores.clone().map(Todo::Cores));
                todo.extend(r.end.then_some(Todo::End));
                if r.tells() {
                    if !r.limit() {
                        if told {
                            continue;
                        }
                        done.insert(key);
                        told = true;
                    }
                    todo.push(Todo::Tell);
                }
                if r.limit() {
                    if todo.is_empty() || p.cpu.is_nan() || p.cpu <= r.above {
                        over.remove(&key);
                        continue;
                    }
                    let secs = over.entry(key).or_insert(0.0);
                    *secs += f64::from(s.secs.max(0.0));
                    // Readings are not to the thousandth of a second.
                    if *secs + 0.05 < f64::from(r.secs) {
                        continue;
                    }
                    *secs = 0.0;
                }
                if !r.tells() {
                    if done.contains(&key) {
                        continue;
                    }
                    todo.retain(|t| !hand.holds(p, t, r.limit()));
                }
                if !todo.is_empty() {
                    due.push((i, p.clone(), todo));
                }
            }
        }
        due
    }
}

/// Does what is due, and says what it did. Nobody has to wait for `book` while processes are changed.
fn carry_out(book: &Mutex<Option<Book>>, s: &Snapshot, hand: &dyn Hand, read: fn() -> Book) -> Vec<String> {
    let (edition, rules, due, late) = {
        let mut b = lock(book);
        let b = b.get_or_insert_with(read);
        if b.all.is_empty() && b.ending.is_empty() {
            return vec![];
        }
        let (late, wait): (Vec<_>, Vec<_>) = std::mem::take(&mut b.ending).into_iter().partition(|e| e.1.elapsed() >= PATIENCE);
        b.ending = wait;
        let due = b.due(s, hand);
        (b.edition, b.all.clone(), due, late)
    };
    for (p, _) in late {
        // Most are gone by now, and then it does nothing.
        hand.act(&p, &Todo::Kill);
    }
    let (mut notes, mut hits, mut refused, mut ending) = (vec![], vec![], vec![], vec![]);
    for (i, p, todo) in due {
        let r = &rules[i];
        let mut did = false;
        for t in &todo {
            // One that cannot be held to it, whatever the reason, would have it each second.
            if !hand.act(&p, t) || !matches!(t, Todo::End | Todo::Tell) && !hand.holds(&p, t, r.limit()) {
                refused.push((i, p.pid, p.started));
                continue;
            }
            did = true;
            if *t == Todo::End {
                refused.push((i, p.pid, p.started));
                ending.push((p.clone(), Instant::now()));
            }
            notes.extend(note(r, &p, t));
        }
        if did {
            hits.push(i);
        }
    }
    if let Some(b) = lock(book).as_mut() {
        b.ending.extend(ending);
        // Changed meanwhile: then the numbers are those of other rules.
        if b.edition == edition {
            b.done.extend(refused);
            for i in hits {
                b.all[i].hits = b.all[i].hits.saturating_add(1);
                b.unsaved = true;
            }
        }
        if b.unsaved && b.saved.elapsed() >= SAVE {
            b.save();
        }
    }
    notes
}
/// A rank that a program always has is kept in silence.
fn note(r: &Rule, p: &Proc, t: &Todo) -> Option<String> {
    Some(match t {
        Todo::Rank(n) if r.limit() && *n > 0 => {
            tf!("Правило: «{}» (PID {}) грузил ЦП > {:.0}% — приоритет понижен", "Rule: '{}' (PID {}) used CPU > {:.0}% - priority lowered", ar: "القاعدة: «{}» (PID {}) استخدم CPU > {:.0}% - خُفضت الأولوية", ja: "ルール: '{}' (PID {}) が CPU {:.0}% 超を使用 - 優先度を下げました", pt: "Regra: '{}' (PID {}) usou CPU > {:.0}% - prioridade reduzida", zh: "规则：「{}」（PID {}）CPU 占用超过 {:.0}%——已降低优先级", es: "Regla: «{}» (PID {}) usó CPU > {:.0}%; prioridad reducida", de: "Regel: „{}“ (PID {}) hat CPU > {:.0} % genutzt - Priorität gesenkt", fr: "Règle : la priorité de '{}' (PID {}) a été réduite après une utilisation du processeur > { :.0} %", tr: "Kural: '{}' (PID {}) CPU'yu %{:.0} kullandı; önceliği düşürüldü", tw: "規則：「{}」（PID {}）的 CPU 使用率超過 {:.0}%——已降低優先順序", uk: "Правило: «{}» (PID {}) навантажував ЦП > {:.0}% — пріоритет знижено", pl: "Reguła: „{}” (PID {}) zużywał CPU > {:.0}% – obniżono priorytet", p.name, p.pid, r.above)
        }
        Todo::Cores(_) if r.limit() => {
            tf!("Правило: «{}» (PID {}) грузил ЦП > {:.0}% — оставлена часть ядер", "Rule: '{}' (PID {}) used CPU > {:.0}% - kept to some of the cores", de: "Regel: „{}“ (PID {}) hat CPU > {:.0} % genutzt - auf einige Kerne beschränkt", es: "Regla: «{}» (PID {}) usó CPU > {:.0}%; limitado a algunos núcleos", fr: "Règle : « {} » (PID {}) a utilisé le processeur > {:.0} % — limité à certains cœurs", pl: "Reguła: „{}” (PID {}) zużywał CPU > {:.0}% – ograniczono do części rdzeni", ja: "ルール: '{}' (PID {}) が CPU {:.0}% 超を使用 - 一部のコアに制限しました", zh: "规则：「{}」（PID {}）CPU 占用超过 {:.0}%——已限制到部分核心", p.name, p.pid, r.above)
        }
        Todo::End if r.limit() => {
            tf!("Правило: «{}» (PID {}) грузил ЦП > {:.0}% — завершён", "Rule: '{}' (PID {}) used CPU > {:.0}% - ended", de: "Regel: „{}“ (PID {}) hat CPU > {:.0} % genutzt - beendet", es: "Regla: «{}» (PID {}) usó CPU > {:.0}%; finalizado", fr: "Règle : « {} » (PID {}) a utilisé le processeur > {:.0} % — arrêté", pl: "Reguła: „{}” (PID {}) zużywał CPU > {:.0}% – zakończono", ja: "ルール: '{}' (PID {}) が CPU {:.0}% 超を使用 - 終了しました", zh: "规则：「{}」（PID {}）CPU 占用超过 {:.0}%——已结束", p.name, p.pid, r.above)
        }
        Todo::End => {
            tf!("Правило: «{}» (PID {}) завершён", "Rule: '{}' (PID {}) was ended", de: "Regel: „{}“ (PID {}) wurde beendet", es: "Regla: se finalizó «{}» (PID {})", fr: "Règle : « {} » (PID {}) a été arrêté", pl: "Reguła: zakończono „{}” (PID {})", ja: "ルール: '{}' (PID {}) を終了しました", zh: "规则：已结束「{}」（PID {}）", p.name, p.pid)
        }
        Todo::Tell if r.limit() => {
            tf!("«{}» (PID {}) грузит ЦП больше {:.0}% уже {} с", "'{}' (PID {}) has used more than {:.0}% CPU for {} s", ar: "«{}» (PID {}) استخدم أكثر من {:.0}% من CPU لمدة {} ث", ja: "'{}' (PID {}) が CPU を {:.0}% 超、{} 秒間使用しています", pt: "'{}' (PID {}) usa mais de {:.0}% da CPU há {} s", zh: "「{}」（PID {}）已占用超过 {:.0}% 的 CPU，持续 {} 秒", es: "«{}» (PID {}) ha usado más del {:.0}% de CPU durante {} s", de: "„{}“ (PID {}) hat mehr als {:.0} % CPU für {} s genutzt", fr: "'{}' (PID {}) a utilisé plus de { :.0} % du processeur pendant {} s", tr: "'{}' (PID {}) CPU'yu %{:.0} üzerinde {} sn kullandı", tw: "「{}」（PID {}）的 CPU 使用率已超過 {:.0}% 達 {} 秒", uk: "«{}» (PID {}) навантажує ЦП понад {:.0}% уже {} с", pl: "„{}” (PID {}) zużywa ponad {:.0}% CPU od {} s", p.name, p.pid, r.above, r.secs)
        }
        Todo::Tell => {
            tf!("Запущена программа «{}» (PID {})", "'{}' is running (PID {})", de: "„{}“ läuft (PID {})", es: "«{}» se está ejecutando (PID {})", fr: "« {} » est en cours d’exécution (PID {})", pl: "Działa „{}” (PID {})", ja: "'{}' が実行中です (PID {})", zh: "「{}」正在运行（PID {}）", p.name, p.pid)
        }
        _ => return None,
    })
}

/// On any thread, as are the others here.
pub fn rules() -> Vec<Rule> {
    lock(&BOOK).get_or_insert_with(Book::read).all.clone()
}
/// All seconds are counted from the start again. Rules that make no sense are left out.
pub fn set_rules(r: Vec<Rule>) {
    let mut b = lock(&BOOK);
    let old = b.take();
    let mut new = Book::new(r);
    if let Some(o) = old {
        (new.edition, new.ending) = (o.edition + 1, o.ending);
    }
    new.save();
    *b = Some(new);
}
/// Carries the rules out on a reading. On the thread that measures; says what it did.
pub fn enforce(s: &Snapshot) -> Vec<String> {
    super::flush_at_end();
    carry_out(&BOOK, s, &Real, Book::read)
}
pub(super) fn flush() {
    // At the end of the program somebody can have it for good.
    if let Ok(mut b) = BOOK.try_lock() {
        b.as_mut().filter(|b| b.unsaved).into_iter().for_each(Book::save);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    /// Ranks of processes that are none.
    #[derive(Default)]
    struct Fake {
        nice: RefCell<HashMap<u32, i32>>,
        did: RefCell<Vec<(u32, Todo)>>,
        refuses: bool,
    }
    impl Hand for Fake {
        fn holds(&self, p: &Proc, t: &Todo, limit: bool) -> bool {
            let now = self.nice.borrow().get(&p.pid).copied().unwrap_or(0);
            matches!(t, Todo::Rank(n) if now == *n || limit && now > *n)
        }
        fn act(&self, p: &Proc, t: &Todo) -> bool {
            self.did.borrow_mut().push((p.pid, t.clone()));
            if let (Todo::Rank(n), false) = (t, self.refuses) {
                self.nice.borrow_mut().insert(p.pid, *n);
            }
            !self.refuses
        }
    }
    fn book(all: Vec<Rule>) -> Mutex<Option<Book>> {
        Mutex::new(Some(Book::new(all)))
    }
    fn rule(program: &str) -> Rule {
        Rule { program: program.into(), enabled: true, ..Default::default() }
    }
    fn seen(secs: f32, procs: &[(u32, &str, f32)]) -> Snapshot {
        let procs = procs.iter().map(|(pid, name, cpu)| Proc { pid: *pid, ppid: 1, name: name.to_string(), cpu: *cpu, started: 7, ..Default::default() }).collect();
        Snapshot { secs, procs, ..Default::default() }
    }
    fn go(b: &Mutex<Option<Book>>, s: &Snapshot, h: &dyn Hand) -> Vec<String> {
        carry_out(b, s, h, || unreachable!())
    }
    fn hits(b: &Mutex<Option<Book>>) -> Vec<u32> {
        lock(b).as_ref().unwrap().all.iter().map(|r| r.hits).collect()
    }

    #[test]
    fn rules_that_make_no_sense_are_left_out() {
        let r = |above, nice| Rule { above, nice, ..rule("a") };
        let all = vec![
            r(f32::NAN, None),
            r(-1.0, None),
            r(f32::INFINITY, None),
            r(0.0, Some(256)),
            rule(" "),
            r(0.0, Some(10)),
            Rule { cores: Some(vec![3, 1, 3]), ..rule(" Fire.Fox ") },
            Rule { cores: Some(vec![]), ..rule("b") },
        ];
        let all = Book::new(all).all;
        assert_eq!(all.len(), 3);
        assert_eq!((all[0].nice, all[1].program.as_str(), all[1].cores.as_deref(), all[2].cores.as_deref()), (Some(10), "fire.fox", Some(&[1, 3][..]), None));
    }
    #[test]
    fn a_rank_is_held_and_only_changes_count() {
        let b = book(vec![Rule { nice: Some(10), ..rule("Chrome") }]);
        let (h, s) = (Fake::default(), seen(1.0, &[(100, "CHROME", 0.0), (101, "other", 90.0)]));
        assert_eq!(go(&b, &s, &h), Vec::<String>::new());
        assert_eq!((hits(&b), h.nice.borrow().get(&100).copied()), (vec![1], Some(10)));
        go(&b, &s, &h);
        assert_eq!(hits(&b), [1], "it is right already");
        h.nice.borrow_mut().insert(100, 0);
        go(&b, &s, &h);
        assert_eq!(hits(&b), [2], "somebody else has changed it");
        go(&b, &seen(1.0, &[(100, "chrome", 0.0), (102, "chrome", 0.0), (103, "chrome", 0.0)]), &h);
        assert_eq!(hits(&b), [4], "each process, and the new ones");
        lock(&b).as_mut().unwrap().all[0].enabled = false;
        h.nice.borrow_mut().clear();
        go(&b, &s, &h);
        assert_eq!(hits(&b), [4]);
    }
    #[test]
    fn a_limit_has_to_be_passed_all_the_time() {
        let b = book(vec![Rule { above: 50.0, secs: 3, nice: Some(10), ..rule("*") }]);
        let h = Fake::default();
        let (high, low) = (seen(1.0, &[(100, "app", 80.0)]), seen(1.0, &[(100, "app", 50.0)]));
        for s in [&high, &high, &low, &high, &high] {
            assert_eq!(go(&b, s, &h), Vec::<String>::new());
        }
        assert_eq!(go(&b, &high, &h), ["Rule: 'app' (PID 100) used CPU > 50% - priority lowered"]);
        for _ in 0..7 {
            assert_eq!(go(&b, &high, &h), Vec::<String>::new(), "it is low already");
        }
        assert_eq!(hits(&b), [1]);
        // Seconds count, not readings.
        let n = book(vec![Rule { above: 50.0, secs: 60, ..rule("app") }]);
        assert!(go(&n, &seen(30.0, &[(100, "app", 80.0)]), &h).is_empty());
        assert_eq!(go(&n, &seen(30.0, &[(100, "app", 80.0)]), &h), ["'app' (PID 100) has used more than 50% CPU for 60 s"]);
        assert!(go(&n, &seen(30.0, &[(100, "app", 80.0)]), &h).is_empty(), "counted anew");
        // The same number, but another process.
        let mut other = seen(30.0, &[(100, "app", 80.0)]);
        other.procs[0].started = 8;
        assert!(go(&n, &other, &h).is_empty());
    }
    #[test]
    fn a_lower_one_is_not_raised_and_a_fixed_one_not_lowered() {
        let limit = Rule { above: 1.0, nice: Some(10), ..rule("app") };
        let (h, s) = (Fake::default(), seen(1.0, &[(100, "app", 80.0)]));
        h.nice.borrow_mut().insert(100, 19);
        let b = book(vec![limit.clone()]);
        go(&b, &s, &h);
        assert_eq!((hits(&b), h.nice.borrow()[&100]), (vec![0], 19));
        h.nice.borrow_mut().insert(100, 0);
        let b = book(vec![limit, Rule { nice: Some(0), ..rule("app") }]);
        go(&b, &s, &h);
        assert_eq!((hits(&b), h.nice.borrow()[&100]), (vec![0, 0], 0));
    }
    #[test]
    fn what_matters_is_left_alone() {
        let b = book(vec![Rule { end: true, ..rule("*") }, Rule { end: true, ..rule("gnome-shell") }, Rule { end: true, ..rule("mine") }, Rule { above: 1.0, end: true, ..rule("*") }]);
        let mut s = seen(1.0, &[(100, "app", 0.0), (101, "gnome-shell", 90.0), (102, "mine", 90.0), (1, "x", 90.0), (103, "kworker/0:1", 90.0)]);
        s.procs[2].vital = true;
        s.procs[4].ppid = 2;
        let h = Fake::default();
        assert!(go(&b, &s, &h).is_empty() && h.did.borrow().is_empty(), "{:?}", h.did);
    }
    #[test]
    fn a_refusal_is_taken() {
        let b = book(vec![Rule { nice: Some(-5), ..rule("app") }]);
        let (h, s) = (Fake { refuses: true, ..Default::default() }, seen(1.0, &[(100, "app", 0.0)]));
        (0..5).for_each(|_| drop(go(&b, &s, &h)));
        assert_eq!((h.did.borrow().len(), hits(&b)), (1, vec![0]));
    }
    #[test]
    fn one_that_is_to_end_is_asked_once_and_then_made_to() {
        let b = book(vec![Rule { end: true, ..rule("app") }]);
        let (h, s) = (Fake::default(), seen(1.0, &[(100, "app", 0.0)]));
        assert_eq!(go(&b, &s, &h), ["Rule: 'app' (PID 100) was ended"]);
        go(&b, &s, &h);
        assert_eq!(*h.did.borrow(), [(100, Todo::End)]);
        lock(&b).as_mut().unwrap().ending[0].1 -= PATIENCE;
        go(&b, &s, &h);
        go(&b, &s, &h);
        assert_eq!(*h.did.borrow(), [(100, Todo::End), (100, Todo::Kill)]);
    }
    #[test]
    fn a_program_is_told_of_once_as_long_as_it_runs() {
        let b = book(vec![rule("app")]);
        let h = Fake::default();
        let s = seen(1.0, &[(100, "app", 0.0), (101, "app", 0.0)]);
        assert_eq!(go(&b, &s, &h), ["'app' is running (PID 100)"]);
        assert!(go(&b, &s, &h).is_empty());
        go(&b, &seen(1.0, &[]), &h);
        assert_eq!(go(&b, &s, &h).len(), 1, "started again");
    }
    #[test]
    fn a_real_process_gets_its_rank_and_cores_and_is_ended() {
        let Some(w) = crate::sys::services::tests::Waits::start("rule") else { return };
        let p = Proc { pid: w.pid(), ppid: 1, name: "sleep".into(), started: process::started(w.pid()).unwrap(), ..Default::default() };
        let s = Snapshot { secs: 1.0, procs: vec![p.clone()], ..Default::default() };
        let b = book(vec![Rule { nice: Some(10), cores: Some(vec![0]), ..rule("sleep") }]);
        go(&b, &s, &Real);
        go(&b, &s, &Real);
        assert_eq!((process::nice(p.pid), process::cores(p.pid), hits(&b)), (Some(10), vec![0], vec![1]));
        // Up again is not for everybody, but its app can go first.
        let b = book(vec![Rule { nice: Some(-5), ..rule("sleep") }]);
        go(&b, &s, &Real);
        go(&b, &s, &Real);
        assert!(process::nice(p.pid) == Some(-5) || process::favoured(p.pid, -5));
        assert_eq!(hits(&b), [1]);
        let b = book(vec![Rule { end: true, ..rule("sleep") }]);
        go(&b, &s, &Real);
        let gone = (0..100).any(|_| {
            std::thread::sleep(Duration::from_millis(20));
            process::started(p.pid) != Some(p.started)
        });
        assert!(gone);
    }
    #[test]
    fn they_survive_the_file() {
        super::super::own_home();
        let all: Vec<Rule> = process::ranks().iter().map(|r| Rule { nice: Some(r.1), hits: 3, ..rule(&format!("app {}", r.1)) }).collect();
        let all = [all, vec![Rule { above: 25.5, secs: 60, cores: Some(vec![0, 2]), end: true, enabled: false, ..rule("*") }]].concat();
        set_rules(all.clone());
        assert_eq!(rules(), all);
        assert_eq!(Book::read().all, all);
        set_rules(vec![]);
        assert_eq!(Book::read().all, []);
    }
}
