//! The order of names people expect: numbers by their value, letters without regard to case and accents.
use std::cmp::Ordering;
use std::iter::Peekable;
use std::str::Chars;

/// `2` before `10`, `1-9` before `1-10`, `x (1)` before `x.txt`. Only the same name is equal.
pub fn names(a: &str, b: &str) -> Ordering {
    let (mut x, mut y) = (a.chars().peekable(), b.chars().peekable());
    loop {
        let by = match (x.peek().copied(), y.peek().copied()) {
            (None, None) => return a.cmp(b),
            (None, _) => Ordering::Less,
            (_, None) => Ordering::Greater,
            (Some(c), Some(d)) if c.is_ascii_digit() && d.is_ascii_digit() => numbers(&mut x, &mut y),
            (Some(c), Some(d)) => {
                x.next();
                y.next();
                if c == d {
                    Ordering::Equal
                } else {
                    rank(c).cmp(&rank(d))
                }
            }
        };
        if by != Ordering::Equal {
            return by;
        }
    }
}
/// Both are as long as they like: no number type would do.
fn numbers(x: &mut Peekable<Chars>, y: &mut Peekable<Chars>) -> Ordering {
    while x.next_if_eq(&'0').is_some() {}
    while y.next_if_eq(&'0').is_some() {}
    let mut by = Ordering::Equal;
    loop {
        match (x.next_if(char::is_ascii_digit), y.next_if(char::is_ascii_digit)) {
            (None, None) => return by,
            (None, _) => return Ordering::Less,
            (_, None) => return Ordering::Greater,
            (c, d) => by = by.then(c.cmp(&d)),
        }
    }
}
/// Spaces, other signs, numbers, letters.
fn rank(c: char) -> (u8, char) {
    match c {
        ' ' | '\t' | '\u{a0}' => (0, ' '),
        '0'..='9' => (2, c),
        _ if c.is_ascii() && !c.is_ascii_alphabetic() => (1, c),
        _ => (3, fold(c)),
    }
}
/// The letter without its accent, in small.
pub(super) fn fold(c: char) -> char {
    if c.is_ascii() {
        return c.to_ascii_lowercase();
    }
    // From U+00C0 to U+017F.
    const BASE: &str = "aaaaaaaceeeeiiiidnooooo×ouuuuytsaaaaaaaceeeeiiiidnooooo÷ouuuuyty\
        aaaaaaccccccccddddeeeeeeeeeegggggggghhhhiiiiiiiiiiiijjkkklllllll\
        lllnnnnnnnnnoooooooorrrrrrssssssssttttttuuuuuuuuuuuuwwyyyzzzzzzs";
    thread_local!(static TABLE: Vec<char> = BASE.chars().collect());
    match (c as u32).checked_sub(0xc0) {
        Some(i) if i < 0xc0 => TABLE.with(|t| t.get(i as usize).copied().unwrap_or(c)),
        _ => match c {
            'ё' | 'Ё' => 'е',
            _ => c.to_lowercase().next().unwrap_or(c),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sorted(v: &[&str]) -> Vec<String> {
        let mut v: Vec<String> = v.iter().map(|s| s.to_string()).collect();
        v.sort_by(|a, b| names(a, b));
        v
    }
    #[test]
    fn numbers_in_names_sort_by_value() {
        let v = ["10", "2", "1", "100", "11", "01", "1-10", "1-2", "a10", "a2", "a1", "b", "A", "img10", "img2", "file 10", "file 2", "x.txt", "x (1).txt"];
        assert_eq!(sorted(&v), ["01", "1", "1-2", "1-10", "2", "10", "11", "100", "A", "a1", "a2", "a10", "b", "file 2", "file 10", "img2", "img10", "x (1).txt", "x.txt"]);
        assert_eq!(names(&("a".repeat(5000) + "2"), &("a".repeat(5000) + "10")), Ordering::Less);
        assert_eq!(names("99999999999999999999999998", "99999999999999999999999999"), Ordering::Less);
    }
    #[test]
    fn accents_and_case_come_last() {
        assert_eq!(sorted(&["zoo", "été 10", "eta", "été 2", "", "Éta", "Ünder", "u", "v", "Žal", "z"]), ["", "eta", "Éta", "été 2", "été 10", "u", "Ünder", "v", "z", "Žal", "zoo"]);
        assert_eq!(sorted(&["я", "Б", "а", "ёж", "ель"]), ["а", "Б", "ёж", "ель", "я"]);
        for (c, is) in [
            ('À', 'a'),
            ('ß', 's'),
            ('ÿ', 'y'),
            ('Ā', 'a'),
            ('ć', 'c'),
            ('Đ', 'd'),
            ('ę', 'e'),
            ('ğ', 'g'),
            ('ı', 'i'),
            ('ł', 'l'),
            ('ń', 'n'),
            ('ő', 'o'),
            ('ř', 'r'),
            ('ş', 's'),
            ('ţ', 't'),
            ('ů', 'u'),
            ('ŵ', 'w'),
            ('ź', 'z'),
            ('ž', 'z'),
        ] {
            assert_eq!(fold(c), is, "{c}");
        }
    }
    #[test]
    fn there_is_one_order_whatever_they_start_in() {
        let all: Vec<String> = (0..40).flat_map(|i| [format!("{i}.txt"), format!("{i} m².txt"), format!("²{i}.txt"), format!("{i}²{}.txt", 40 - i)]).collect();
        let by = |n: usize| sorted(&(0..all.len()).map(|i| all[(i * n + n) % all.len()].as_str()).collect::<Vec<_>>());
        for n in [3, 7, 11, 13, 17, 19, 23, 159] {
            assert_eq!(by(n), by(1));
        }
    }
}
