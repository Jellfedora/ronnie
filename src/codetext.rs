//! What Ronnie's text editors know of text files, whatever draws them: the languages and their
//! colors (a simple scanner), the bytes of a file read and written back (UTF-8, CRLF, BOM), the
//! indentation, the search.

use std::ops::Range;
use std::path::Path;

/// A file of this computer, for an editor: its bytes and when it was last modified (refused past the
/// size an editor takes).
pub fn read_local(path: &Path, t: &crate::i18n::Strings) -> Result<(Vec<u8>, Option<i64>), String> {
    let meta = std::fs::metadata(path).map_err(|e| format!("{} : {e}", path.display()))?;
    if meta.len() > crate::sftp::MAX_EDIT {
        return Err(t.editor_too_big.to_owned());
    }
    let data = std::fs::read(path).map_err(|e| format!("{} : {e}", path.display()))?;
    Ok((data, local_mtime(path)))
}

/// When a file of this computer was last modified (seconds).
pub fn local_mtime(path: &Path) -> Option<i64> {
    let modified = std::fs::metadata(path).ok()?.modified().ok()?;
    Some(modified.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs() as i64)
}

/// Saves `data` to `path`, unless the file changed since `mtime` (then Err(None): a conflict, unless
/// `force`). Written in place: the file keeps its permissions. Ok: the new modification time.
pub fn save_local(path: &Path, data: &[u8], mtime: Option<i64>, force: bool) -> Result<Option<i64>, Option<String>> {
    if !force && local_mtime(path) != mtime {
        return Err(None);
    }
    std::fs::write(path, data).map(|_| local_mtime(path)).map_err(|e| Some(format!("{} : {e}", path.display())))
}

/// The text written back as it was read: the BOM and the line endings.
pub fn encode(text: &str, crlf: bool, bom: bool) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len() + 3);
    if bom {
        out.extend_from_slice(b"\xEF\xBB\xBF");
    }
    if crlf {
        out.extend_from_slice(text.replace('\n', "\r\n").as_bytes());
    } else {
        out.extend_from_slice(text.as_bytes());
    }
    out
}

/// Text from the file's bytes: UTF-8 (a BOM is kept aside), line endings made "\n". Returns whether they
/// were "\r\n", and whether there was a BOM.
pub fn decode(bytes: &[u8], t: &crate::i18n::Strings) -> Result<(String, bool, bool), String> {
    let (bom, bytes) = match bytes.strip_prefix(b"\xEF\xBB\xBF") {
        Some(rest) => (true, rest),
        None => (false, bytes),
    };
    let text = std::str::from_utf8(bytes).map_err(|_| t.editor_not_text.to_owned())?;
    if text.contains('\0') {
        return Err(t.editor_not_text.to_owned());
    }
    let crlf = text.contains("\r\n");
    Ok((if crlf { text.replace("\r\n", "\n") } else { text.to_owned() }, crlf, bom))
}

/// The file's indentation: tabs, or 2 or 4 spaces (the language's habit when nothing is indented).
pub fn detect_indent(text: &str, lang: &Syntax) -> String {
    let (mut tabs, mut two, mut four) = (0, 0, 0);
    for line in text.lines().take(2000) {
        if line.starts_with('\t') {
            tabs += 1;
        } else {
            let n = line.len() - line.trim_start_matches(' ').len();
            if n > 0 && !line.trim().is_empty() {
                if n % 4 == 0 { four += 1 } else if n % 2 == 0 { two += 1 }
            }
        }
    }
    if tabs > two + four {
        "\t".into()
    } else if two > 0 || (four == 0 && lang.two_spaces) {
        "  ".into()
    } else {
        "    ".into()
    }
}

