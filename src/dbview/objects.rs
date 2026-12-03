//! Procedures, functions and triggers of a database, without their drawing: the one open in the editor
//! (as a form or as its CREATE statement), written again safely (MySQL: the new version tried under
//! another name first, the old one put back if the server refuses it; SQL Server: ALTER), run with
//! values for their parameters, dropped, and for SQL Server triggers, turned off and on.

use std::ops::Range;
use std::time::Instant;

use super::form::{self, Form};
use super::{Change, DbView, Dialog, Expect, Page, SqlTab};
use crate::db::{self, Dialect, ObjectKind, Request, Routine};
use crate::i18n::Strings;

/// Which objects a page lists.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Group {
    Routines,
    Triggers,
}

/// A procedure, function or trigger open in the editor: as a form, or as its CREATE statement.
pub(crate) struct CodeEdit {
    pub(crate) db: String,
    pub(crate) kind: ObjectKind,
    /// None: a new one, not created yet.
    pub(crate) name: Option<String>,
    /// As the server gave it (empty while read, or when it can't be), and as a form.
    pub(crate) original: String,
    pub(crate) original_form: Option<Form>,
    /// The CREATE statement, edited when `sql_mode`; the form otherwise (None: it can't be one).
    pub(crate) text: String,
    pub(crate) form: Option<Form>,
    pub(crate) sql_mode: bool,
    pub(crate) loading: bool,
    /// Sent to the server, not answered yet.
    pub(crate) saving: bool,
    /// Its first field wants the keyboard (a new one).
    pub(crate) focus: bool,
    /// Bumped when its text or form is replaced from here (the window's fields then follow).
    pub(crate) revision: u64,
}

impl CodeEdit {
    pub(crate) fn existing(db: &str, kind: ObjectKind, name: &str) -> Self {
        Self { db: db.to_owned(), kind, name: Some(name.to_owned()), original: String::new(), original_form: None, text: String::new(), form: None, sql_mode: false, loading: true, saving: false, focus: false, revision: 0 }
    }

    /// A new one, as a form.
    pub(crate) fn new(db: &str, form: Form) -> Self {
        Self { kind: form.kind, name: None, loading: false, form: Some(form), focus: true, ..Self::existing(db, ObjectKind::Procedure, "") }
    }

    /// Its code as the server gave it: as a form when it reads as one.
    pub(crate) fn loaded(&mut self, sql: String, mssql: bool) {
        let clean = self.loading || !self.dirty();
        let parsed = form::parse(&sql, mssql);
        if clean {
            self.text = sql.clone();
            self.form = parsed.clone();
            self.sql_mode = parsed.is_none();
            self.revision += 1;
        }
        self.original = sql;
        self.original_form = parsed;
        self.loading = false;
    }

    /// Saved: what it is now is the server's.
    pub(crate) fn saved(&mut self, dialect: Dialect) {
        self.original = self.sql(dialect);
        self.text = self.original.clone();
        self.original_form = self.form.clone();
        self.saving = false;
    }

    /// The CREATE statement, from the form or as typed.
    pub(crate) fn sql(&self, dialect: Dialect) -> String {
        match &self.form {
            Some(f) if !self.sql_mode => f.sql(dialect),
            _ => self.text.clone(),
        }
    }

    /// Changed since read (a new one: always).
    pub(crate) fn dirty(&self) -> bool {
        if self.loading {
            return false;
        }
        self.name.is_none() || if self.sql_mode || self.form.is_none() { self.text != self.original } else { self.form != self.original_form }
    }

    /// The server didn't give its code.
    pub(crate) fn unreadable(&self) -> bool {
        self.name.is_some() && !self.loading && self.original.is_empty()
    }

    /// What it is as shown (a form may have turned a procedure into a function).
    pub(crate) fn shown_kind(&self) -> ObjectKind {
        self.form.as_ref().filter(|_| !self.sql_mode).map_or(self.kind, |f| f.kind)
    }
}

/// A window of these pages.
pub(crate) enum ObjectDialog {
    /// A routine run: a value (or NULL) for each of its parameters.
    Run { db: String, routine: Box<Routine>, values: Vec<(String, bool)> },
    /// Changes not saved, before opening another one.
    Discard(Box<CodeEdit>),
}

