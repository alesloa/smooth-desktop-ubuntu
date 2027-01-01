//! Every text that the bar shows has to be there in every language, and no language keeps one that nobody shows.
use std::collections::BTreeSet;
use std::path::Path;

fn sources(dir: &Path, all: &mut String) {
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            sources(&p, all);
        } else if p.extension().is_some_and(|e| e == "rs") {
            let code = std::fs::read_to_string(&p).unwrap();
            // The tests stand at the end, and have texts of their own.
            *all += code.split("#[cfg(test)]\nmod ").next().unwrap();
        }
    }
}

/// The text that starts at this quote, as the compiler would read it.
fn quoted(s: &str) -> Option<String> {
    let mut out = String::new();
    let mut c = s.strip_prefix('"')?.chars();
    loop {
        match c.next()? {
            '"' => return Some(out),
            '\\' => match c.next()? {
                'n' => out.push('\n'),
                'u' => {
                    let hex: String = c.by_ref().skip(1).take_while(|c| *c != '}').collect();
                    out.push(char::from_u32(u32::from_str_radix(&hex, 16).ok()?)?);
                }
                x => out.push(x),
            },
            x => out.push(x),
        }
    }
}

/// The texts in the brackets of each call of this function.
fn calls(code: &str, call: &str) -> Vec<Vec<String>> {
    let mut all = vec![];
    for (at, _) in code.match_indices(call) {
        if code[..at].chars().next_back().is_some_and(|c| c.is_alphanumeric() || c == '_') {
            continue;
        }
        let (mut deep, mut i, mut texts) = (1, at + call.len(), vec![]);
        while deep > 0 && i < code.len() {
            let rest = &code[i..];
            match rest.as_bytes()[0] {
                b'(' => deep += 1,
                b')' => deep -= 1,
                b'"' => {
                    let Some(t) = quoted(rest) else { break };
                    let mut end = 1;
                    while rest.as_bytes()[end] != b'"' {
                        end += if rest.as_bytes()[end] == b'\\' { 2 } else { 1 };
                    }
                    i += end;
                    texts.push(t);
                }
                _ => {}
            }
            i += code[i..].chars().next().unwrap().len_utf8();
        }
        all.push(texts);
    }
    all
}

#[test]
fn every_text_is_in_every_language() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let mut code = String::new();
    for part in ["core/src", "platform/src", "shell/src"] {
        sources(&root.join(part), &mut code);
    }
    let mut asked: BTreeSet<String> = calls(&code, "tr(").into_iter().flatten().collect();
    asked.extend(calls(&code, "plural(").into_iter().filter(|t| t.len() == 2).map(|t| t.join("|")));
    // Names in a list or a constant are translated where they are shown.
    asked.extend(calls(&code, " tool(").into_iter().filter_map(|t| t.into_iter().next()));
    let pages = code.split_once("const PAGES: ").and_then(|p| p.1.split_once("\n];")).map_or("", |p| p.0);
    asked.extend(pages.lines().filter_map(|l| quoted(l.trim().strip_prefix('(')?)));
    for (at, _) in code.match_indices("tr(") {
        let name: String = code[at + 3..].chars().take_while(|c| c.is_ascii_uppercase() || *c == '_').collect();
        if let Some((_, text)) = code.split_once(&format!("const {name}: &str = ")).filter(|_| !name.is_empty()) {
            asked.extend(quoted(text));
        }
    }
    asked.remove("");
    // Names of tools and the like stand in lists, far from the call, so any text of the program counts as shown.
    let shown = |t: &str| t.split('|').all(|t| code.contains(&format!("\"{}\"", t.replace('"', "\\\""))));
    let (mut wrong, mut known) = (vec![], BTreeSet::new());
    for f in std::fs::read_dir(root.join("core/src/lang")).unwrap().flatten() {
        let name = f.file_name().into_string().unwrap();
        // English is what the program itself says.
        if name == "en.txt" {
            continue;
        }
        let file = std::fs::read_to_string(f.path()).unwrap();
        let has: BTreeSet<String> = file.lines().filter(|l| !l.starts_with('@')).filter_map(|l| Some(l.split_once(" = ")?.0.into())).collect();
        wrong.extend(asked.difference(&has).map(|t| format!("{name} lacks: {t}")));
        known.extend(has);
    }
    wrong.extend(known.iter().filter(|t| !shown(t)).map(|t| format!("nobody shows: {t}")));
    assert!(wrong.is_empty(), "{}\n{}", wrong.len(), wrong.join("\n"));
}