/// All the places `query` is in `text`: (char start, char end, byte start, byte end).
pub fn find_all(text: &str, query: &str, case: bool) -> Vec<(usize, usize, usize, usize)> {
    if query.is_empty() {
        return Vec::new();
    }
    // One char for one char, so that positions stay right (the rare letters whose lower case is longer
    // keep their first char).
    let fold = |c: char| if case { c } else { c.to_lowercase().next().unwrap_or(c) };
    let q: Vec<char> = query.chars().map(fold).collect();
    let chars: Vec<(usize, char)> = text.char_indices().map(|(i, c)| (i, fold(c))).collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i + q.len() <= chars.len() {
        if chars[i..i + q.len()].iter().zip(&q).all(|((_, c), q)| c == q) {
            let end_byte = chars.get(i + q.len()).map_or(text.len(), |(b, _)| *b);
            out.push((i, i + q.len(), chars[i].0, end_byte));
            i += q.len();
            if out.len() >= 100_000 {
                break;
            }
        } else {
            i += 1;
        }
    }
    out
}


// Syntax colors.

/// What the colors know of a language.
pub struct Syntax {
    pub name: &'static str,
    pub line_comment: Option<&'static str>,
    pub block_comment: Option<(&'static str, &'static str)>,
    pub keywords: &'static [&'static str],
    /// Keys before ":" or "=" at the start of lines, [sections] (config files).
    pub keys: bool,
    /// <tags> (HTML, XML).
    pub markup: bool,
    /// Indented with 2 spaces by habit.
    pub two_spaces: bool,
}

const C_LIKE: &[&str] = &[
    "if", "else", "for", "while", "do", "switch", "case", "default", "break", "continue", "return", "function", "fn", "let", "const", "var", "mut", "static",
    "struct", "enum", "impl", "trait", "class", "interface", "extends", "implements", "new", "delete", "this", "self", "Self", "super", "public", "private",
    "protected", "import", "export", "from", "use", "mod", "pub", "package", "namespace", "try", "catch", "finally", "throw", "throws", "async", "await",
    "match", "where", "type", "typeof", "instanceof", "in", "of", "as", "true", "false", "null", "nil", "None", "undefined", "void", "int", "char", "float",
    "double", "long", "bool", "boolean", "string", "unsigned", "signed", "go", "func", "defer", "chan", "select", "yield", "loop", "echo", "require",
    "include", "foreach", "elseif", "endif", "unsafe", "dyn", "ref", "move", "crate", "extern", "sizeof", "typedef", "struct", "virtual", "override",
];
const PYTHON: &[&str] = &[
    "def", "class", "if", "elif", "else", "for", "while", "in", "not", "and", "or", "is", "return", "import", "from", "as", "with", "try", "except",
    "finally", "raise", "pass", "break", "continue", "lambda", "yield", "global", "nonlocal", "True", "False", "None", "async", "await", "self", "assert", "del",
];
const SHELL: &[&str] = &[
    "if", "then", "else", "elif", "fi", "for", "while", "until", "do", "done", "case", "esac", "in", "function", "return", "local", "export", "readonly",
    "echo", "exit", "source", "alias", "unset", "set", "shift", "true", "false", "sudo", "cd",
];
const SQL: &[&str] = &[
    "select", "from", "where", "insert", "into", "values", "update", "set", "delete", "create", "table", "drop", "alter", "add", "index", "join", "left",
    "right", "inner", "outer", "on", "and", "or", "not", "null", "is", "as", "order", "by", "group", "having", "limit", "offset", "primary", "key", "foreign",
    "references", "default", "unique", "distinct", "union", "all", "exists", "in", "like", "between", "case", "when", "then", "else", "end", "SELECT",
    "FROM", "WHERE", "INSERT", "INTO", "VALUES", "UPDATE", "SET", "DELETE", "CREATE", "TABLE", "DROP", "ALTER", "ADD", "INDEX", "JOIN", "LEFT", "RIGHT",
    "INNER", "OUTER", "ON", "AND", "OR", "NOT", "NULL", "IS", "AS", "ORDER", "BY", "GROUP", "HAVING", "LIMIT", "OFFSET", "PRIMARY", "KEY", "FOREIGN",
    "REFERENCES", "DEFAULT", "UNIQUE", "DISTINCT", "UNION", "ALL", "EXISTS", "IN", "LIKE", "BETWEEN", "CASE", "WHEN", "THEN", "ELSE", "END",
    "show", "databases", "tables", "columns", "database", "truncate", "rename", "to", "grant", "revoke", "privileges", "user", "identified", "use", "desc", "asc", "describe", "explain", "if", "replace", "ignore", "duplicate", "auto_increment", "engine", "charset", "character", "collate", "modify", "change", "column", "constraint", "cascade", "restrict", "view", "procedure", "function", "trigger", "begin", "commit", "rollback", "transaction", "with", "recursive", "over", "partition", "regexp", "true", "false", "count", "sum", "avg", "min", "max", "concat", "now", "coalesce", "ifnull", "cast", "convert", "int", "integer", "bigint", "smallint", "tinyint", "varchar", "char", "text", "longtext", "mediumtext", "blob", "date", "datetime", "timestamp", "time", "decimal", "float", "double", "boolean", "json", "enum", "unsigned", "current_timestamp", "cross", "natural", "using", "full", "straight_join", "for", "lock", "share", "mode",
    "SHOW", "DATABASES", "TABLES", "COLUMNS", "DATABASE", "TRUNCATE", "RENAME", "TO", "GRANT", "REVOKE", "PRIVILEGES", "USER", "IDENTIFIED", "USE", "DESC", "ASC", "DESCRIBE", "EXPLAIN", "IF", "REPLACE", "IGNORE", "DUPLICATE", "AUTO_INCREMENT", "ENGINE", "CHARSET", "CHARACTER", "COLLATE", "MODIFY", "CHANGE", "COLUMN", "CONSTRAINT", "CASCADE", "RESTRICT", "VIEW", "PROCEDURE", "FUNCTION", "TRIGGER", "BEGIN", "COMMIT", "ROLLBACK", "TRANSACTION", "WITH", "RECURSIVE", "OVER", "PARTITION", "REGEXP", "TRUE", "FALSE", "COUNT", "SUM", "AVG", "MIN", "MAX", "CONCAT", "NOW", "COALESCE", "IFNULL", "CAST", "CONVERT", "INT", "INTEGER", "BIGINT", "SMALLINT", "TINYINT", "VARCHAR", "CHAR", "TEXT", "LONGTEXT", "MEDIUMTEXT", "BLOB", "DATE", "DATETIME", "TIMESTAMP", "TIME", "DECIMAL", "FLOAT", "DOUBLE", "BOOLEAN", "JSON", "ENUM", "UNSIGNED", "CURRENT_TIMESTAMP", "CROSS", "NATURAL", "USING", "FULL", "STRAIGHT_JOIN", "FOR", "LOCK", "SHARE", "MODE",
];
const NGINX: &[&str] = &["server", "location", "listen", "server_name", "root", "index", "return", "proxy_pass", "include", "upstream", "http", "events", "if", "rewrite", "try_files"];
const DOCKER: &[&str] = &["FROM", "RUN", "CMD", "COPY", "ADD", "ENV", "ARG", "EXPOSE", "WORKDIR", "ENTRYPOINT", "VOLUME", "USER", "LABEL", "AS", "HEALTHCHECK", "SHELL"];