/// What was done in a list or the editor.
pub(crate) enum Act {
    Open(ObjectKind, String),
    New(ObjectKind),
    Run(String),
    Drop(ObjectKind, String),
    /// A SQL Server trigger turned on (true) or off, with its table.
    Enable(String, String, bool),
    Save,
    Revert,
    Duplicate,
    ToSql,
    /// The form (false) or the SQL (true).
    Mode(bool),
}

/// One line of a list.
pub(crate) struct Item {
    pub(crate) kind: ObjectKind,
    pub(crate) name: String,
    pub(crate) sub: String,
    /// A SQL Server trigger turned off, and its table.
    pub(crate) off: bool,
    pub(crate) table: String,
}

/// The start of a CREATE: what it creates, where the words CREATE [OR REPLACE | OR ALTER] are, and
/// its name (the whole of it, and its parts unquoted).
#[derive(Debug, PartialEq)]
pub(crate) struct Head {
    pub kind: ObjectKind,
    pub create: Range<usize>,
    pub name: Range<usize>,
    pub parts: Vec<String>,
}

/// Reads the start of a CREATE PROCEDURE, FUNCTION or TRIGGER (after comments, a DEFINER...).
pub(crate) fn head(sql: &str) -> Option<Head> {
    let b = sql.as_bytes();
    let skip = |i: &mut usize| loop {
        while *i < b.len() && b[*i].is_ascii_whitespace() {
            *i += 1;
        }
        let rest = &sql[*i..];
        if rest.starts_with("--") || rest.starts_with('#') {
            *i = rest.find('\n').map_or(b.len(), |n| *i + n + 1);
        } else if let Some(inside) = rest.strip_prefix("/*") {
            *i = inside.find("*/").map_or(b.len(), |n| *i + n + 4);
        } else {
            break;
        }
    };
    let word = |i: &mut usize| {
        let start = *i;
        while *i < b.len() && (b[*i].is_ascii_alphanumeric() || b[*i] == b'_') {
            *i += 1;
        }
        sql[start..*i].to_ascii_uppercase()
    };
    let mut i = 0;
    skip(&mut i);
    let start = i;
    if word(&mut i) != "CREATE" {
        return None;
    }
    let mut create = start..i;
    let kind = loop {
        skip(&mut i);
        match word(&mut i).as_str() {
            "OR" => {
                skip(&mut i);
                if !matches!(word(&mut i).as_str(), "REPLACE" | "ALTER") {
                    return None;
                }
                create.end = i;
            }
            "DEFINER" => {
                skip(&mut i);
                if b.get(i) != Some(&b'=') {
                    return None;
                }
                i += 1;
                skip(&mut i);
                // `user`@`host`, 'user'@'%', CURRENT_USER...
                let mut quote = None;
                while i < b.len() {
                    match (quote, b[i]) {
                        (Some(q), c) if c == q => quote = None,
                        (Some(_), _) => {}
                        (None, c @ (b'`' | b'\'' | b'"')) => quote = Some(c),
                        (None, c) if c.is_ascii_whitespace() => break,
                        _ => {}
                    }
                    i += 1;
                }
            }
            "SQL" => {
                skip(&mut i);
                word(&mut i);
                skip(&mut i);
                word(&mut i);
            }
            "AGGREGATE" => {}
            "PROCEDURE" | "PROC" => break ObjectKind::Procedure,
            "FUNCTION" => break ObjectKind::Function,
            "TRIGGER" => break ObjectKind::Trigger,
            _ => return None,
        }
    };
    skip(&mut i);
    let back = i;
    if word(&mut i) == "IF" {
        skip(&mut i);
        word(&mut i);
        skip(&mut i);
        word(&mut i);
        skip(&mut i);
    } else {
        i = back;
    }
    let name_start = i;
    let mut parts = Vec::new();
    loop {
        let close = match b.get(i) {
            Some(b'`') => Some('`'),
            Some(b'"') => Some('"'),
            Some(b'[') => Some(']'),
            _ => None,
        };
        match close {
            Some(c) => {
                let end = sql[i + 1..].find(c)? + i + 1;
                parts.push(sql[i + 1..end].to_owned());
                i = end + 1;
            }
            None => {
                let s = i;
                while i < b.len() && (b[i].is_ascii_alphanumeric() || matches!(b[i], b'_' | b'$' | b'#') || b[i] >= 0x80) {
                    i += 1;
                }
                if i == s {
                    return None;
                }
                parts.push(sql[s..i].to_owned());
            }
        }
        if b.get(i) == Some(&b'.') {
            i += 1;
        } else {
            break;
        }
    }
    Some(Head { kind, create, name: name_start..i, parts })
}

