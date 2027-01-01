//! The files themselves: reading them on a thread, their order, their groups and which ones are chosen.
use smooth_fs::listing::{self, GroupBy, Order, SortBy};
use smooth_fs::{Cancel, Entry, Location};
use smooth_kit::async_channel::Sender;
use std::collections::{BTreeMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// A file with a number made of its path, so that a folder that is read again is still about the same files.
#[derive(Clone, Debug)]
pub struct Item {
    pub id: u64,
    pub e: Arc<Entry>,
}
impl Item {
    pub fn new(e: Entry) -> Item {
        Item { id: id(&e.path), e: Arc::new(e) }
    }
}
pub fn id(p: &Path) -> u64 {
    let mut h = DefaultHasher::new();
    p.as_os_str().hash(&mut h);
    h.finish()
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Section {
    pub key: i64,
    pub title: String,
    /// All in it, and those that are shown from `from` on: none when it is folded.
    pub count: usize,
    pub from: usize,
    pub len: usize,
}
/// How the files are put in order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Rule {
    pub order: Order,
    pub group: GroupBy,
    pub filter: String,
    pub folded: HashSet<i64>,
}
#[derive(Clone, Debug, Default)]
pub struct Shown {
    /// Everything in the place, in order.
    pub all: Vec<Item>,
    pub items: Vec<Item>,
    /// Empty without groups.
    pub sections: Vec<Section>,
    /// With those in folded groups.
    pub count: usize,
}
impl Shown {
    pub fn find(&self, id: u64) -> Option<usize> {
        self.items.iter().position(|i| i.id == id)
    }
}

fn sort(all: &mut Vec<Item>, order: Order) {
    if order.by == SortBy::Type && all.len() > 500 {
        // The words for the types are looked up once for each file, and not again for every pair.
        let mut plain: Vec<Entry> = all.iter().map(|i| (*i.e).clone()).collect();
        listing::sort(&mut plain, order, GroupBy::None);
        *all = plain.into_iter().map(Item::new).collect();
    } else {
        all.sort_by(|a, b| listing::compare(&a.e, &b.e, order));
    }
}
/// For many files on a thread.
pub fn arrange(mut all: Vec<Item>, rule: &Rule) -> Shown {
    let mut sections = vec![];
    if rule.group == GroupBy::None {
        sort(&mut all, rule.order);
    } else {
        let mut groups: BTreeMap<i64, (String, Vec<Item>)> = BTreeMap::new();
        for i in all.drain(..) {
            let (key, title) = listing::group(&i.e, rule.group);
            groups.entry(key).or_insert_with(|| (title, vec![])).1.push(i);
        }
        for (key, (title, mut some)) in groups {
            sort(&mut some, rule.order);
            sections.push(Section { key, title, count: some.len(), ..Section::default() });
            all.append(&mut some);
        }
    }
    let filter = rule.filter.to_lowercase();
    let fits = |i: &&Item| filter.is_empty() || i.e.name.to_lowercase().contains(&filter);
    if sections.is_empty() {
        let items: Vec<Item> = all.iter().filter(fits).cloned().collect();
        return Shown { count: items.len(), all, items, sections };
    }
    let (mut items, mut at, mut count) = (Vec::with_capacity(all.len()), 0, 0);
    for s in &mut sections {
        let some: Vec<&Item> = all[at..at + s.count].iter().filter(fits).collect();
        at += s.count;
        (s.count, s.from) = (some.len(), items.len());
        count += some.len();
        if !rule.folded.contains(&s.key) {
            s.len = some.len();
            items.extend(some.into_iter().cloned());
        }
    }
    sections.retain(|s| s.count > 0);
    Shown { all, items, sections, count }
}

/// What a reader says: what there is so far, then everything.
pub enum News {
    SoFar(Shown),
    All(std::io::Result<Shown>),
}
/// Reads a place. On a thread. `parts` shows something before all of it is there.
pub fn read(at: &Location, hidden: bool, rule: &Rule, stop: &Cancel, parts: bool, say: &Sender<News>) {
    let mut all: Vec<Item> = vec![];
    let mut next = Instant::now();
    let done = listing::read(at, hidden, stop, &mut |some| {
        all.extend(some.into_iter().map(Item::new));
        let now = Instant::now();
        if parts && now >= next && !all.is_empty() && !stop.is() {
            let _ = say.try_send(News::SoFar(arrange(all.clone(), rule)));
            // Putting them in order again and again must not cost more than the reading.
            next = Instant::now() + Duration::from_millis(150).max(now.elapsed() * 4);
        }
    });
    if !stop.is() {
        let _ = say.try_send(News::All(done.map(|()| arrange(all, rule))));
    }
}

/// What is chosen. The focus is the one the keys start from, the anchor where a range with Shift begins.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Chosen {
    pub ids: HashSet<u64>,
    pub focus: Option<u64>,
    pub anchor: Option<u64>,
}
impl Chosen {
    pub fn has(&self, id: u64) -> bool {
        self.ids.contains(&id)
    }
    pub fn only(&mut self, id: u64) {
        self.ids.clear();
        self.ids.insert(id);
        (self.focus, self.anchor) = (Some(id), Some(id));
    }
    pub fn toggle(&mut self, id: u64) {
        if !self.ids.remove(&id) {
            self.ids.insert(id);
        }
        (self.focus, self.anchor) = (Some(id), Some(id));
    }
    /// From the anchor to `to`, in the order they are shown in. `add` keeps what was chosen before.
    pub fn range(&mut self, items: &[Item], to: usize, add: bool) {
        let Some(end) = items.get(to) else { return };
        let from = self.anchor.or(self.focus).and_then(|a| items.iter().position(|i| i.id == a)).unwrap_or(to);
        if !add {
            self.ids.clear();
        }
        self.ids.extend(items[from.min(to)..=from.max(to)].iter().map(|i| i.id));
        self.anchor = Some(items[from].id);
        self.focus = Some(end.id);
    }
    /// Forgets those that are no longer shown. The focus goes to the one that is now where its file was.
    pub fn keep(&mut self, items: &[Item], was: Option<usize>) {
        if !self.ids.is_empty() {
            let there: HashSet<u64> = items.iter().map(|i| i.id).collect();
            self.ids.retain(|i| there.contains(i));
        }
        let gone = |id: Option<u64>| id.is_some_and(|id| !items.iter().any(|i| i.id == id));
        if gone(self.focus) {
            self.focus = was.and_then(|w| items.get(w.min(items.len().saturating_sub(1)))).map(|i| i.id);
        }
        if gone(self.anchor) {
            self.anchor = self.focus;
        }
    }
}