const fn lang(name: &'static str, line_comment: Option<&'static str>, block_comment: Option<(&'static str, &'static str)>, keywords: &'static [&'static str]) -> Syntax {
    Syntax { name, line_comment, block_comment, keywords, keys: false, markup: false, two_spaces: false }
}

static PLAIN: Syntax = lang("", None, None, &[]);
static RUST: Syntax = lang("Rust", Some("//"), Some(("/*", "*/")), C_LIKE);
static JS: Syntax = Syntax { two_spaces: true, ..lang("JavaScript", Some("//"), Some(("/*", "*/")), C_LIKE) };
static TS: Syntax = Syntax { two_spaces: true, ..lang("TypeScript", Some("//"), Some(("/*", "*/")), C_LIKE) };
static C: Syntax = lang("C / C++", Some("//"), Some(("/*", "*/")), C_LIKE);
static JAVA: Syntax = lang("Java", Some("//"), Some(("/*", "*/")), C_LIKE);
static GO: Syntax = lang("Go", Some("//"), Some(("/*", "*/")), C_LIKE);
static PHP: Syntax = lang("PHP", Some("//"), Some(("/*", "*/")), C_LIKE);
static CSS: Syntax = Syntax { two_spaces: true, ..lang("CSS", None, Some(("/*", "*/")), &["important", "media", "import"]) };
static SCSS: Syntax = Syntax { two_spaces: true, ..lang("SCSS", Some("//"), Some(("/*", "*/")), &["import", "mixin", "include", "extend", "media", "if", "else", "each"]) };
static PY: Syntax = lang("Python", Some("#"), None, PYTHON);
static SH: Syntax = lang("Shell", Some("#"), None, SHELL);
static SQLL: Syntax = lang("SQL", Some("--"), Some(("/*", "*/")), SQL);
static JSON: Syntax = Syntax { keys: true, two_spaces: true, ..lang("JSON", None, None, &["true", "false", "null"]) };
static YAML: Syntax = Syntax { keys: true, two_spaces: true, ..lang("YAML", Some("#"), None, &["true", "false", "null", "yes", "no", "on", "off"]) };
static TOML: Syntax = Syntax { keys: true, ..lang("TOML", Some("#"), None, &["true", "false"]) };
static INI: Syntax = Syntax { keys: true, ..lang("INI", Some(";"), None, &["true", "false", "on", "off", "yes", "no"]) };
static CONF: Syntax = Syntax { keys: true, ..lang("Config", Some("#"), None, &["true", "false", "on", "off", "yes", "no"]) };
static ENV: Syntax = Syntax { keys: true, ..lang(".env", Some("#"), None, &["export"]) };
static NGX: Syntax = lang("Nginx", Some("#"), None, NGINX);
static DOCKERFILE: Syntax = lang("Dockerfile", Some("#"), None, DOCKER);
static MAKE: Syntax = lang("Makefile", Some("#"), None, SHELL);
static HTML: Syntax = Syntax { markup: true, two_spaces: true, ..lang("HTML", None, Some(("<!--", "-->")), &[]) };
static XML: Syntax = Syntax { markup: true, two_spaces: true, ..lang("XML", None, Some(("<!--", "-->")), &[]) };
static VUE: Syntax = Syntax { markup: true, two_spaces: true, ..lang("Vue", Some("//"), Some(("<!--", "-->")), C_LIKE) };
static MD: Syntax = lang("Markdown", None, Some(("<!--", "-->")), &[]);