/// The text without its `DELIMITER` lines (a command of the mysql client, unknown to the server)
/// and the delimiter they set at its end.
pub(crate) fn without_delimiters(sql: &str) -> String {
    let mut custom: Option<String> = None;
    let mut lines = Vec::new();
    for line in sql.lines() {
        let word = line.trim();
        if word.get(..10).is_some_and(|w| w.eq_ignore_ascii_case("DELIMITER ")) {
            let d = word[10..].trim();
            if d != ";" {
                custom = Some(d.to_owned());
            }
            continue;
        }
        lines.push(line);
    }
    let mut out = lines.join("\n").trim().to_owned();
    if let Some(d) = custom {
        while let Some(s) = out.strip_suffix(d.as_str()) {
            out = s.trim_end().to_owned();
        }
    }
    out.trim_end_matches(';').trim_end().to_owned()
}

/// A routine or trigger's name as listed: MySQL its name alone, SQL Server `schema.name`
/// (`default_schema` when none is written).
pub(crate) fn listed_name(h: &Head, mssql: bool, default_schema: &str) -> String {
    let last = h.parts.last().cloned().unwrap_or_default();
    match (mssql, h.parts.len()) {
        (false, _) => last,
        (true, 1) => format!("{default_schema}.{last}"),
        (true, n) => format!("{}.{last}", h.parts[n - 2]),
    }
}

/// A type of numbers: values given for it aren't quoted.
pub(crate) fn numeric(kind: &str) -> bool {
    let k = kind.trim().to_ascii_lowercase();
    ["int", "tinyint", "smallint", "mediumint", "bigint", "decimal", "numeric", "float", "double", "real", "bit", "money", "smallmoney"].iter().any(|n| k == *n || k.starts_with(&format!("{n}(")) || k.starts_with(&format!("{n} ")))
}

/// A value typed for a parameter, as SQL.
pub(crate) fn value_sql(dialect: Dialect, kind: &str, text: &str, null: bool) -> String {
    if null || (text.trim().is_empty() && numeric(kind)) {
        "NULL".into()
    } else if numeric(kind) && text.trim().parse::<f64>().is_ok() {
        text.trim().to_owned()
    } else {
        dialect.literal(text)
    }
}

