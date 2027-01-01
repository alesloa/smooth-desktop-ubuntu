//! The search: which processes a typed text finds, and where it stands in what is shown.
use super::Data;
use crate::data::Proc;
use std::collections::HashSet;
use std::ops::Range;

/// One search over the processes. `q` has no spaces around it and small letters; an empty one finds everything.
pub(super) struct Query<'a> {
    q: &'a str,
    /// Processes of a service whose description has the text in it.
    hosts: HashSet<u32>,
    /// `q` as a path, when it looks like one. Other texts are not looked for in the paths: "home" would find everything.
    path: Option<String>,
}
impl<'a> Query<'a> {
    pub(super) fn new(d: &'a Data, q: &'a str) -> Self {
        let named = |s: &&crate::sys::services::Service| s.pid != 0 && s.about.to_lowercase().contains(q);
        let hosts = if q.is_empty() { HashSet::new() } else { d.services.iter().flatten().filter(named).map(|s| s.pid).collect() };
        Query { q, hosts, path: q.contains('/').then(|| q.trim_matches(['"', '\'']).to_string()) }
    }
    pub(super) fn finds(&self, p: &Proc) -> bool {
        let has = |s: &str| s.to_lowercase().contains(self.q);
        self.q.is_empty()
            || has(&p.name)
            || p.pid.to_string() == self.q
            || [&p.app_name, &p.title, &p.unit].into_iter().flatten().any(|s| has(s))
            || p.boxed.is_some_and(has)
            || self.hosts.contains(&p.pid)
            || self.path.as_deref().is_some_and(|q| p.exe.as_deref().is_some_and(|e| e.to_string_lossy().to_lowercase().contains(q)))
    }
    /// Details shows the command line, so its arguments are searched there too: "server.js" tells one node from another.
    pub(super) fn finds_args(&self, cmd: &str) -> bool {
        args(cmd).to_lowercase().contains(self.q)
    }
}
/// A command line without the program it starts.
fn args(cmd: &str) -> &str {
    cmd.find(' ').map_or("", |i| &cmd[i..])
}

/// Where the text stands in `s`, as bytes of `s`.
pub fn find_marks(s: &str, q: &str) -> Vec<Range<usize>> {
    let q: Vec<char> = q.trim().to_lowercase().chars().collect();
    if q.is_empty() {
        return vec![];
    }
    // One small letter for each letter: a few capitals have more, and would move everything behind them.
    let at: Vec<(usize, char)> = s.char_indices().map(|(i, c)| (i, c.to_lowercase().next().unwrap_or(c))).collect();
    let end = |i: usize| at.get(i).map_or(s.len(), |x| x.0);
    let (mut out, mut i) = (vec![], 0);
    while i + q.len() <= at.len() {
        if at[i..i + q.len()].iter().map(|x| x.1).eq(q.iter().copied()) {
            out.push(at[i].0..end(i + q.len()));
            i += q.len();
        } else {
            i += 1;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arguments_without_the_program() {
        assert_eq!(args("/usr/bin/node server.js"), " server.js");
        assert_eq!(args("node"), "");
        assert_eq!(args(""), "");
    }
    #[test]
    fn marks_stand_where_the_text_is() {
        assert_eq!(find_marks("Firefox fire", "FIRE"), [0..4, 8..12]);
        assert_eq!(find_marks("Отчёт", "чё"), vec![4..8]);
        assert_eq!(find_marks("aaa", "aa"), vec![0..2]);
        assert!(find_marks("abc", " ").is_empty() && find_marks("abc", "abcd").is_empty());
        // A capital with a small letter of another length.
        assert_eq!(find_marks("İx", "x"), vec![2..3]);
    }
}