/// The next name that begins with what was typed, from `start` on and around the end.
pub fn typed<'a>(len: usize, start: usize, text: &str, name: impl Fn(usize) -> &'a str) -> Option<usize> {
    let text = text.to_lowercase();
    if text.is_empty() {
        return None;
    }
    (0..len).map(|k| (start + k) % len).find(|i| name(*i).chars().flat_map(char::to_lowercase).take(text.chars().count()).eq(text.chars()))
}
/// How much of a name is chosen when it is changed: all but the ending. In letters.
pub fn stem(name: &str, folder: bool) -> usize {
    match name.rfind('.') {
        Some(dot) if dot > 0 && !folder => name[..dot].chars().count(),
        _ => name.chars().count(),
    }
}
/// A name as it is shown when the settings hide the endings.
pub fn shown_name(e: &Entry, endings: bool) -> &str {
    if endings || e.folder {
        return &e.name;
    }
    match e.name.rfind('.') {
        Some(dot) if dot > 0 => &e.name[..dot],
        _ => &e.name,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn items(names: &[&str]) -> Vec<Item> {
        names.iter().map(|n| Item::new(Entry { path: Path::new("/x").join(n), name: n.to_string(), folder: n.ends_with('/'), ..Entry::default() })).collect()
    }
    fn names(v: &[Item]) -> Vec<&str> {
        v.iter().map(|i| i.e.name.as_str()).collect()
    }

    #[test]
    fn the_filter_looks_anywhere_in_the_name() {
        let s = arrange(items(&["Report.txt", "notes.md", "old report.txt"]), &Rule { filter: "REP".into(), ..Rule::default() });
        assert_eq!(names(&s.items), ["old report.txt", "Report.txt"]);
        assert_eq!((s.all.len(), s.count), (3, 2));
    }
    #[test]
    fn a_range_starts_at_the_anchor_in_both_directions() {
        let v = items(&["a", "b", "c", "d", "e"]);
        let mut c = Chosen::default();
        c.only(v[2].id);
        c.range(&v, 4, false);
        assert_eq!((c.ids.len(), c.focus), (3, Some(v[4].id)));
        c.range(&v, 1, false);
        assert_eq!((c.ids.len(), c.has(v[1].id), c.has(v[3].id)), (2, true, false));
        c.toggle(v[4].id);
        c.range(&v, 3, true);
        assert_eq!(c.ids.len(), 4);
    }
    #[test]
    fn the_selection_outlives_a_change_of_the_folder() {
        let v = items(&["a", "b", "c", "d"]);
        let mut c = Chosen::default();
        c.only(v[1].id);
        c.toggle(v[3].id);
        c.keep(&items(&["0", "a", "b", "c"]), Some(3));
        assert_eq!((c.ids.len(), c.has(v[1].id)), (1, true));
        assert_eq!(c.focus, Some(v[2].id), "the one that took its place");
        c.keep(&[], Some(0));
        assert_eq!(c, Chosen::default());
    }
    #[test]
    fn typing_goes_to_the_next_name_and_around() {
        let v = ["Notes", "report", "Reports", "Ärger"];
        let at = |start, text| typed(v.len(), start, text, |i| v[i]);
        assert_eq!((at(0, "rep"), at(2, "REP"), at(3, "n"), at(0, "x"), at(0, "ä")), (Some(1), Some(2), Some(0), None, Some(3)));
        assert_eq!(typed(0, 0, "a", |_| ""), None);
    }
    #[test]
    fn the_ending_is_left_out_of_a_new_name() {
        assert_eq!((stem("photo.jpg", false), stem(".bashrc", false), stem("v1.2", true), stem("übung.tar", false)), (5, 7, 4, 5));
    }
    #[test]
    fn a_folder_is_read_in_order() {
        let dir = std::env::temp_dir().join(format!("smooth-view-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        std::fs::write(dir.join("b.txt"), "b").unwrap();
        std::fs::write(dir.join("a.txt"), "a").unwrap();
        let (tx, rx) = smooth_kit::async_channel::unbounded();
        read(&Location::Folder(dir.clone()), false, &Rule::default(), &Cancel::default(), false, &tx);
        let Ok(News::All(Ok(s))) = rx.try_recv() else { panic!("nothing read") };
        assert_eq!(names(&s.items), ["sub", "a.txt", "b.txt"]);
        std::fs::remove_dir_all(&dir).unwrap();
        read(&Location::Folder(dir), false, &Rule::default(), &Cancel::default(), false, &tx);
        assert!(matches!(rx.try_recv(), Ok(News::All(Err(e))) if e.kind() == std::io::ErrorKind::NotFound));
    }
}