/// The SQL that runs `r` with these values (one per parameter, OUT ones' read back after).
pub(crate) fn run_sql(dialect: Dialect, db: &str, r: &Routine, values: &[(String, bool)]) -> String {
    let value = |i: usize| {
        let (text, null) = values.get(i).cloned().unwrap_or_default();
        value_sql(dialect, &r.params[i].kind, &text, null)
    };
    let out = |i: usize| r.params[i].mode.contains("OUT");
    if dialect.mssql() {
        let name = dialect.local_table(&r.name);
        if r.function {
            let args: Vec<String> = (0..r.params.len()).map(value).collect();
            return match r.code.as_str() {
                "IF" | "TF" | "FT" => format!("SELECT * FROM {name}({})", args.join(", ")),
                _ => format!("SELECT {name}({}) AS {}", args.join(", "), dialect.ident("result")),
            };
        }
        let mut lines = Vec::new();
        for (i, p) in r.params.iter().enumerate().filter(|(i, _)| out(*i)) {
            lines.push(format!("DECLARE {} {} = {};", p.name, p.kind, value(i)));
        }
        let args: Vec<String> = r.params.iter().enumerate().map(|(i, p)| if out(i) { format!("{0} = {0} OUTPUT", p.name) } else { format!("{} = {}", p.name, value(i)) }).collect();
        lines.push(format!("EXEC {}{}{};", name, if args.is_empty() { "" } else { " " }, args.join(", ")));
        let outs: Vec<String> = r.params.iter().enumerate().filter(|(i, _)| out(*i)).map(|(_, p)| format!("{} AS {}", p.name, dialect.ident(&p.name))).collect();
        if !outs.is_empty() {
            lines.push(format!("SELECT {};", outs.join(", ")));
        }
        return lines.join("\n");
    }
    let name = dialect.table(db, &r.name);
    if r.function {
        let args: Vec<String> = (0..r.params.len()).map(value).collect();
        return format!("SELECT {name}({}) AS {}", args.join(", "), dialect.ident(&r.name));
    }
    let var = |p: &db::Param| format!("@{}", dialect.ident(&p.name));
    let mut lines = Vec::new();
    for (i, p) in r.params.iter().enumerate().filter(|(i, p)| out(*i) && p.mode.starts_with("IN")) {
        lines.push(format!("SET {} = {};", var(p), value(i)));
    }
    let args: Vec<String> = r.params.iter().enumerate().map(|(i, p)| if out(i) { var(p) } else { value(i) }).collect();
    lines.push(format!("CALL {name}({});", args.join(", ")));
    let outs: Vec<String> = r.params.iter().enumerate().filter(|(i, _)| out(*i)).map(|(_, p)| format!("{} AS {}", var(p), dialect.ident(&p.name))).collect();
    if !outs.is_empty() {
        lines.push(format!("SELECT {};", outs.join(", ")));
    }
    lines.join("\n")
}

/// A routine's parameters as written: `(IN id INT, OUT n INT)`, and what a function returns.
pub(crate) fn signature(r: &Routine) -> String {
    let params: Vec<String> = r.params.iter().map(|p| if r.function || p.mode.is_empty() || p.mode == "IN" { format!("{} {}", p.name, p.kind) } else { format!("{} {} {}", p.mode, p.name, p.kind) }).collect();
    let mut s = format!("({})", params.join(", "));
    if r.function && !r.returns.is_empty() {
        s.push_str(&format!(" → {}", r.returns));
    }
    s
}


impl DbView {
    /// The lines of a page: procedures and functions, or triggers (of the table shown, if any). None
    /// while listed.
    pub(crate) fn object_items(&self, group: Group) -> Option<Vec<Item>> {
        let d = self.db.as_ref()?;
        let table = self.table.as_ref();
        match group {
            Group::Routines => self.routines.get(d).map(|rs| rs.iter().map(|r| Item { kind: if r.function { ObjectKind::Function } else { ObjectKind::Procedure }, name: r.name.clone(), sub: signature(r), off: false, table: String::new() }).collect()),
            Group::Triggers => self.triggers.get(d).map(|ts| {
                ts.iter()
                    .filter(|x| table.is_none_or(|tb| x.table == *tb))
                    .map(|x| {
                        let on = if table.is_some() { String::new() } else { format!("  ·  {}", x.table) };
                        Item { kind: ObjectKind::Trigger, name: x.name.clone(), sub: format!("{} {}{on}", x.timing, x.events), off: !x.enabled, table: x.table.clone() }
                    })
                    .collect()
            }),
        }
    }

    pub(crate) fn reload_objects(&self) {
        if let Some(d) = &self.db {
            self.send(Request::Routines(d.clone()));
            self.send(Request::Triggers(d.clone()));
        }
    }

    /// Whether the code open shows on this page.
    pub(crate) fn code_shown(&self, group: Group) -> bool {
        self.code.as_ref().is_some_and(|c| Some(&c.db) == self.db.as_ref() && (c.kind == ObjectKind::Trigger) == (group == Group::Triggers))
    }

