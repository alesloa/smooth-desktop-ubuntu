//! Letters typed on a list, as in the task manager of Windows: they go into the search. This only says how one typed
//! character changes the text there.

/// The text after `ch` is typed, `None` when the key changes nothing. Backspace takes the last letter, Escape all of them.
pub fn typed(now: &str, ch: char) -> Option<String> {
    match ch {
        '\u{8}' => {
            let last = now.chars().next_back()?;
            Some(now[..now.len() - last.len_utf8()].to_string())
        }
        '\u{1b}' => (!now.is_empty()).then(String::new),
        // A space alone would find nothing anybody means.
        ' ' if now.is_empty() => None,
        c if !c.is_control() => Some(format!("{now}{c}")),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::typed;

    #[test]
    fn letters_append_and_control_keys_edit() {
        assert_eq!(typed("", 'f'), Some("f".into()));
        assert_eq!(typed("fi", 'r'), Some("fir".into()));
        assert_eq!(typed("fir", '\u{8}'), Some("fi".into()));
        assert_eq!(typed("", '\u{8}'), None);
        assert_eq!(typed("fir", '\u{1b}'), Some(String::new()));
        assert_eq!(typed("", '\u{1b}'), None);
        assert_eq!(typed("fir", '\t'), None);
        assert_eq!(typed("fir", '\r'), None);
        assert_eq!((typed("", ' '), typed("a", ' ')), (None, Some("a ".into())));
    }
    #[test]
    fn text_is_edited_by_characters_not_bytes() {
        assert_eq!(typed("фай", '\u{8}'), Some("фа".into()));
        assert_eq!(typed("фа", 'ж'), Some("фаж".into()));
    }
}
