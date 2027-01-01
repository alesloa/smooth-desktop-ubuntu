//! Readings on their way into the window: the meter, and the lists that are read now and then.
use super::*;

/// Readings between two looks at a list that is on the screen.
const SOMETIMES: u64 = 5;
/// A rule says the same again for as long as its reason lasts.
const AGAIN: Duration = Duration::from_secs(300);
fn is_news(last: &mut Option<(String, Instant)>, text: &str, now: Instant) -> bool {
    if last.as_ref().is_some_and(|(t, at)| t == text && now.duration_since(*at) < AGAIN) {
        return false;
    }
    *last = Some((text.into(), now));
    true
}

impl App {
    pub(super) fn measure(&self) {
        let meter = Meter::start(self.settings.borrow().every);
        let (rx, me) = (meter.snapshots.clone(), self.me.clone());
        *self.meter.borrow_mut() = Some(meter);
        task::spawn(async move {
            while let Ok(mut snap) = rx.recv().await {
                // Only the newest one, if it took longer.
                while let Ok(newer) = rx.try_recv() {
                    snap = newer;
                }
                let Some(a) = me.upgrade() else { return };
                let keep = a.settings.borrow().history;
                let look = a.settings.borrow().suspicious && !a.hidden() && a.page.get() == Page::Processes;
                let s = snap.clone();
                let work = move || {
                    let said = store::enforce(&s);
                    if keep {
                        store::remember(&s);
                    }
                    let reasons = look.then(|| s.procs.iter().map(|p| (p.pid, crate::suspect::reasons(p))).filter(|r| !r.1.is_empty()).collect());
                    (said, reasons)
                };
                drop(a);
                let done = task::background(work).await;
                let (Some(a), Ok((said, reasons))) = (me.upgrade(), done) else { continue };
                a.arrived(snap, reasons, said);
            }
        });
        // To find a process by its service, and to go from one to the other.
        self.read("services", sys::services::all, |d, v| d.services = v.ok());
    }
    /// While the window is away, a message in it would reach nobody.
    fn notify(&self, text: &str) {
        let Some(app) = self.w.win.application().filter(|_| self.hidden() && is_news(&mut self.noticed.borrow_mut(), text, Instant::now())) else { return };
        let n = gio::Notification::new(&self.w.win.title().unwrap_or_default());
        n.set_body(Some(text));
        // The next one takes the place of this one.
        app.send_notification(Some("rules"), &n);
    }
    fn arrived(&self, snap: Arc<Snapshot>, reasons: Option<HashMap<u32, Vec<crate::suspect::Reason>>>, said: Vec<String>) {
        self.tray.borrow().iter().for_each(|t| t.update(&snap));
        let number = snap.number;
        {
            let mut d = self.data.borrow_mut();
            d.snap = snap.clone();
            if let Some(r) = reasons {
                d.reasons = r;
            }
        }
        if !said.is_empty() {
            self.toast(&said.join("; "));
            self.notify(&said.join("\n"));
        }
        if self.hidden() {
            return;
        }
        let page = self.page.get();
        if !page.has_table() {
            let body = self.bodies.borrow().get(&page).cloned();
            return body.iter().for_each(|b| b.update(&snap));
        }
        if number.is_multiple_of(SOMETIMES) {
            self.read_lists(false);
        }
        // These do not come from the meter.
        if !matches!(page, Page::Services | Page::Startup | Page::History | Page::Minutes) {
            self.rebuild();
        }
    }
    /// What the page shows beside the processes. `now`: it has just come.
    pub(super) fn read_lists(&self, now: bool) {
        match self.page.get() {
            Page::Services => self.read("services", sys::services::all, |d, v| match v {
                Ok(v) => d.services = Some(v),
                Err(_) => d.services = Some(d.services.take().unwrap_or_default()),
            }),
            Page::Startup => self.read("startup", sys::startup::all, |d, v| d.startup = Some(v)),
            Page::History => {
                let days = self.days.get();
                self.read("history", move || store::history(days), |d, v| d.history = Some(v))
            }
            Page::Minutes => self.read("minutes", || store::minutes().into_iter().map(|m| (smooth_kit::fmt::friendly(m.at), m)).collect(), |d, v| d.minutes = Some(v)),
            Page::Users => self.read("sessions", sys::users::all, |d, v| d.sessions = v),
            Page::Rules => {
                self.data.borrow_mut().rules = store::rules();
                if now {
                    self.rebuild();
                }
            }
            _ => {}
        }
    }
    fn read<T: Send + 'static>(&self, what: &'static str, work: impl FnOnce() -> T + Send + 'static, put: impl FnOnce(&mut Data, T) + 'static) {
        let n = {
            let mut a = self.asked.borrow_mut();
            let n = a.entry(what).or_default();
            *n += 1;
            *n
        };
        let me = self.me.clone();
        task::spawn(async move {
            let Ok(v) = task::background(work).await else { return };
            // A newer one is on its way.
            let Some(a) = me.upgrade().filter(|a| a.asked.borrow().get(what) == Some(&n)) else { return };
            put(&mut a.data.borrow_mut(), v);
            a.rebuild();
        });
    }
    /// After something was changed: the services need a moment to become what they were told.
    pub(super) fn read_soon(&self) {
        self.read_lists(true);
        for ms in [600, 2500] {
            let me = self.me.clone();
            glib::timeout_add_local_once(Duration::from_millis(ms), move || me.upgrade().iter().for_each(|a| a.read_lists(false)));
        }
        self.meter.borrow().iter().for_each(|m| m.now());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_notice_is_not_repeated_while_its_reason_lasts() {
        let (mut last, at) = (None, Instant::now());
        let after = |s: u64| at + Duration::from_secs(s);
        assert!(is_news(&mut last, "a", at));
        assert!(!is_news(&mut last, "a", after(30)) && !is_news(&mut last, "a", after(290)));
        assert!(is_news(&mut last, "b", after(291)), "another one is told at once");
        assert!(is_news(&mut last, "a", after(292)));
        assert!(is_news(&mut last, "a", after(600)), "and after a while it is told again");
    }
}