    /// What is said of the one open: a routine's kind, rights, definer, dates; a trigger's event.
    pub(crate) fn code_meta(&self, t: &Strings) -> (Option<Routine>, Option<db::Trigger>, Vec<String>) {
        let Some(c) = &self.code else { return (None, None, Vec::new()) };
        let routine = self.routines.get(&c.db).and_then(|rs| rs.iter().find(|r| Some(&r.name) == c.name.as_ref() && (r.function == (c.kind == ObjectKind::Function)))).cloned();
        let trigger = self.triggers.get(&c.db).and_then(|ts| ts.iter().find(|x| Some(&x.name) == c.name.as_ref() && c.kind == ObjectKind::Trigger)).cloned();
        let mut meta: Vec<String> = Vec::new();
        if let Some(r) = &routine {
            meta.push(if r.function { t.db_function.to_owned() } else { t.db_procedure.to_owned() });
            if r.deterministic {
                meta.push(t.db_deterministic.to_owned());
            }
            for s in [&r.access, &r.security] {
                if !s.is_empty() {
                    meta.push(s.clone());
                }
            }
            if !r.definer.is_empty() {
                meta.push(r.definer.clone());
            }
            if let Some(d) = [&r.modified, &r.created].into_iter().find(|d| !d.is_empty()) {
                meta.push(t.db_modified_on.replace("{d}", d));
            }
            if !r.comment.is_empty() {
                meta.push(format!("“{}”", r.comment));
            }
        }
        if let Some(x) = &trigger {
            meta.push(format!("{} {} ON {}", x.timing, x.events, x.table));
            if !x.enabled {
                meta.push(t.db_trigger_off.to_owned());
            }
            if x.order > 1 {
                meta.push(format!("#{}", x.order));
            }
            if !x.definer.is_empty() {
                meta.push(x.definer.clone());
            }
            if let Some(d) = [&x.modified, &x.created].into_iter().find(|d| !d.is_empty()) {
                meta.push(t.db_modified_on.replace("{d}", d));
            }
        }
        (routine, trigger, meta)
    }

    /// The title of the one open: its name (typed, for a new one), else what it is.
    pub(crate) fn code_title(&self, t: &Strings) -> String {
        let Some(c) = &self.code else { return String::new() };
        let typed = c.form.as_ref().filter(|_| c.name.is_none() && !c.sql_mode).map(|f| f.name.trim().to_owned()).filter(|n| !n.is_empty());
        typed.or_else(|| c.name.clone()).unwrap_or_else(|| match c.shown_kind() {
            ObjectKind::Procedure => t.db_new_procedure.to_owned(),
            ObjectKind::Function => t.db_new_function.to_owned(),
            ObjectKind::Trigger => t.db_new_trigger.to_owned(),
        })
    }

