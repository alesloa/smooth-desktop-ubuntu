//! Progress of jobs, and the questions they have. All of them share one window, which comes only for what takes longer
//! than a moment.
mod ask;
mod dock;
pub(crate) mod parts;
mod row;

pub use ask::{may_delete, may_empty};

use gtk::prelude::*;
use row::Row;
use serde::{Deserialize, Serialize};
use smooth_fs::ops::{self, Answer, Event, Outcome, Progress, Work};
use smooth_kit::async_channel::Receiver;
use smooth_kit::{dialog, glib, gtk, t, task, tf, Window};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

/// A job that is over by then shows no window.
const WAIT: Duration = Duration::from_millis(350);
/// How long the end of a job can be seen.
const END: Duration = Duration::from_millis(250);

/// What the window says to a job.
#[derive(Clone, Debug, PartialEq)]
pub enum Say {
    Pause(bool),
    Stop,
    /// `true`: the same for everything of this kind that comes.
    Answer(Answer, bool),
}

/// Once, when the program starts: from then on every job is shown that takes longer than a moment.
pub fn start(app: &gtk::Application) {
    let app = app.clone();
    ops::on_job(move |job| {
        let events = job.events.clone();
        let forever = matches!(job.work, Work::Delete(_) | Work::EmptyTrash);
        follow(&app, events, forever, move |s| match s {
            Say::Pause(on) => job.pause(on),
            Say::Stop => job.stop(),
            Say::Answer(a, all) => job.answer(a, all),
        });
    });
}
thread_local!(static ALL: RefCell<Option<Rc<Jobs>>> = const { RefCell::new(None) });
/// Escape in a window of files: the same as in the window of the jobs. `false` if none can be seen.
pub fn stop_shown(win: &gtk::Window) -> bool {
    let Some(all) = ALL.with_borrow(|a| a.clone()).filter(|a| a.live.borrow().iter().any(|l| l.shown.get())) else { return false };
    let win = win.clone();
    task::spawn(async move { all.close(&win).await });
    true
}
/// Escape while something is deleted for good: there is no way back, so that comes before all else that Escape does, and
/// nobody is asked. `false` if nothing is.
pub fn stop_deletes() -> bool {
    let all: Vec<_> = ALL.with_borrow(|a| a.iter().flat_map(|a| a.live.borrow().clone()).filter(|l| l.forever).collect());
    all.iter().for_each(|l| l.stop());
    !all.is_empty()
}
/// Shows one job. Nobody else reads its events.
pub fn show(app: &gtk::Application, events: Receiver<Event>, say: impl Fn(Say) + 'static) {
    follow(app, events, false, say)
}
fn follow(app: &gtk::Application, events: Receiver<Event>, forever: bool, say: impl Fn(Say) + 'static) {
    let all = ALL.with_borrow_mut(|a| a.get_or_insert_with(|| Jobs::new(app)).clone());
    task::spawn(all.follow(events, forever, Rc::new(say)));
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Kept {
    less: bool,
}
struct Jobs {
    app: gtk::Application,
    win: RefCell<Option<Window>>,
    list: gtk::Box,
    live: RefCell<Vec<Rc<Live>>>,
    less: Cell<bool>,
}
struct Live {
    row: Row,
    say: Rc<dyn Fn(Say)>,
    /// What it deletes does not go to the trash.
    forever: bool,
    now: RefCell<Progress>,
    /// Since when it has been working without a question.
    since: Cell<Instant>,
    shown: Cell<bool>,
    question: ask::Slot,
}
impl Live {
    fn stop(&self) {
        (self.say)(Say::Stop);
        if let Some(w) = self.question.take() {
            w.close();
        }
    }
}

impl Jobs {
    fn new(app: &gtk::Application) -> Rc<Jobs> {
        parts::sheet();
        let list = gtk::Box::new(gtk::Orientation::Vertical, 0);
        Rc::new(Jobs { app: app.clone(), win: RefCell::default(), list, live: RefCell::default(), less: Cell::new(smooth_kit::store::load::<Kept>("files-jobs.toml").less) })
    }

    async fn follow(self: Rc<Jobs>, events: Receiver<Event>, forever: bool, say: Rc<dyn Fn(Say)>) {
        // The program stays until the work is done, also when its windows are closed.
        let _hold = self.app.hold();
        let live = self.add(say.clone(), forever);
        let mut told = false;
        let mut end = None;
        while let Ok(e) = events.recv().await {
            match e {
                Event::Progress(p) => {
                    live.row.show(&p, None);
                    live.now.replace(p);
                    self.look(&live);
                }
                Event::Ask(q) => {
                    told |= matches!(q.trouble, ops::Trouble::Failed { .. });
                    if let Some(w) = self.parent(&live) {
                        let (a, all) = ask::question(&w, &q, &live.question).await;
                        live.question.take();
                        say(Say::Answer(a, all));
                    } else {
                        say(Say::Answer(Answer::Skip, q.more));
                    }
                    live.since.set(Instant::now());
                    self.later(&live);
                }
                Event::Done(o) => {
                    end = Some(o);
                    break;
                }
            }
        }
        let end = end.unwrap_or_default();
        if live.shown.get() {
            live.row.show(&live.now.borrow(), Some(&end));
            glib::timeout_future(END).await;
        }
        self.remove(&live);
        // What was asked about is known already, and the window of the files says what one thing alone had.
        if end.failed.len() > 1 && !end.stopped && !told {
            if let Some(w) = self.parent(&live) {
                dialog::ask(&w, t!("Не удалось", "Failed", ar: "فشل", ja: "失敗", pt: "Falhou", zh: "失败", es: "Falló", de: "Fehlgeschlagen", fr: "Échec", tr: "Başarısız", tw: "失敗", uk: "Не вдалося", pl: "Niepowodzenie"), &reasons(&end), &[(t!("ОК", "OK", ar: "موافق", ja: "OK", pt: "OK", zh: "确定", es: "Aceptar", tw: "確定", uk: "ОК", de: "In Ordnung", pl: "OK"), dialog::Kind::Primary)]).await;
            }
        }
    }

    fn add(self: &Rc<Jobs>, say: Rc<dyn Fn(Say)>, forever: bool) -> Rc<Live> {
        let (me, slot) = (Rc::downgrade(self), Rc::new(RefCell::new(std::rc::Weak::<Live>::new())));
        let on = |f: fn(&Rc<Jobs>, &Live)| {
            let (me, slot) = (me.clone(), slot.clone());
            move || {
                if let (Some(me), Some(l)) = (me.upgrade(), slot.borrow().upgrade()) {
                    f(&me, &l)
                }
            }
        };
        let row = Row::new(
            on(|_, l| {
                // The job says so itself a moment later; the button must not wait for that.
                let on = !l.now.borrow().paused;
                l.now.borrow_mut().paused = on;
                l.row.show(&l.now.borrow(), None);
                (l.say)(Say::Pause(on));
            }),
            on(|_, l| l.stop()),
            on(|me, _| me.turn()),
        );
        let live = Rc::new(Live { row, say, forever, now: RefCell::default(), since: Cell::new(Instant::now()), shown: Cell::new(false), question: RefCell::default() });
        slot.replace(Rc::downgrade(&live));
        live.row.show(&Progress::default(), None);
        self.live.borrow_mut().push(live.clone());
        self.later(&live);
        live
    }
    /// Looks again when the moment is over.
    fn later(self: &Rc<Jobs>, live: &Rc<Live>) {
        let (me, live) = (Rc::downgrade(self), Rc::downgrade(live));
        glib::timeout_add_local_once(WAIT + Duration::from_millis(5), move || {
            if let (Some(me), Some(l)) = (me.upgrade(), live.upgrade()) {
                me.look(&l)
            }
        });
    }
    fn look(self: &Rc<Jobs>, live: &Rc<Live>) {
        let there = self.live.borrow().iter().any(|l| Rc::ptr_eq(l, live));
        if there && !live.shown.get() && live.question.borrow().is_none() && live.since.get().elapsed() >= WAIT {
            live.shown.set(true);
            self.list.append(&live.row.root);
            self.lay();
            let win = self.win.borrow().is_none().then(|| self.window());
            if let Some(w) = win {
                self.win.replace(Some(w.clone()));
                w.win.present();
            }
        }
        self.tell();
    }
    fn remove(&self, live: &Rc<Live>) {
        self.live.borrow_mut().retain(|l| !Rc::ptr_eq(l, live));
        if live.shown.get() {
            self.list.remove(&live.row.root);
            self.lay();
        }
        if !self.live.borrow().iter().any(|l| l.shown.get()) {
            if let Some(w) = self.win.take() {
                w.win.destroy();
            }
        }
        self.tell();
    }
    fn lay(&self) {
        let live = self.live.borrow();
        let shown: Vec<_> = live.iter().filter(|l| l.shown.get()).collect();
        shown.iter().for_each(|l| l.row.lay(shown.len() == 1, !self.less.get()));
    }
    fn turn(&self) {
        self.less.set(!self.less.get());
        smooth_kit::store::save("files-jobs.toml", &Kept { less: self.less.get() });
        self.lay();
    }
    /// Title and dock: how far all of it is.
    fn tell(&self) {
        let live = self.live.borrow();
        let shown: Vec<_> = live.iter().filter(|l| l.shown.get()).collect();
        let part = shown.iter().map(|l| row::part(&l.now.borrow())).sum::<f64>() / shown.len().max(1) as f64;
        dock::show(&self.app, (!shown.is_empty()).then_some(part));
        if let (Some(w), Some(l)) = (&*self.win.borrow(), shown.first()) {
            let what = if shown.len() == 1 { row::said(&l.now.borrow(), None).title } else { several(shown.len()) };
            w.set_title(&format!("{:.0}% · {what}", (part * 100.0).floor()));
        }
    }

    fn window(self: &Rc<Jobs>) -> Window {
        let w = Window::new(
            &self.app,
            "jobs",
            t!("Выполнение операции", "Working…", ar: "جارٍ العمل…", ja: "処理中…", pt: "Trabalhando…", zh: "正在执行操作…", es: "Trabajando…", de: "Arbeiten…", fr: "Opération en cours…", tr: "Çalışılıyor…", tw: "正在執行操作…", uk: "Виконується…", pl: "W toku…"),
            "arrow_sync",
            500,
            236,
        );
        w.win.set_resizable(false);
        // As high as the jobs in it.
        w.win.set_default_size(-1, -1);
        // There is nothing to make bigger.
        let buttons = w.win.titlebar().and_then(|h| h.first_child()).and_then(|c| c.last_child());
        if let Some(max) = buttons.and_then(|b| b.first_child()).and_then(|b| b.next_sibling()) {
            max.set_visible(false);
        }
        let scroll = gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).propagate_natural_height(true).max_content_height(620).width_request(500).child(&self.list).build();
        w.set_body(&scroll);
        let keys = gtk::EventControllerKey::new();
        let me = w.win.downgrade();
        keys.connect_key_pressed(move |_, k, _, _| {
            if k == gtk::gdk::Key::Escape {
                me.upgrade().iter().for_each(|w| w.close());
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
        w.win.add_controller(keys);
        let me = Rc::downgrade(self);
        w.win.connect_close_request(move |w| {
            if let Some(me) = me.upgrade() {
                let w = w.clone().upcast::<gtk::Window>();
                task::spawn(async move { me.close(&w).await });
            }
            // It goes when the last job has ended.
            glib::Propagation::Stop
        });
        w
    }
    /// Closing the window stops the work. That of several jobs is not stopped by accident.
    async fn close(&self, w: &gtk::Window) {
        let shown = || self.live.borrow().iter().filter(|l| l.shown.get()).cloned().collect::<Vec<_>>();
        let n = shown().len();
        if n > 1 {
            let text = t!("Остановить все операции?", "Stop all jobs?", de: "Alle Vorgänge anhalten?", es: "¿Detener todas las operaciones?", fr: "Arrêter toutes les opérations ?", pt: "Parar todas as operações?", it: "Interrompere tutte le operazioni?", uk: "Зупинити всі операції?", pl: "Zatrzymać wszystkie operacje?", ja: "すべての処理を中止しますか?", zh: "停止所有操作？", tw: "要停止所有作業嗎？");
            if dialog::ask(
                w,
                text,
                &several(n),
                &[
                    (t!("Да", "Yes", ar: "نعم", ja: "はい", pt: "Sim", zh: "是", cs: "Ano", es: "Sí", de: "Ja", fr: "Oui", tr: "Evet", tw: "是", ko: "예", uk: "Так", pl: "Tak"), dialog::Kind::Danger),
                    (
                        t!("Нет", "No", ar: "لا", ja: "いいえ", pt: "Não", zh: "否", cs: "Ne", es: "No", de: "Nein", fr: "Non", tr: "Hayır", tw: "否", ko: "아니요", uk: "Ні", pl: "Nie"),
                        dialog::Kind::Plain,
                    ),
                ],
            )
            .await
                != Some(0)
            {
                return;
            }
        }
        shown().iter().for_each(|l| l.stop());
    }
    /// What a question lies on: the window of the work, or the one the user has in front.
    fn parent(&self, live: &Live) -> Option<gtk::Window> {
        let own = self.win.borrow().as_ref().filter(|_| live.shown.get()).map(|w| w.win.clone().upcast());
        own.or_else(|| self.app.active_window()).or_else(|| self.app.windows().into_iter().next())
    }
}
fn several(n: usize) -> String {
    tf!("Операций: {}", "{} jobs", de: "{} Vorgänge", es: "{} operaciones", fr: "{} opérations", pt: "{} operações", it: "{} operazioni", uk: "Операцій: {}", pl: "Operacje: {}", ja: "{} 件の処理", zh: "{} 个操作", tw: "{} 個作業", n)
}
/// `Ember.jpg: Permission denied`, the first few.
fn reasons(o: &Outcome) -> String {
    const SOME: usize = 5;
    let mut all: Vec<String> = o.failed.iter().take(SOME).map(|(p, why)| format!("{}: {why}", p.file_name().unwrap_or(p.as_os_str()).to_string_lossy())).collect();
    if o.failed.len() > SOME {
        all.push(tf!("…и ещё {}", "…and {} more", ar: "…و{} أخرى", ja: "…他 {} 件", pt: "…e mais {}", zh: "…还有 {} 个", es: "…y {} más", de: "…und {} weitere", fr: "…et {} de plus", tr: "…ve {} tane daha", tw: "…還有 {} 個", ko: "…외 {}개", uk: "…і ще {}", pl: "…i jeszcze {}", o.failed.len() - SOME));
    }
    all.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn many_reasons_are_cut_short() {
        let o = Outcome { failed: (0..7).map(|i| (format!("/a/{i}").into(), "no".into())).collect(), ..Outcome::default() };
        assert_eq!(reasons(&o), "0: no\n1: no\n2: no\n3: no\n4: no\n…and 2 more");
    }
}
