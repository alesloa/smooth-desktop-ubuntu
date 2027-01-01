//! Simple colours for code: comments, texts, numbers and words of the language. It only needs to know a few things of each
//! language, and a file that is cut off in the middle is no trouble.

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Ink {
    Comment,
    Text,
    Number,
    Word,
    /// A heading, a tag, or the name of a value.
    Name,
}
struct Tongue {
    line: &'static [&'static str],
    block: Option<(&'static str, &'static str)>,
    quotes: &'static [u8],
    /// `"""` and the like, which go over several lines.
    long: &'static [&'static str],
    words: &'static str,
    /// A word before `:` or `=` at the beginning of a line is a name.
    names: bool,
    /// SQL and the like.
    any_case: bool,
}
const PLAIN: Tongue = Tongue { line: &[], block: None, quotes: b"\"'", long: &[], words: "", names: false, any_case: false };
const C: Tongue = Tongue { line: &["//"], block: Some(("/*", "*/")), ..PLAIN };
const HASH: Tongue = Tongue { line: &["#"], ..PLAIN };

/// What is written in it, by the ending of the file or the name of the language. `None`: no colours.
fn tongue(lang: &str) -> Option<Tongue> {
    Some(match lang {
        "rust" | "rs" => Tongue { quotes: b"\"", words: "as async await break const continue crate dyn else enum extern false fn for if impl in let loop match mod move mut pub ref return self Self static struct super trait true type union unsafe use where while macro_rules", ..C },
        "c" | "h" | "cpp" | "cc" | "cxx" | "hpp" | "hh" | "chdr" | "cpphdr" | "ino" | "glsl" | "vala" | "objc" | "m" => Tongue { words: "auto bool break case catch char class const constexpr continue default delete do double else enum explicit extern false final float for friend goto if include define ifdef ifndef endif pragma inline int long mutable namespace new noexcept nullptr NULL operator override private protected public register return short signed sizeof static struct switch template this throw true try typedef typename union unsigned using virtual void volatile while", ..C },
        "java" | "kotlin" | "kt" | "kts" | "scala" | "groovy" | "gradle" => Tongue { words: "abstract as boolean break byte case catch char class companion const continue data def default do double else enum extends false final finally float for fun if implements import in instanceof int interface internal is lateinit long new null object open override package private protected public return sealed short static super suspend switch synchronized this throw throws trait true try typealias val var void volatile when while with yield", ..C },
        "c-sharp" | "cs" => Tongue { words: "abstract as async await base bool break byte case catch char class const continue decimal default delegate do double else enum event explicit extern false finally fixed float for foreach get if implicit in int interface internal is lock long namespace new null object operator out override params private protected public readonly record ref return sbyte sealed set short sizeof static string struct switch this throw true try typeof uint ulong unsafe ushort using var virtual void volatile while yield", ..C },
        "js" | "javascript" | "mjs" | "cjs" | "jsx" | "ts" | "typescript" | "tsx" | "typescript-jsx" | "qml" => Tongue { quotes: b"\"'", long: &["`"], words: "abstract any as async await boolean break case catch class const constructor continue debugger declare default delete do else enum export extends false finally for from function get if implements import in instanceof interface keyof let namespace never new null number of private protected public readonly return set static string super switch symbol this throw true try type typeof undefined unknown var void while with yield", ..C },
        "go" => Tongue { long: &["`"], words: "break case chan const continue default defer else error fallthrough false for func go goto if import interface iota map nil package range return select string int bool byte rune struct switch true type var", ..C },
        "swift" | "dart" | "zig" => Tongue { long: &["\"\"\""], words: "as async await break case catch class comptime const continue default defer do else enum extension extends false final fn for func guard if implements import in init inout internal is lazy let mixin nil null open override private protocol pub public repeat required rethrows return self static struct super switch this throw throws true try typealias var void where while with", ..C },
        "php" => Tongue { line: &["//", "#"], words: "abstract and array as break case catch class clone const continue declare default do echo else elseif extends false final finally fn for foreach function global if implements include include_once instanceof interface isset match namespace new null or private protected public readonly require require_once return static switch this throw trait true try unset use var while yield", ..C },
        "css" | "scss" | "less" | "sass" => Tongue { line: if lang == "css" { &[] } else { &["//"] }, names: true, words: "important media import supports keyframes font-face root hover active focus before after", ..C },
        "python" | "py" | "python3" | "pyi" | "julia" | "jl" => Tongue { long: &["\"\"\"", "'''"], words: "and as assert async await break case class continue def del elif else except False finally for from global if import in is lambda match None nonlocal not or pass raise return self True try while with yield", ..HASH },
        "ruby" | "rb" => Tongue { words: "alias and begin break case class def defined do else elsif end ensure false for if in module next nil not or redo require rescue retry return self super then true undef unless until when while yield attr_accessor attr_reader", ..HASH },
        "perl" | "pl" | "pm" | "r" => Tongue { words: "and cmp continue do else elsif eq for foreach function if in last library local my ne next no not or our package redo require return sub TRUE FALSE NULL unless until use while", ..HASH },
        "sh" | "bash" | "zsh" | "fish" | "shellscript" | "dockerfile" | "makefile" | "make" | "mk" | "cmake" | "meson" => Tongue { words: "alias break case cd continue do done echo elif else end esac eval exec exit export fi for from function if in local read return set shift source then trap unset until while FROM RUN COPY ADD CMD ENTRYPOINT ENV ARG WORKDIR EXPOSE VOLUME USER ifeq ifneq endif include", ..HASH },
        "toml" | "yaml" | "yml" | "ini" | "conf" | "cfg" | "desktop" | "properties" | "service" | "env" | "editorconfig" | "gitignore" => Tongue { line: if matches!(lang, "ini" | "desktop" | "service") { &["#", ";"] } else { &["#"] }, names: true, words: "true false null yes no on off", ..HASH },
        "json" | "jsonc" | "json5" | "geojson" | "webmanifest" => Tongue { names: true, words: "true false null", ..C },
        "sql" => Tongue { line: &["--"], block: Some(("/*", "*/")), any_case: true, words: "add all alter and as asc begin between by cascade case check column commit constraint create cross database default delete desc distinct drop else end exists foreign from full function group having if in index inner insert into is join key left like limit not null offset on or order outer primary procedure references returning right rollback select set table then trigger union unique update using values view when where with int integer text varchar boolean timestamp serial", ..PLAIN },
        "lua" | "haskell" | "hs" | "elm" | "ada" => Tongue { line: &["--"], words: "and break case class data deriving do else elseif end false for function goto if import in instance let local module newtype nil not of or repeat return then true type until where while", ..PLAIN },
        "lisp" | "clojure" | "clj" | "el" | "scm" | "scheme" => Tongue { line: &[";"], quotes: b"\"", words: "def defn defun defmacro define lambda let let* if cond do fn loop recur ns require nil true false setq when unless", ..PLAIN },
        "latex" | "tex" | "matlab" | "erlang" | "erl" => Tongue { line: &["%"], quotes: b"", words: "begin end documentclass usepackage section subsection chapter title author item label ref cite function if else for while return", ..PLAIN },
        "batch" | "dosbatch" | "bat" | "cmd" => Tongue { line: &["rem ", "REM ", "::"], any_case: true, words: "call cd copy del echo else exit for goto if in not pause set setlocal endlocal start", ..PLAIN },
        "powershell" | "ps1" | "psm1" => Tongue { block: Some(("<#", "#>")), any_case: true, words: "begin break catch class continue do else elseif end exit finally for foreach function if in param process return switch throw trap try until using while", ..HASH },
        _ => return None,
    })
}
/// Short names of the languages that come with a longer one.
fn plain_name(lang: &str) -> String {
    lang.to_lowercase().trim_start_matches("x-").trim_end_matches("-source").into()
}

