//! Un coloreado ligero: comentarios, textos, numeros y palabras clave. No entiende el lenguaje, pero ayuda a leer.

use std::ops::Range;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Tint {
    Comment,
    Text,
    Number,
    Word,
    Head,
}

struct Lang {
    line: &'static [&'static str],
    block: Option<(&'static str, &'static str)>,
    quotes: &'static str,
    words: &'static str,
}

const C_WORDS: &str = "auto bool break case catch char class const continue default delete do double else enum export extends extern false final finally float for from \
func function if implements import in int interface let long namespace new null nullptr of override package private protected public return short signed static struct super \
switch template this throw true try type typedef typeof undefined union unsigned using var virtual void volatile while yield async await";
const RUST: &str = "as async await break const continue crate dyn else enum extern false fn for if impl in let loop match mod move mut pub ref return self Self static struct \
super trait true type unsafe use where while";
const PY: &str = "and as assert async await break class continue def del elif else except False finally for from global if import in is lambda None nonlocal not or pass raise \
return True try while with yield self";
const SH: &str = "case do done elif else esac exit export fi for function if in local return set then until while param foreach begin process end true false";
const SQL: &str = "select from where and or not insert into values update set delete create table alter drop join left right inner outer on group by order having limit as null \
SELECT FROM WHERE AND OR NOT INSERT INTO VALUES UPDATE SET DELETE CREATE TABLE ALTER DROP JOIN LEFT RIGHT INNER OUTER ON GROUP BY ORDER HAVING LIMIT AS NULL";

fn lang(ext: &str) -> Option<Lang> {
    let c = Some(("/*", "*/"));
    Some(match ext {
        "rs" => Lang { line: &["//"], block: c, quotes: "\"", words: RUST },
        "c" | "h" | "cpp" | "hpp" | "cc" | "cs" | "java" | "kt" | "swift" | "go" | "js" | "jsx" | "ts" | "tsx" | "mjs" | "php" | "dart" | "gradle" => Lang { line: &["//"], block: c, quotes: "\"'`", words: C_WORDS },
        "json" => Lang { line: &["//"], block: None, quotes: "\"", words: "true false null" },
        "css" | "scss" | "less" => Lang { line: &[], block: c, quotes: "\"'", words: "" },
        "py" | "pyw" => Lang { line: &["#"], block: None, quotes: "\"'", words: PY },
        "sh" | "bash" | "zsh" | "ps1" | "bat" | "cmd" | "fish" => Lang { line: &["#", "REM ", "rem ", "::"], block: None, quotes: "\"'", words: SH },
        "toml" | "yaml" | "yml" | "ini" | "conf" | "cfg" | "desktop" | "properties" | "env" | "service" => Lang { line: &["#", ";"], block: None, quotes: "\"'", words: "true false null yes no" },
        "sql" => Lang { line: &["--"], block: c, quotes: "'\"", words: SQL },
        "lua" => Lang { line: &["--"], block: Some(("--[[", "]]")), quotes: "\"'", words: "and break do else elseif end false for function if in local nil not or repeat return then true until while" },
        "html" | "htm" | "xml" | "svg" | "vue" => Lang { line: &[], block: Some(("<!--", "-->")), quotes: "\"", words: "" },
        "tex" => Lang { line: &["%"], block: None, quotes: "", words: "" },
        _ => return None,
    })
}