impl Syntax {
    /// From the file name (its extension, or well-known names).
    pub fn detect(name: &str) -> &'static Syntax {
        let lower = name.to_lowercase();
        match lower.as_str() {
            "dockerfile" | "containerfile" => return &DOCKERFILE,
            "makefile" | "gnumakefile" => return &MAKE,
            ".bashrc" | ".zshrc" | ".profile" | ".bash_profile" | ".bash_aliases" | ".zprofile" | ".zshenv" => return &SH,
            ".env" => return &ENV,
            "nginx.conf" => return &NGX,
            _ => {}
        }
        if lower.starts_with(".env.") {
            return &ENV;
        }
        let ext = lower.rsplit_once('.').map_or("", |(_, e)| e);
        match ext {
            "rs" => &RUST,
            "js" | "mjs" | "cjs" | "jsx" => &JS,
            "ts" | "tsx" | "mts" => &TS,
            "c" | "h" | "cpp" | "cc" | "hpp" | "cs" => &C,
            "java" | "kt" | "kts" | "scala" | "groovy" | "gradle" | "swift" | "dart" => &JAVA,
            "go" => &GO,
            "php" => &PHP,
            "css" => &CSS,
            "scss" | "sass" | "less" => &SCSS,
            "py" | "pyw" => &PY,
            "sh" | "bash" | "zsh" | "fish" | "ksh" => &SH,
            "sql" => &SQLL,
            "json" | "jsonc" | "json5" => &JSON,
            "yml" | "yaml" | "neon" => &YAML,
            "toml" | "lock" => &TOML,
            "ini" | "cfg" | "properties" => &INI,
            "conf" | "cnf" | "service" | "timer" | "socket" | "htaccess" => {
                if lower.contains("nginx") || lower.ends_with(".vhost.conf") { &NGX } else { &CONF }
            }
            "env" => &ENV,
            "html" | "htm" | "twig" | "blade" | "hbs" | "ejs" => &HTML,
            "xml" | "svg" | "plist" | "xsd" | "xsl" | "csproj" => &XML,
            "vue" | "svelte" => &VUE,
            "md" | "markdown" => &MD,
            _ => &PLAIN,
        }
    }
}