    /// What a list or the editor asked.
    pub(crate) fn object_act(&mut self, act: Act, t: &Strings) {
        let Some(d) = self.db.clone() else { return };
        let open = self.code.as_ref().filter(|c| c.db == d).and_then(|c| c.name.clone().map(|n| (c.kind, n)));
        match act {
            Act::Open(kind, name) => {
                if open.as_ref() != Some(&(kind, name.clone())) {
                    self.switch_code(CodeEdit::existing(&d, kind, &name));
                }
            }
            Act::New(kind) => self.new_object(&d, self.table.clone(), kind),
            Act::Run(name) => self.run_dialog(&d, &name),
            Act::Drop(kind, name) => self.drop_object(&d, kind, &name, t),
            Act::Enable(name, table, on) => {
                let sql = format!("{} TRIGGER {} ON {}", if on { "ENABLE" } else { "DISABLE" }, self.dialect.local_table(&name), self.dialect.local_table(&table));
                self.change(Change { db: Some(d.clone()), ..Change::new(sql, None) });
            }
            Act::Save => self.save_code(t),
            Act::Revert => {
                if let Some(c) = &mut self.code {
                    c.text = c.original.clone();
                    c.form = c.original_form.clone();
                    c.revision += 1;
                }
            }
            Act::Duplicate => {
                let dialect = self.dialect;
                if let Some(c) = &self.code {
                    let copy = |name: &str| format!("{name}_{}", t.db_copy_suffix);
                    let form = c.form.clone().filter(|_| !c.sql_mode).or_else(|| form::parse(&c.text, dialect.mssql()));
                    match form {
                        Some(mut f) => {
                            f.name = copy(&f.name);
                            self.switch_code(CodeEdit::new(&d, f));
                        }
                        None => {
                            let mut text = c.text.clone();
                            if let Some(h) = head(&text) {
                                let mut parts = h.parts.clone();
                                if let Some(last) = parts.last_mut() {
                                    *last = copy(last);
                                }
                                let name = parts.iter().map(|p| dialect.ident(p)).collect::<Vec<_>>().join(".");
                                text.replace_range(h.name.clone(), &name);
                            }
                            let mut next = CodeEdit::new(&d, Form::new(c.kind, dialect.mssql(), "", ""));
                            (next.text, next.form, next.sql_mode) = (text, None, true);
                            self.switch_code(next);
                        }
                    }
                }
            }
            Act::ToSql => {
                if let Some(sql) = self.code.as_ref().map(|c| c.sql(self.dialect)) {
                    self.open_sql_tab(sql, None);
                }
            }
            Act::Mode(sql) => {
                let dialect = self.dialect;
                let mut unreadable = false;
                if let Some(c) = &mut self.code {
                    if sql && !c.sql_mode {
                        // Unchanged: the server's own text.
                        c.text = if c.form == c.original_form && !c.original.is_empty() { c.original.clone() } else { c.sql(dialect) };
                        c.sql_mode = true;
                        c.revision += 1;
                    } else if !sql && c.sql_mode {
                        let text = if dialect.mssql() { c.text.clone() } else { without_delimiters(&c.text) };
                        match form::parse(&text, dialect.mssql()) {
                            Some(f) => {
                                c.form = if c.text == c.original { c.original_form.clone() } else { Some(f) };
                                c.sql_mode = false;
                                c.revision += 1;
                            }
                            None => unreadable = true,
                        }
                    }
                }
                if unreadable {
                    self.notify(format!("⚠  {}", t.db_form_unparsed), true);
                }
            }
        }
    }

    /// A new procedure, function or trigger (on `table`, or the first one), as an empty form.
    pub(crate) fn new_object(&mut self, d: &str, table: Option<String>, kind: ObjectKind) {
        let tables: Vec<String> = self.tables.get(d).map(|ts| ts.iter().filter(|x| !x.view).map(|x| x.name.clone()).collect()).unwrap_or_default();
        let table = if kind == ObjectKind::Trigger { table.or_else(|| tables.first().cloned()).unwrap_or_default() } else { String::new() };
        self.switch_code(CodeEdit::new(d, Form::new(kind, self.dialect.mssql(), "", &table)));
    }

    /// Opens `next` in the editor, once the changes of the one open are given up (asked first).
    pub(crate) fn switch_code(&mut self, next: CodeEdit) {
        if self.code.as_ref().is_some_and(|c| c.dirty() && !c.text.trim().is_empty()) {
            self.object_dialog = Some(ObjectDialog::Discard(Box::new(next)));
        } else {
            self.set_code(next);
        }
    }

    pub(crate) fn set_code(&mut self, next: CodeEdit) {
        if let Some(name) = next.name.clone().filter(|_| next.loading) {
            self.send(Request::Definition { db: next.db.clone(), kind: next.kind, name });
        }
        self.code = Some(next);
    }