/// Trozos con color, en orden y sin solaparse.
pub fn tint(ext: &str, s: &str) -> Vec<(Range<usize>, Tint)> {
    if matches!(ext, "md" | "markdown") {
        return markdown(s);
    }
    let Some(l) = lang(ext) else { return Vec::new() };
    let words: Vec<&str> = l.words.split_whitespace().collect();
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    let end_of = |from: usize, what: &str| s[from..].find(what).map_or(s.len(), |n| from + n);
    while i < b.len() {
        let Some(c) = s[i..].chars().next() else { break };
        let rest = &s[i..];
        // «http://» no abre un comentario, ni lo hace una almohadilla pegada a una letra.
        let free = i == 0 || !matches!(b[i - 1], b':' | b'\\' | b'$' | b'&') && !b[i - 1].is_ascii_alphanumeric();
        if let Some((_, z)) = l.block.filter(|(a, _)| rest.starts_with(a)) {
            let e = (end_of(i + 2, z) + z.len()).min(s.len());
            out.push((i..e, Tint::Comment));
            i = e;
        } else if free && l.line.iter().any(|a| rest.starts_with(a)) {
            let e = end_of(i, "\n");
            out.push((i..e, Tint::Comment));
            i = e;
        } else if l.quotes.contains(c) {
            let mut e = i + 1;
            while e < b.len() && b[e] != b[i] && (b[e] != b'\n' || c == '`') {
                e += if b[e] == b'\\' { 2 } else { 1 };
            }
            // Una barra final puede dejarlo a mitad de una letra.
            e = (e + 1).min(s.len());
            while !s.is_char_boundary(e) {
                e += 1;
            }
            out.push((i..e, Tint::Text));
            i = e;
        } else if c.is_alphanumeric() || c == '_' {
            let e = s[i..].find(|c: char| !c.is_alphanumeric() && c != '_').map_or(s.len(), |n| i + n);
            if c.is_ascii_digit() {
                out.push((i..e, Tint::Number));
            } else if words.contains(&&s[i..e]) {
                out.push((i..e, Tint::Word));
            }
            i = e;
        } else {
            i += c.len_utf8();
        }
    }
    out
}

fn markdown(s: &str) -> Vec<(Range<usize>, Tint)> {
    let mut out = Vec::new();
    let (mut at, mut code) = (0, false);
    for l in s.split_inclusive('\n') {
        let t = l.trim_start();
        let all = at..at + l.trim_end().len();
        if t.starts_with("```") {
            code = !code;
            out.push((all, Tint::Comment));
        } else if code {
            out.push((all, Tint::Text));
        } else if t.starts_with('#') && t.trim_start_matches('#').starts_with(' ') {
            out.push((all, Tint::Head));
        } else if t.starts_with('>') {
            out.push((all, Tint::Comment));
        } else if let Some(m) = t.split(' ').next().filter(|m| matches!(*m, "-" | "*" | "+") || m.strip_suffix('.').is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))) {
            let from = at + l.len() - t.len();
            out.push((from..from + m.len(), Tint::Word));
        }
        at += l.len();
    }
    out.retain(|(r, _)| !r.is_empty());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn see(ext: &str, s: &str) -> Vec<(String, Tint)> {
        let v = tint(ext, s);
        assert!(v.windows(2).all(|w| w[0].0.end <= w[1].0.start), "solapados");
        v.into_iter().map(|(r, t)| (s[r].to_string(), t)).collect()
    }

    #[test]
    fn codigo() {
        use Tint::*;
        let w = |v: &[(&str, Tint)]| v.iter().map(|(s, t)| (s.to_string(), *t)).collect::<Vec<_>>();
        assert_eq!(see("rs", "let año = 12; // fin\n/* x\n*/ \"a\\\"ñ\""), w(&[("let", Word), ("12", Number), ("// fin", Comment), ("/* x\n*/", Comment), ("\"a\\\"ñ\"", Text)]));
        assert_eq!(see("js", "a = 'http://x' + b"), w(&[("'http://x'", Text)]));
        assert_eq!(see("py", "x = 'sin cerrar\nif y: #no"), w(&[("'sin cerrar\n", Text), ("if", Word), ("#no", Comment)]));
        assert_eq!(see("md", "# Título\n- uno\n12. dos\n```\ncódigo\n```\n#etiqueta"), w(&[("# Título", Head), ("-", Word), ("12.", Word), ("```", Comment), ("código", Text), ("```", Comment)]));
        assert_eq!(see("txt", "if 1"), []);
    }
    #[test]
    fn nada_lo_rompe() {
        // Cortes en medio de todo, con letras de varios bytes.
        let s = "\"\\ñ' `\\€ /* ñ // \" <!-- é ``` # x\\";
        for ext in ["rs", "js", "html", "md", "lua", "sh", "sql"] {
            for i in (0..=s.len()).filter(|i| s.is_char_boundary(*i)) {
                see(ext, &s[i..]);
                see(ext, &s[..i]);
            }
        }
    }
}