#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Text,
    Comment,
    Str,
    Number,
    Keyword,
    Key,
    Tag,
}


/// The text cut into pieces of a kind (to color). A simple scanner for every language: comments, strings, numbers,
/// keywords, config keys, markup tags — good enough to read a file, never slow.
pub fn spans(text: &str, lang: &Syntax) -> Vec<(Range<usize>, Kind)> {
    let mut job: Vec<(Range<usize>, Kind)> = Vec::new();
    let push = |job: &mut Vec<(Range<usize>, Kind)>, range: Range<usize>, kind: Kind| {
        if range.is_empty() {
            return;
        }
        // Consecutive pieces of the same kind are one.
        if let Some(last) = job.last_mut() {
            if last.0.end == range.start && last.1 == kind {
                last.0.end = range.end;
                return;
            }
        }
        job.push((range, kind));
    };
    // Plain text, or too big to color quickly: one piece.
    if std::ptr::eq(lang, &PLAIN) || text.len() > 2 * 1024 * 1024 {
        push(&mut job, 0..text.len(), Kind::Text);
        return job;
    }
    let bytes = text.as_bytes();
    let mut i = 0;
    let mut line_start = true;
    let mut in_tag = false;
    while i < bytes.len() {
        let rest = &text[i..];
        let c = bytes[i];
        if c == b'\n' {
            push(&mut job, i..i + 1, Kind::Text);
            i += 1;
            line_start = true;
            in_tag = false;
            continue;
        }
        if let Some((open, close)) = lang.block_comment {
            if let Some(inner) = rest.strip_prefix(open) {
                let end = inner.find(close).map_or(text.len(), |e| i + open.len() + e + close.len());
                push(&mut job, i..end, Kind::Comment);
                line_start = false;
                i = end;
                continue;
            }
        }
        if let Some(mark) = lang.line_comment {
            // "#" starts a comment at a word boundary only (not in "a#b", nor "#!" config values...).
            let boundary = mark != "#" || i == 0 || bytes[i - 1].is_ascii_whitespace();
            if boundary && rest.starts_with(mark) && !(mark == "//" && i > 0 && bytes[i - 1] == b':') {
                let end = rest.find('\n').map_or(text.len(), |e| i + e);
                push(&mut job, i..end, Kind::Comment);
                i = end;
                continue;
            }
        }
        if lang.markup && !in_tag && c == b'<' {
            let len = rest[1..].find(|ch: char| ch.is_whitespace() || ch == '>').map_or(rest.len(), |e| e + 1);
            push(&mut job, i..i + len, Kind::Tag);
            i += len;
            in_tag = true;
            line_start = false;
            continue;
        }
        if lang.markup && in_tag && (rest.starts_with("/>") || c == b'>') {
            let len = if c == b'>' { 1 } else { 2 };
            push(&mut job, i..i + len, Kind::Tag);
            i += len;
            in_tag = false;
            continue;
        }
        let quote = matches!(c, b'"' | b'\'' | b'`') && (lang.markup == in_tag || !lang.markup);
        // An apostrophe inside a word ("don't") in text-like files isn't a string.
        let word_apostrophe = c == b'\'' && i > 0 && bytes[i - 1].is_ascii_alphanumeric() && (lang.keys || std::ptr::eq(lang, &MD));
        if quote && !word_apostrophe && !std::ptr::eq(lang, &MD) {
            let mut j = i + 1;
            while j < bytes.len() && bytes[j] != c && !(bytes[j] == b'\n' && c != b'`') {
                j += if bytes[j] == b'\\' && j + 1 < bytes.len() && bytes[j + 1] != b'\n' { 2 } else { 1 };
            }
            let end = (j + 1).min(bytes.len());
            let end = if end <= bytes.len() && text.is_char_boundary(end) { end } else { j.min(bytes.len()) };
            // JSON keys: a string followed by ":".
            let is_key = lang.keys && text[end..].trim_start_matches([' ', '\t']).starts_with(':');
            push(&mut job, i..end, if is_key { Kind::Key } else { Kind::Str });
            i = end;
            line_start = false;
            continue;
        }
        if lang.keys && line_start {
            let lead = rest.len() - rest.trim_start_matches([' ', '\t', '-']).len();
            let body = &rest[lead..];
            if body.starts_with('[') {
                let end = body.find('\n').unwrap_or(body.len());
                push(&mut job, i..i + lead, Kind::Text);
                push(&mut job, i + lead..i + lead + end, Kind::Keyword);
                i += lead + end;
                line_start = false;
                continue;
            }
            let key_len = body.find(|ch: char| !(ch.is_alphanumeric() || matches!(ch, '_' | '-' | '.' | '/' | '$'))).unwrap_or(body.len());
            let after = body[key_len..].trim_start_matches([' ', '\t']);
            if key_len > 0 && (after.starts_with(':') || after.starts_with('=')) {
                push(&mut job, i..i + lead, Kind::Text);
                push(&mut job, i + lead..i + lead + key_len, Kind::Key);
                i += lead + key_len;
                line_start = false;
                continue;
            }
        }
        if c.is_ascii_digit() && (i == 0 || !(bytes[i - 1].is_ascii_alphanumeric() || bytes[i - 1] == b'_')) {
            let len = rest.find(|ch: char| !(ch.is_ascii_alphanumeric() || ch == '.' || ch == '_')).unwrap_or(rest.len());
            push(&mut job, i..i + len, Kind::Number);
            i += len;
            line_start = false;
            continue;
        }
        if c.is_ascii_alphabetic() || c == b'_' || c == b'$' || c == b'@' {
            let len = rest[1..].find(|ch: char| !(ch.is_ascii_alphanumeric() || ch == '_')).map_or(rest.len(), |e| e + 1);
            let word = &rest[..len];
            let kind = if lang.markup && in_tag {
                Kind::Key
            } else if lang.keywords.contains(&word) || (c == b'$' && std::ptr::eq(lang, &SH)) {
                Kind::Keyword
            } else {
                Kind::Text
            };
            push(&mut job, i..i + len, kind);
            i += len;
            line_start = false;
            continue;
        }
        let len = rest.chars().next().map_or(1, char::len_utf8);
        push(&mut job, i..i + len, Kind::Text);
        if !c.is_ascii_whitespace() {
            line_start = false;
        }
        i += len;
    }
    job
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_matches_with_positions() {
        let found = find_all("Été, été, ÉTÉ", "été", false);
        assert_eq!(found.len(), 3);
        assert_eq!((found[1].0, found[1].1), (5, 8));
        assert_eq!(&"Été, été, ÉTÉ"[found[1].2..found[1].3], "été");
        assert_eq!(find_all("Été, été", "été", true).len(), 1);
    }

    #[test]
    fn keeps_line_endings_and_bom() {
        let t = crate::i18n::Lang::En.strings();
        let (text, crlf, bom) = decode(b"\xEF\xBB\xBFa\r\nb\r\n", t).unwrap();
        assert_eq!((text.as_str(), crlf, bom), ("a\nb\n", true, true));
        assert!(decode(b"\x00\x01\xff", t).is_err());
    }

    #[test]
    fn detects_indentation() {
        assert_eq!(detect_indent("a:\n  b: 1\n  c: 2\n", &YAML), "  ");
        assert_eq!(detect_indent("fn a() {\n    b();\n}\n", &RUST), "    ");
        assert_eq!(detect_indent("a {\n\tb;\n\tc;\n}\n", &C), "\t");
    }

    #[test]
    fn spans_cover_the_whole_text() {
        for (name, text) in [("a.rs", "fn main() { let s = \"é\\\"x\"; // hé\n}\n"), ("a.yml", "a: 'b'\n# c\n- d: 1\n"), ("a.html", "<a href=\"x\">é</a><!-- c -->"), ("a.json", "{\"a\": [1, true]}")] {
            let mut at = 0;
            for (r, _) in spans(text, Syntax::detect(name)) {
                assert_eq!(r.start, at, "{name}");
                at = r.end;
            }
            assert_eq!(at, text.len(), "{name}");
        }
    }
}