    /// Writes the code open to the server.
    pub(crate) fn save_code(&mut self, t: &Strings) {
        let dialect = self.dialect;
        let mssql = dialect.mssql();
        let Some(c) = &self.code else { return };
        if c.saving || !c.dirty() {
            return;
        }
        let text = c.sql(dialect);
        let text = if mssql { text.trim().to_owned() } else { without_delimiters(&text) };
        let Some(h) = head(&text) else {
            self.notify(format!("⚠  {}", t.db_code_head), true);
            return;
        };
        let old_schema = c.name.as_deref().and_then(|n| n.split_once('.')).map_or("dbo", |(s, _)| s).to_owned();
        let name = listed_name(&h, mssql, &old_schema);
        let drop_sql = |kind: ObjectKind, name: &str| if mssql { format!("DROP {} {}", kind.sql(), dialect.local_table(name)) } else { format!("DROP {} IF EXISTS {}", kind.sql(), db::ident(name)) };
        let (check, drop, create, restore) = match &c.name {
            None => (Vec::new(), String::new(), text.clone(), Vec::new()),
            // SQL Server: changed in place (its rights kept), unless renamed.
            Some(old) if mssql && old.eq_ignore_ascii_case(&name) && h.kind == c.kind => {
                let mut alter = text.clone();
                alter.replace_range(h.create.clone(), "ALTER");
                (Vec::new(), String::new(), alter, Vec::new())
            }
            Some(old) => {
                // MySQL: a routine is tried first under another name (a trigger would fire twice).
                let check = if !mssql && h.kind != ObjectKind::Trigger {
                    let base: String = h.parts.last().cloned().unwrap_or_default().chars().take(48).collect();
                    let temp = format!("{base}_ronnie_check");
                    let mut tried = text.clone();
                    tried.replace_range(h.name.clone(), &db::ident(&temp));
                    vec![tried, format!("DROP {} IF EXISTS {}", h.kind.sql(), db::ident(&temp))]
                } else {
                    Vec::new()
                };
                // Put back as it was, else as whoever writes it (its definer may not be allowed).
                let restore = if mssql { vec![c.original.clone()] } else { vec![c.original.clone(), db::strip_definer(&c.original)] };
                (check, drop_sql(c.kind, old), text.clone(), restore)
            }
        };
        let (db_name, fresh) = (c.db.clone(), c.name.is_none());
        self.next_tag += 1;
        let tag = self.next_tag;
        self.expect.insert(tag, Expect::Saved { db: db_name.clone(), kind: h.kind, name, fresh });
        if let Some(id) = self.remember(&create, Some(db_name.clone()), true) {
            self.exec_entries.insert(tag, (id, Instant::now()));
        }
        if let Some(c) = &mut self.code {
            c.saving = true;
        }
        self.send(Request::Replace { db: db_name, check, drop, create, restore, tag });
    }

    /// Asks before dropping a procedure, function or trigger.
    pub(crate) fn drop_object(&mut self, d: &str, kind: ObjectKind, name: &str, t: &Strings) {
        let (sql, db) = if self.dialect.mssql() { (format!("DROP {} {}", kind.sql(), self.dialect.local_table(name)), Some(d.to_owned())) } else { (format!("DROP {} {}", kind.sql(), self.dialect.table(d, name)), None) };
        let reason = t.db_drop_object_reason.replace("{name}", name);
        self.dialog = Some(Dialog::Confirm { sql, db, reason, query: false, expect: Some(Expect::Dropped { db: d.to_owned(), kind, name: name.to_owned() }), fk: None });
    }

    /// The window to run routine `name` of `d`.
    pub(crate) fn run_dialog(&mut self, d: &str, name: &str) {
        let Some(r) = self.routines.get(d).and_then(|rs| rs.iter().find(|r| r.name == name)).cloned() else { return };
        let values = vec![(String::new(), false); r.params.len()];
        self.object_dialog = Some(ObjectDialog::Run { db: d.to_owned(), routine: Box::new(r), values });
    }

    /// A new SQL tab with `sql`, run in `run` (a database) if given.
    pub(crate) fn open_sql_tab(&mut self, sql: String, run: Option<String>) {
        let mut tab = SqlTab::new(self.next_sql_tab);
        self.next_sql_tab += 1;
        tab.sql = sql.clone();
        let id = tab.id;
        self.sql_tabs.push(tab);
        self.sql_tab = self.sql_tabs.len() - 1;
        self.page = Page::Sql;
        if let Some(db) = run.filter(|_| !self.sql_running) {
            self.query_for = Some(id);
            self.send_query(Some(db), sql);
        }
    }