/// Which bytes of `text` have which colour, in order and without overlaps. They begin and end between letters.
pub fn colours(text: &str, lang: &str, stop: &dyn Fn() -> bool) -> Vec<(usize, usize, Ink)> {
    let lang = plain_name(lang);
    match lang.as_str() {
        "html" | "htm" | "xml" | "svg" | "xhtml" | "vue" | "svelte" | "plist" | "ui" | "rss" | "xsl" | "xsd" => tags(text, stop),
        "markdown" | "md" => headings(text),
        "diff" | "patch" => by_line(text, |l| match l.as_bytes().first() {
            Some(b'+') => Some(Ink::Text),
            Some(b'-') => Some(Ink::Word),
            Some(b'@') => Some(Ink::Name),
            _ => None,
        }),
        _ => tongue(&lang).map_or(vec![], |t| words(text, &t, stop)),
    }
}
fn by_line(text: &str, ink: impl Fn(&str) -> Option<Ink>) -> Vec<(usize, usize, Ink)> {
    let (mut at, mut all) = (0, vec![]);
    for l in text.split_inclusive('\n') {
        if let Some(i) = ink(l) {
            all.push((at, at + l.trim_end().len(), i));
        }
        at += l.len();
    }
    all
}
fn headings(text: &str) -> Vec<(usize, usize, Ink)> {
    let fence = std::cell::Cell::new(false);
    by_line(text, |l| {
        let t = l.trim_start();
        if t.starts_with("```") || t.starts_with("~~~") {
            fence.set(!fence.get());
            return Some(Ink::Comment);
        }
        if fence.get() {
            return Some(Ink::Text);
        }
        if t.starts_with('#') {
            Some(Ink::Name)
        } else {
            t.starts_with('>').then_some(Ink::Comment)
        }
    })
}
fn tags(text: &str, stop: &dyn Fn() -> bool) -> Vec<(usize, usize, Ink)> {
    let (b, mut i, mut all) = (text.as_bytes(), 0, vec![]);
    while let Some(n) = find(b, i, b"<") {
        if stop() {
            break;
        }
        if b[n..].starts_with(b"<!--") {
            i = find(b, n, b"-->").map_or(b.len(), |e| e + 3);
            all.push((n, i, Ink::Comment));
            continue;
        }
        // `<`, the name, then names and texts up to `>`.
        let mut at = n + 1;
        while at < b.len() && !b[at].is_ascii_whitespace() && b[at] != b'>' && b[at] != b'<' {
            at += 1;
        }
        all.push((n, at, Ink::Word));
        while at < b.len() && b[at] != b'>' && b[at] != b'<' {
            match b[at] {
                q @ (b'"' | b'\'') => {
                    let end = find(b, at + 1, &[q]).map_or(b.len(), |e| e + 1);
                    all.push((at, end, Ink::Text));
                    at = end;
                }
                c if c.is_ascii_alphabetic() => {
                    let from = at;
                    while at < b.len() && (b[at].is_ascii_alphanumeric() || matches!(b[at], b'-' | b':' | b'_')) {
                        at += 1;
                    }
                    all.push((from, at, Ink::Name));
                }
                _ => at += 1,
            }
        }
        if b.get(at) == Some(&b'>') {
            all.push((at, at + 1, Ink::Word));
            at += 1;
        }
        i = at;
    }
    all
}
fn find(b: &[u8], from: usize, what: &[u8]) -> Option<usize> {
    b.get(from..)?.windows(what.len()).position(|w| w == what).map(|i| from + i)
}
fn words(text: &str, t: &Tongue, stop: &dyn Fn() -> bool) -> Vec<(usize, usize, Ink)> {
    let known: std::collections::HashSet<&str> = t.words.split(' ').filter(|w| !w.is_empty()).collect();
    let b = text.as_bytes();
    let (mut i, mut all, mut fresh, mut turn) = (0, vec![], true, 0u32);
    let part = |c: u8| c.is_ascii_alphanumeric() || c == b'_' || c >= 128;
    'next: while i < b.len() {
        turn = turn.wrapping_add(1);
        if turn.is_multiple_of(4096) && stop() {
            break;
        }
        let (c, rest) = (b[i], &b[i..]);
        if c == b'\n' {
            fresh = true;
            i += 1;
            continue;
        }
        if c.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        for l in t.line {
            // `a#b` is no comment, nor is the `//` of an address.
            if rest.starts_with(l.as_bytes()) && (i == 0 || !matches!(b[i - 1], b':' | b'$' | b'\\') && (*l != "#" || !part(b[i - 1]))) {
                let end = find(b, i, b"\n").unwrap_or(b.len());
                all.push((i, end, Ink::Comment));
                i = end;
                continue 'next;
            }
        }
        if let Some((from, to)) = t.block.filter(|k| rest.starts_with(k.0.as_bytes())) {
            let end = find(b, i + from.len(), to.as_bytes()).map_or(b.len(), |e| e + to.len());
            all.push((i, end, Ink::Comment));
            i = end;
            continue;
        }
        for l in t.long {
            if rest.starts_with(l.as_bytes()) {
                let end = find(b, i + l.len(), l.as_bytes()).map_or(b.len(), |e| e + l.len());
                all.push((i, end, Ink::Text));
                i = end;
                continue 'next;
            }
        }
        if t.quotes.contains(&c) {
            let mut at = i + 1;
            while at < b.len() && b[at] != c && b[at] != b'\n' {
                at += if b[at] == b'\\' { 2 } else { 1 };
            }
            let closed = b.get(at) == Some(&c);
            at = (at + usize::from(closed)).min(b.len());
            // What comes after a backslash can be a letter of several bytes.
            while !text.is_char_boundary(at) {
                at += 1;
            }
            // A single one without an end is an apostrophe.
            if closed || c == b'"' {
                let name = t.names && b[at..].iter().find(|c| !c.is_ascii_whitespace()) == Some(&b':');
                all.push((i, at, if name { Ink::Name } else { Ink::Text }));
                i = at;
            } else {
                i += 1;
            }
            fresh = false;
            continue;
        }
        if c.is_ascii_digit() {
            let from = i;
            while i < b.len() && (b[i].is_ascii_alphanumeric() || matches!(b[i], b'.' | b'_')) {
                i += 1;
            }
            all.push((from, i, Ink::Number));
        } else if part(c) {
            let from = i;
            while i < b.len() && (part(b[i]) || t.names && matches!(b[i], b'-' | b'.')) {
                i += 1;
            }
            let w = &text[from..i];
            let after = b[i..].iter().find(|c| !matches!(c, b' ' | b'\t'));
            if t.names && fresh && matches!(after, Some(b':' | b'=')) {
                all.push((from, i, Ink::Name));
            } else if known.contains(w) || t.any_case && known.contains(w.to_lowercase().as_str()) {
                all.push((from, i, Ink::Word));
            }
        } else {
            // `- name:` in a list, and `[part]` as a whole.
            if t.names && fresh && c == b'[' {
                let end = find(b, i, b"\n").unwrap_or(b.len());
                if b[i..end].trim_ascii_end().ends_with(b"]") && !t.line.contains(&"//") {
                    all.push((i, end, Ink::Word));
                    i = end;
                    continue;
                }
            }
            i += 1;
            fresh &= matches!(c, b'-' | b'{' | b',');
            continue;
        }
        fresh = false;
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seen<'a>(text: &'a str, lang: &str) -> Vec<(&'a str, Ink)> {
        colours(text, lang, &|| false).into_iter().map(|(a, b, i)| (&text[a..b], i)).collect()
    }
    #[test]
    fn code() {
        assert_eq!(seen("let x = 0x1F; // on \"it\"\n", "rust"), [("let", Ink::Word), ("0x1F", Ink::Number), ("// on \"it\"", Ink::Comment)]);
        assert_eq!(seen("fn a<'b>() { \"a\\\"b\" }", "rs"), [("fn", Ink::Word), ("\"a\\\"b\"", Ink::Text)]);
        assert_eq!(seen("x = '''a\nb''' # c", "python"), [("'''a\nb'''", Ink::Text), ("# c", Ink::Comment)]);
        assert_eq!(seen("u = \"http://a\" /* b\n */", "js"), [("\"http://a\"", Ink::Text), ("/* b\n */", Ink::Comment)]);
        assert_eq!(seen("Select 1 -- a", "sql"), [("Select", Ink::Word), ("1", Ink::Number), ("-- a", Ink::Comment)]);
    }
    #[test]
    fn settings() {
        assert_eq!(seen("[a]\nkey-b = true # c", "toml"), [("[a]", Ink::Word), ("key-b", Ink::Name), ("true", Ink::Word), ("# c", Ink::Comment)]);
        assert_eq!(seen("{\"a\": \"b\", \"c\":1}", "json"), [("\"a\"", Ink::Name), ("\"b\"", Ink::Text), ("\"c\"", Ink::Name), ("1", Ink::Number)]);
        assert_eq!(seen("- a: 2\n", "yaml"), [("a", Ink::Name), ("2", Ink::Number)]);
    }
    #[test]
    fn pages_and_notes() {
        assert_eq!(
            seen("<a b=\"c\">d</a><!--e-->", "html"),
            [("<a", Ink::Word), ("b", Ink::Name), ("\"c\"", Ink::Text), (">", Ink::Word), ("</a", Ink::Word), (">", Ink::Word), ("<!--e-->", Ink::Comment)]
        );
        assert_eq!(seen("# A\nb\n```\nc\n```\n", "markdown"), [("# A", Ink::Name), ("```", Ink::Comment), ("c", Ink::Text), ("```", Ink::Comment)]);
    }
    #[test]
    fn whatever_it_is_it_comes_to_an_end_between_letters() {
        let odd = ["\"", "\"\\", "\"\\é", "'é\\", "/*", "<", "<a", "<a b='", "0é", "é#é", "`", "[", "\"\"\"", "//", "<!--", "$#", "\u{2028}\"ñ\\ñ"];
        for lang in ["rust", "python", "js", "json", "toml", "html", "markdown", "sql", "php", "css", "diff", "lisp", "nothing"] {
            for t in odd {
                let mut end = 0;
                for (a, b, _) in colours(t, lang, &|| false) {
                    assert!(a >= end && b > a && t.is_char_boundary(a) && t.is_char_boundary(b), "{lang} {t:?}");
                    end = b;
                }
            }
        }
    }
}
