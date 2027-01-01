//! Questions that can take a while, such as those to other programs, go to a thread of their own.
use std::sync::{mpsc, Arc, Mutex};

pub struct Beside<Q, A> {
    ask: mpsc::SyncSender<Q>,
    said: Arc<Mutex<A>>,
}
impl<Q: Send + 'static, A: Clone + Default + Send + 'static> Beside<Q, A> {
    pub fn new(mut answer: impl FnMut(Q) -> A + Send + 'static) -> Beside<Q, A> {
        let (ask, asked) = mpsc::sync_channel::<Q>(1);
        let said = Arc::new(Mutex::new(A::default()));
        let to = said.clone();
        let run = move || {
            for q in asked {
                let a = answer(q);
                *to.lock().unwrap_or_else(|e| e.into_inner()) = a;
            }
        };
        if let Err(e) = std::thread::Builder::new().name("meter-slow".into()).spawn(run) {
            eprintln!("cannot measure everything: {e}");
        }
        Beside { ask, said }
    }
    /// Nothing happens if one is waiting already.
    pub fn ask(&self, q: Q) {
        let _ = self.ask.try_send(q);
    }
    /// The last answer, or nothing so far.
    pub fn said(&self) -> A {
        self.said.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn nobody_waits_for_an_answer() {
        let b = Beside::new(|n: u32| {
            std::thread::sleep(Duration::from_millis(50));
            n + 1
        });
        b.ask(1);
        for _ in 0..100 {
            assert!(b.said() == 0 || b.said() == 2);
            if b.said() == 2 {
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("it never said anything");
    }
}