    /// A window of these pages closed: its action (`go`; the run window: `to_tab` puts the call in a
    /// tab without running it), or nothing.
    pub(crate) fn object_dialog_done(&mut self, go: bool, to_tab: bool) {
        let Some(dialog) = self.object_dialog.take() else { return };
        if !go {
            return;
        }
        match dialog {
            ObjectDialog::Run { db, routine, values } => {
                let sql = run_sql(self.dialect, &db, &routine, &values);
                self.open_sql_tab(sql, (!to_tab).then_some(db));
            }
            ObjectDialog::Discard(next) => self.set_code(*next),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Engine;

    #[test]
    fn reads_the_head_of_a_create() {
        let h = head("-- note\nCREATE DEFINER=`root`@`%` PROCEDURE `p x`(IN a INT) BEGIN END").unwrap();
        assert_eq!((h.kind, h.parts.clone()), (ObjectKind::Procedure, vec!["p x".to_owned()]));
        assert_eq!(h.create, 8..14);
        let h = head("create or alter proc [dbo].[go] @a int as select 1").unwrap();
        assert_eq!((h.kind, h.parts), (ObjectKind::Procedure, vec!["dbo".to_owned(), "go".to_owned()]));
        assert_eq!(h.create, 0..15);
        let h = head("CREATE OR REPLACE DEFINER = CURRENT_USER AGGREGATE FUNCTION IF NOT EXISTS db.f() RETURNS INT").unwrap();
        assert_eq!((h.kind, h.parts), (ObjectKind::Function, vec!["db".to_owned(), "f".to_owned()]));
        let text = "/* x */ CREATE TRIGGER t_ins BEFORE INSERT ON t FOR EACH ROW SET NEW.a = 1";
        let h = head(text).unwrap();
        assert_eq!((h.kind, &text[h.name.clone()]), (ObjectKind::Trigger, "t_ins"));
        assert_eq!(head("CREATE TABLE t (a int)"), None);
        assert_eq!(head("SELECT 1"), None);
    }

    #[test]
    fn drops_delimiters() {
        let sql = "DELIMITER $$\nCREATE PROCEDURE p()\nBEGIN\n  SELECT 1;\nEND$$\nDELIMITER ;\n";
        assert_eq!(without_delimiters(sql), "CREATE PROCEDURE p()\nBEGIN\n  SELECT 1;\nEND");
        assert_eq!(without_delimiters("CREATE PROCEDURE p() SELECT 1;\n"), "CREATE PROCEDURE p() SELECT 1");
    }

    #[test]
    fn writes_calls() {
        let param = |mode: &str, name: &str, kind: &str| db::Param { mode: mode.into(), name: name.into(), kind: kind.into() };
        let my = Dialect(Engine::Mysql);
        let p = Routine { name: "p".into(), params: vec![param("IN", "a", "int"), param("INOUT", "b", "varchar(10)"), param("OUT", "c", "int")], ..Default::default() };
        let values = vec![("4".to_owned(), false), ("x'y".to_owned(), false), (String::new(), false)];
        assert_eq!(run_sql(my, "d", &p, &values), "SET @`b` = 'x''y';\nCALL `d`.`p`(4, @`b`, @`c`);\nSELECT @`b` AS `b`, @`c` AS `c`;");
        let f = Routine { name: "f".into(), function: true, params: vec![param("", "x", "int")], ..Default::default() };
        assert_eq!(run_sql(my, "d", &f, &[(String::new(), true)]), "SELECT `d`.`f`(NULL) AS `f`");
        let ms = Dialect(Engine::Sqlserver);
        let p = Routine { name: "dbo.p".into(), code: "P".into(), params: vec![param("IN", "@a", "nvarchar(5)"), param("OUT", "@n", "int")], ..Default::default() };
        let values = vec![("é".to_owned(), false), (String::new(), false)];
        assert_eq!(run_sql(ms, "d", &p, &values), "DECLARE @n int = NULL;\nEXEC [dbo].[p] @a = N'é', @n = @n OUTPUT;\nSELECT @n AS [@n];");
        let f = Routine { name: "s.rows".into(), code: "IF".into(), function: true, params: vec![param("IN", "@id", "int")], ..Default::default() };
        assert_eq!(run_sql(ms, "d", &f, &[("7".to_owned(), false)]), "SELECT * FROM [s].[rows](7)");
    }
}

