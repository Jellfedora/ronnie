//! The database view of a MariaDB / MySQL or SQL Server tab, phpMyAdmin style, without its drawing: the
//! databases and their tables, a database's tables, a table's content (paged, sortable) and structure,
//! a SQL editor with its tabs and history, accounts, procedures, functions and triggers. Changes that
//! destroy (dropping, emptying) are asked for first. The SQL written for the changes follows the
//! server's dialect. The window draws it (ui/shell/dbpage.rs) and fills the dialogs it asks for.

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use std::path::PathBuf;

use crate::i18n::Strings;
use crate::waker::Waker;
use crate::db::{self, Cell, DatabaseInfo, Dialect, Event, ObjectKind, QueryResult, Request, Routine, Structure, TableInfo, Trigger, UserInfo};

pub(crate) mod complete;
pub(crate) mod form;
pub(crate) mod history;
pub(crate) mod objects;

use objects::{CodeEdit, ObjectDialog};

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Page {
    Database,
    Content,
    Structure,
    Sql,
    Users,
    /// A database's procedures and functions.
    Routines,
    /// A database's triggers, or a table's.
    Triggers,
}

/// What a change sent is, to tell how it went once done.
#[derive(Clone)]
pub(crate) enum Expect {
    /// A cell written: it must have changed one row.
    Cell,
    Delete,
    Insert,
    /// A table created or renamed: shown once done.
    Open(String, String),
    /// Accounts changed: listed again.
    Users,
    /// A procedure, function or trigger written: open under its name (maybe new) once done.
    Saved { db: String, kind: ObjectKind, name: String, fresh: bool },
    /// One dropped: closed if open.
    Dropped { db: String, kind: ObjectKind, name: String },
}

#[derive(Clone, Copy)]
pub(crate) enum PendingNotice {
    CellUnchanged,
    Deleted,
    Inserted,
    NoForeignKeys,
    CodeSaved,
}

/// How the last change went, shown above the page for a while.
pub(crate) struct Notice {
    pub(crate) text: String,
    pub(crate) warning: bool,
    pub(crate) at: Instant,
}

pub(crate) enum Status {
    Connecting,
    Ready(String),
    Closed(String),
}

/// Rows of a table, as shown.
pub(crate) struct RowsView {
    pub(crate) db: String,
    pub(crate) table: String,
    pub(crate) offset: u64,
    pub(crate) order: Option<(String, bool)>,
    pub(crate) result: QueryResult,
    pub(crate) total: u64,
    pub(crate) exact: bool,
}

/// A cell of a table's content being changed in place.
pub(crate) struct CellEdit {
    pub(crate) row: usize,
    pub(crate) col: usize,
    pub(crate) text: String,
    pub(crate) fresh: bool,
}

/// A column's definition, as edited.
#[derive(Clone)]
pub(crate) struct ColumnEdit {
    pub(crate) original: Option<String>,
    pub(crate) name: String,
    pub(crate) kind: String,
    pub(crate) nullable: bool,
    pub(crate) default: String,
    pub(crate) default_null: bool,
    /// The default is an expression (CURRENT_TIMESTAMP, uuid()...), not a value.
    pub(crate) default_expr: bool,
    /// AUTO_INCREMENT and the like, kept as they were.
    pub(crate) extra: String,
    pub(crate) comment: String,
    /// The column's own character set and collation, kept (for text types).
    pub(crate) charset: String,
    pub(crate) collation: String,
}

/// A text type (which has a character set).
pub(crate) fn textual(kind: &str) -> bool {
    let k = kind.trim().to_lowercase();
    k.contains("char") || k.contains("text") || k.starts_with("enum") || k.starts_with("set")
}

/// A default that is an expression: CURRENT_TIMESTAMP, a function call, something in parentheses.
pub(crate) fn is_expression(default: &str) -> bool {
    let d = default.trim();
    let upper = d.to_uppercase();
    if upper == "CURRENT_TIMESTAMP" || upper == "NULL" || d.starts_with('(') {
        return true;
    }
    match d.find('(') {
        Some(i) => d.ends_with(')') && i > 0 && d[..i].chars().all(|c| c.is_ascii_alphanumeric() || c == '_'),
        None => false,
    }
}

/// A default as information_schema gives it (MariaDB quotes values): the value, and whether it is an
/// expression.
pub(crate) fn parse_default(raw: &str, extra: &str) -> (String, bool) {
    if raw.len() >= 2 && raw.starts_with('\'') && raw.ends_with('\'') {
        return (raw[1..raw.len() - 1].replace("''", "'").replace("\\\\", "\\"), false);
    }
    (raw.to_owned(), extra.to_uppercase().contains("DEFAULT_GENERATED") || is_expression(raw))
}

impl ColumnEdit {
    /// A computed column (its value comes from an expression): not edited here.
    pub(crate) fn generated(&self) -> bool {
        let e = self.extra.to_uppercase();
        e.contains("VIRTUAL") || e.contains("STORED") || e.contains("PERSISTENT")
    }

    /// The ALTER TABLE statement for it. SQL Server: the type, NULL and collation of an existing column
    /// (renamed first if its name changed; its default and comment are left as they are), in the
    /// database's context.
    pub(crate) fn sql(&self, dialect: Dialect, db_name: &str, table: &str) -> String {
        if dialect.mssql() {
            return self.mssql(dialect, db_name, table);
        }
        let mut def = format!("{} {}", db::ident(self.name.trim()), self.kind.trim());
        if textual(&self.kind) {
            if !self.charset.is_empty() {
                def.push_str(&format!(" CHARACTER SET {}", self.charset));
            }
            if !self.collation.is_empty() {
                def.push_str(&format!(" COLLATE {}", self.collation));
            }
        }
        def.push_str(if self.nullable { " NULL" } else { " NOT NULL" });
        let default = self.default.trim();
        if self.default_null && self.nullable {
            def.push_str(" DEFAULT NULL");
        } else if !default.is_empty() {
            def.push_str(&format!(" DEFAULT {}", if self.default_expr { default.to_owned() } else { db::literal(default) }));
        }
        let extra = self.extra.to_uppercase().replace("DEFAULT_GENERATED", "");
        let extra = extra.trim();
        if !extra.is_empty() {
            def.push(' ');
            def.push_str(extra);
        }
        if !self.comment.trim().is_empty() {
            def.push_str(&format!(" COMMENT {}", db::literal(self.comment.trim())));
        }
        let table = format!("{}.{}", db::ident(db_name), db::ident(table));
        match &self.original {
            Some(old) => format!("ALTER TABLE {table} CHANGE COLUMN {} {def}", db::ident(old)),
            None => format!("ALTER TABLE {table} ADD COLUMN {def}"),
        }
    }

    pub(crate) fn mssql(&self, dialect: Dialect, db_name: &str, table: &str) -> String {
        let q = |n: &str| dialect.ident(n);
        let full = dialect.table(db_name, table);
        let null = if self.nullable { " NULL" } else { " NOT NULL" };
        let Some(old) = &self.original else {
            let mut sql = format!("ALTER TABLE {full} ADD {} {}{null}", q(self.name.trim()), self.kind.trim());
            let default = self.default.trim();
            if !(self.default_null && self.nullable) && !default.is_empty() {
                sql.push_str(&format!(" DEFAULT {}", if self.default_expr { default.to_owned() } else { dialect.literal(default) }));
            }
            return sql;
        };
        let collate = if textual(&self.kind) && !self.collation.is_empty() { format!(" COLLATE {}", self.collation) } else { String::new() };
        let mut sql = format!("ALTER TABLE {full} ALTER COLUMN {} {}{collate}{null}", q(old), self.kind.trim());
        let name = self.name.trim();
        if name != old {
            sql.push_str(&format!(";\nEXEC sp_rename {}, {}, 'COLUMN'", dialect.literal(&format!("{}.{}", dialect.local_table(table), q(old))), dialect.literal(name)));
        }
        sql
    }
}

/// Column types offered (anything else can be typed).
pub(crate) const COLUMN_TYPES: [&str; 14] = ["INT", "BIGINT", "TINYINT(1)", "SMALLINT", "DECIMAL(10,2)", "DOUBLE", "VARCHAR(255)", "CHAR(36)", "TEXT", "LONGTEXT", "DATE", "DATETIME", "TIMESTAMP", "JSON"];
pub(crate) const MSSQL_COLUMN_TYPES: [&str; 14] = ["INT", "BIGINT", "BIT", "SMALLINT", "DECIMAL(10,2)", "FLOAT", "NVARCHAR(255)", "NVARCHAR(MAX)", "VARCHAR(255)", "UNIQUEIDENTIFIER", "DATE", "DATETIME2", "DATETIMEOFFSET", "VARBINARY(MAX)"];

pub(crate) fn column_types(dialect: Dialect) -> &'static [&'static str] {
    if dialect.mssql() { &MSSQL_COLUMN_TYPES } else { &COLUMN_TYPES }
}

/// A table name typed for SQL Server, in dbo unless a schema is given.
pub(crate) fn with_schema(dialect: Dialect, name: &str) -> String {
    let name = name.trim();
    if dialect.mssql() && !name.contains('.') { format!("dbo.{name}") } else { name.to_owned() }
}

/// What a cell's right-click menu asked.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum CellMenu {
    Copy,
    Edit,
    /// Edit in a window (long values).
    Window,
    Null,
}

/// A column of a table being created.
#[derive(Clone)]
pub(crate) struct NewColumn {
    pub(crate) name: String,
    pub(crate) kind: String,
    pub(crate) nullable: bool,
    pub(crate) default: String,
    pub(crate) primary: bool,
    pub(crate) auto: bool,
}

impl NewColumn {
    pub(crate) fn def(&self, dialect: Dialect) -> String {
        let mut def = format!("{} {}", dialect.ident(self.name.trim()), self.kind.trim());
        if self.auto && dialect.mssql() {
            def.push_str(" IDENTITY(1,1)");
        }
        def.push_str(if self.nullable && !self.primary { " NULL" } else { " NOT NULL" });
        let default = self.default.trim();
        if !default.is_empty() && !self.auto {
            def.push_str(&format!(" DEFAULT {}", if is_expression(default) { default.to_owned() } else { dialect.literal(default) }));
        }
        if self.auto && !dialect.mssql() {
            def.push_str(" AUTO_INCREMENT");
        }
        def
    }
}

/// CREATE TABLE for `name` in `db_name`.
pub(crate) fn create_table_sql(dialect: Dialect, db_name: &str, name: &str, columns: &[NewColumn]) -> String {
    let mut lines: Vec<String> = columns.iter().filter(|c| !c.name.trim().is_empty()).map(|c| format!("  {}", c.def(dialect))).collect();
    let keys: Vec<String> = columns.iter().filter(|c| c.primary && !c.name.trim().is_empty()).map(|c| dialect.ident(c.name.trim())).collect();
    if !keys.is_empty() {
        lines.push(format!("  PRIMARY KEY ({})", keys.join(", ")));
    }
    if dialect.mssql() {
        return format!("CREATE TABLE {} (\n{}\n)", dialect.table(db_name, &with_schema(dialect, name)), lines.join(",\n"));
    }
    format!("CREATE TABLE {}.{} (\n{}\n) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci", db::ident(db_name), db::ident(name.trim()), lines.join(",\n"))
}

/// How a value of a new row is given.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum FieldMode {
    Value,
    Null,
    /// The column's default (or the next AUTO_INCREMENT): left out of the INSERT.
    Default,
}

#[derive(Clone)]
pub(crate) struct InsertField {
    pub(crate) name: String,
    pub(crate) kind: String,
    pub(crate) mode: FieldMode,
    pub(crate) text: String,
    pub(crate) nullable: bool,
}

/// INSERT of one row in `db_name`.`table`.
pub(crate) fn insert_sql(dialect: Dialect, db_name: &str, table: &str, fields: &[InsertField]) -> String {
    let given: Vec<&InsertField> = fields.iter().filter(|f| f.mode != FieldMode::Default).collect();
    let columns: Vec<String> = given.iter().map(|f| dialect.ident(&f.name)).collect();
    let values: Vec<String> = given.iter().map(|f| if f.mode == FieldMode::Null { "NULL".to_owned() } else { dialect.literal(&f.text) }).collect();
    // Every value left to its default.
    if given.is_empty() && dialect.mssql() {
        return format!("INSERT INTO {} DEFAULT VALUES", dialect.table(db_name, table));
    }
    format!("INSERT INTO {} ({}) VALUES ({})", dialect.table(db_name, table), columns.join(", "), values.join(", "))
}

/// What an account may do on a database (or all of them).
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Access {
    Nothing,
    Read,
    /// Read and change rows.
    Write,
    All,
}

impl Access {
    pub(crate) fn privileges(self) -> Option<&'static str> {
        match self {
            Access::Nothing => None,
            Access::Read => Some("SELECT, SHOW VIEW"),
            Access::Write => Some("SELECT, INSERT, UPDATE, DELETE, SHOW VIEW"),
            Access::All => Some("ALL PRIVILEGES"),
        }
    }
}

/// GRANT of `access` on `database` (empty: all of them) to an account.
pub(crate) fn grant_sql(access: Access, database: &str, user: &str, host: &str) -> Option<String> {
    let scope = if database.is_empty() { "*.*".to_owned() } else { format!("{}.*", db::ident(database)) };
    access.privileges().map(|p| format!("GRANT {p} ON {scope} TO {}", db::account(user, host)))
}

#[derive(Clone)]
pub(crate) enum Dialog {
    NewDatabase { name: String, fresh: bool },
    /// Export (of a database, or one of its tables) or import: its options, then the file.
    Transfer { db: Option<String>, table: Option<String>, import: bool, gzip: bool, check_fk: bool },
    NewTable { db: String, name: String, columns: Vec<NewColumn>, fresh: bool },
    RenameTable { db: String, old: String, name: String, fresh: bool },
    /// A row added to the table shown.
    Insert(Vec<InsertField>),
    /// A long or multi-line value edited in a window.
    Cell { row: usize, col: usize, column: String, text: String },
    /// A new account: name, host, password (and whether it is shown), what it may do and where.
    NewUser { user: String, host: String, password: String, reveal: bool, access: Access, database: String },
    Password { user: String, host: String, password: String, reveal: bool },
    Grant { user: String, host: String, access: Access, database: String },
    /// A column added (`original` None) or changed.
    Column(ColumnEdit),
    /// A destructive statement, run once confirmed (`query`: as a query, its results shown).
    /// `fk`: dropping or emptying tables on MySQL, whether the foreign keys are checked (a box in the
    /// window; off, tables that refer to each other go too).
    Confirm { sql: String, db: Option<String>, reason: String, query: bool, expect: Option<Expect>, fk: Option<bool> },
    /// A change made through the interface, its SQL shown before it runs.
    Review(Change),
}

/// A change made through the interface (a cell written, a row added, a column changed...).
#[derive(Clone)]
pub(crate) struct Change {
    pub(crate) db: Option<String>,
    pub(crate) sql: String,
    pub(crate) expect: Option<Expect>,
    /// The rows shown are read again once it is sent.
    pub(crate) reload: bool,
    /// The account to select once it is sent (one just created).
    pub(crate) select_user: Option<(String, String)>,
    /// The dialog it came from, shown again if the change is cancelled.
    pub(crate) back: Option<Box<Dialog>>,
}

impl Change {
    pub(crate) fn new(sql: String, expect: Option<Expect>) -> Self {
        Self { db: None, sql, expect, reload: false, select_user: None, back: None }
    }
}

/// What a query gave: its results, how long it took, the error it stopped on.
pub(crate) type QueryOut = (Vec<QueryResult>, Duration, Option<String>);

/// A tab of the SQL page: its query, and the results of the last run.
#[derive(Default)]
pub(crate) struct SqlTab {
    pub(crate) id: u32,
    pub(crate) sql: String,
    pub(crate) out: Option<QueryOut>,
}

impl SqlTab {
    pub(crate) fn new(id: u32) -> Self {
        Self { id, ..Default::default() }
    }
}

/// A file the window is asked to pick, then given back (`DbView::file_picked`).
#[derive(Clone)]
pub(crate) enum FileWanted {
    /// A .sql (.sql.gz, .zip) to run in a database (or where the file says).
    Import(Option<String>),
    /// Where to write a database (or one of its tables).
    Export { db: String, table: Option<String> },
    /// Where to write a table's rows as CSV.
    ExportCsv { db: String, table: String },
    /// Where to write a query's rows as CSV.
    SaveCsv(QueryResult),
}

pub(crate) enum DbAction {
    None,
    /// Start Ronnie's database server of this connection (it doesn't run).
    StartServer,
    /// Stop it (started by hand).
    StopServer,
}

/// Ronnie's own database server behind a connection (MySQL or MariaDB it runs), and how it is doing.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum LocalServer {
    Stopped,
    /// Starting or stopping.
    Busy,
    /// Running; `manual`: started by hand (else for a project).
    Running { manual: bool },
}

pub(crate) struct DbView {
    pub(crate) name: String,
    pub(crate) target: db::Target,
    /// How the server writes SQL.
    pub(crate) dialect: Dialect,
    pub(crate) conn: Option<db::Connection>,
    pub(crate) status: Status,
    pub(crate) databases: Vec<DatabaseInfo>,
    pub(crate) filter: String,
    pub(crate) expanded: HashSet<String>,
    pub(crate) tables: HashMap<String, Vec<TableInfo>>,
    pub(crate) db: Option<String>,
    pub(crate) table: Option<String>,
    pub(crate) page: Page,
    pub(crate) rows: Option<RowsView>,
    pub(crate) rows_loading: bool,
    pub(crate) limit: u64,
    pub(crate) structure: Option<(String, String, Structure)>,
    /// The SQL page's tabs (never empty), the one shown, the id of the next one.
    pub(crate) sql_tabs: Vec<SqlTab>,
    pub(crate) sql_tab: usize,
    pub(crate) next_sql_tab: u32,
    pub(crate) sql_running: bool,
    /// Where the result of the query sent goes: a SQL tab (by id), else the query above a table.
    pub(crate) query_for: Option<u32>,
    /// The query field above a table's content, its result, and whether it is shown instead of the rows.
    pub(crate) table_sql: String,
    /// The query that read the rows shown, put in `table_sql`: replaced by the next one while it is
    /// left as it is.
    pub(crate) table_sql_auto: String,
    pub(crate) table_out: Option<QueryOut>,
    pub(crate) table_query: bool,
    pub(crate) editing: Option<CellEdit>,
    /// An export or import going on (what, how far, on what), then how it ended.
    pub(crate) transfer: Option<(String, f32, String)>,
    pub(crate) transfer_done: Option<Result<String, String>>,
    /// The last import (database, file, foreign keys checked): run again without the checks when they stopped it.
    pub(crate) last_import: Option<(Option<String>, std::path::PathBuf, bool)>,
    /// Import, export and dropping or emptying ticked tables with foreign keys checked.
    pub(crate) check_fk: bool,
    /// Exports compressed (.sql.gz).
    pub(crate) gzip: bool,
    /// Rows ticked (to delete them), by index in the page shown.
    pub(crate) selected: HashSet<usize>,
    /// Tables ticked on a database's page (to drop or empty them), and that database.
    pub(crate) ticked: (String, HashSet<String>),
    /// The tables of a database searched by name (its page; Ctrl+F): the database, the text.
    pub(crate) table_search: (String, String),
    /// Text searched in the table's columns (applied with Enter), and what is typed.
    pub(crate) search: String,
    pub(crate) search_typed: String,
    /// The whole value of the cell clicked last.
    pub(crate) detail: Option<(String, String)>,
    pub(crate) dialog: Option<Dialog>,
    pub(crate) error: Option<String>,
    /// The connection's id (its query history), and the SSH host it goes through.
    pub(crate) id: uuid::Uuid,
    pub(crate) via: Option<String>,
    /// The ssh process of a forward just opened: the window must answer its prompts.
    pub(crate) new_tunnel_pid: Option<u32>,
    pub(crate) expect: HashMap<u32, Expect>,
    pub(crate) next_tag: u32,
    pub(crate) notice: Option<Notice>,
    /// The transfer going on is an import (an error then leaves what came before it applied).
    pub(crate) transfer_import: bool,
    /// How long the transfer still takes.
    pub(crate) transfer_eta: crate::eta::Eta,
    /// Queries run and changes made, the latest first; the text searched in it.
    pub(crate) history: Vec<history::Entry>,
    pub(crate) history_filter: String,
    /// The history entry of the query running, and of each change sent (by tag), with when it left.
    pub(crate) running_entry: Option<(u64, Instant)>,
    pub(crate) exec_entries: HashMap<u32, (u64, Instant)>,
    /// Columns of each database's tables (to complete the SQL typed), asked for once per database
    /// until the structure may have changed; the suggestions of the SQL field above a table.
    pub(crate) columns: HashMap<String, HashMap<String, Vec<(String, String)>>>,
    pub(crate) columns_asked: HashSet<String>,
    /// Show the SQL of a change made through the interface before it runs (a setting).
    pub confirm_changes: bool,
    /// Set when a change is done (the texts come with the next frame), and a table to open then.
    pub(crate) pending_notice: Option<(PendingNotice, u64)>,
    pub(crate) open_after: Option<(String, String)>,
    pub(crate) users: Option<Vec<UserInfo>>,
    pub(crate) users_asked: bool,
    pub(crate) user: Option<(String, String)>,
    pub(crate) grants: Option<(String, String, Vec<String>)>,
    /// Procedures and functions, and triggers, of each database listed.
    pub(crate) routines: HashMap<String, Vec<Routine>>,
    pub(crate) triggers: HashMap<String, Vec<Trigger>>,
    /// The procedure, function or trigger open in the code editor; the text searched in their lists.
    pub(crate) code: Option<CodeEdit>,
    pub(crate) object_filter: String,
    pub(crate) object_dialog: Option<ObjectDialog>,
    /// Ronnie's server behind this connection (its name, "MySQL 8.4.13"), set each frame.
    pub local: Option<(String, LocalServer)>,
    /// A database to open once connected (a project's).
    pub(crate) want_db: Option<String>,
    /// A file to pick (open or save), asked of the window.
    pub(crate) wants_file: Option<FileWanted>,
    /// Text to put on the clipboard, taken by the window.
    pub(crate) to_copy: Option<String>,
}

/// The columns that tell a row apart: the primary key, else a unique key without NULLs.
pub(crate) fn row_key(s: &Structure) -> Vec<String> {
    let name = |c: &Vec<Cell>| match c.first() {
        Some(Cell::Text(n)) => Some(n.clone()),
        _ => None,
    };
    let primary: Vec<String> = s.columns.iter().filter(|c| c.get(3) == Some(&Cell::Text("PRI".into()))).filter_map(name).collect();
    if !primary.is_empty() {
        return primary;
    }
    let not_null = |col: &str| s.columns.iter().any(|c| name(c).as_deref() == Some(col) && c.get(2) == Some(&Cell::Text("NO".into())));
    s.indexes
        .iter()
        .filter(|i| i.get(2) == Some(&Cell::Text("UNIQUE".into())))
        .filter_map(|i| match i.get(1) {
            Some(Cell::Text(cols)) => Some(cols.split(", ").map(str::to_owned).collect::<Vec<_>>()),
            _ => None,
        })
        .find(|cols| cols.iter().all(|c| not_null(c)))
        .unwrap_or_default()
}

/// Databases every server has: shown, but dimmed and last.
pub(crate) fn system_db(dialect: Dialect, name: &str) -> bool {
    if dialect.mssql() {
        return crate::mssql::system_db(name);
    }
    matches!(name, "information_schema" | "mysql" | "performance_schema" | "sys")
}

impl DbView {
    pub(crate) fn new(waker: &Waker, conn: &crate::config::DbConnection, password: Option<String>, tunnel: Option<(crate::ssh::Launch, String)>) -> Self {
        let via = tunnel.as_ref().map(|(_, name)| name.clone());
        let target = db::Target { host: conn.host.clone(), port: conn.port, user: conn.user.clone(), password, database: conn.database.clone(), tunnel: tunnel.map(|(launch, _)| launch), engine: conn.engine, trust_cert: conn.trust_cert };
        let connection = db::Connection::open(waker, target.clone());
        let new_tunnel_pid = connection.tunnel_pid;
        let mut view = Self {
            name: conn.name.clone(),
            target,
            dialect: Dialect(conn.engine),
            conn: Some(connection),
            status: Status::Connecting,
            databases: Vec::new(),
            filter: String::new(),
            expanded: HashSet::new(),
            tables: HashMap::new(),
            db: None,
            table: None,
            page: Page::Database,
            rows: None,
            rows_loading: false,
            limit: 100,
            structure: None,
            sql_tabs: vec![SqlTab::new(0)],
            sql_tab: 0,
            next_sql_tab: 1,
            sql_running: false,
            query_for: None,
            table_sql: String::new(),
            table_sql_auto: String::new(),
            table_out: None,
            table_query: false,
            editing: None,
            transfer: None,
            transfer_done: None,
            last_import: None,
            check_fk: true,
            gzip: true,
            selected: HashSet::new(),
            ticked: (String::new(), HashSet::new()),
            table_search: (String::new(), String::new()),
            search: String::new(),
            search_typed: String::new(),
            detail: None,
            dialog: None,
            error: None,
            id: conn.id,
            via,
            new_tunnel_pid,
            expect: HashMap::new(),
            next_tag: 0,
            notice: None,
            transfer_import: false,
            transfer_eta: Default::default(),
            history: history::load(conn.id),
            history_filter: String::new(),
            running_entry: None,
            exec_entries: HashMap::new(),
            columns: HashMap::new(),
            columns_asked: HashSet::new(),
            confirm_changes: true,
            pending_notice: None,
            open_after: None,
            users: None,
            users_asked: false,
            user: None,
            grants: None,
            routines: HashMap::new(),
            triggers: HashMap::new(),
            code: None,
            object_filter: String::new(),
            object_dialog: None,
            local: None,
            want_db: None,
            wants_file: None,
            to_copy: None,
        };
        if let Some(d) = conn.database.clone().filter(|d| !d.is_empty()) {
            view.expanded.insert(d.clone());
            view.db = Some(d);
        }
        view
    }

    pub(crate) fn reconnect(&mut self, waker: &Waker) {
        let conn = db::Connection::open(waker, self.target.clone());
        self.new_tunnel_pid = conn.tunnel_pid;
        self.conn = Some(conn);
        self.status = Status::Connecting;
        self.error = None;
    }

    /// The ssh process of a forward opened since last asked.
    pub(crate) fn take_tunnel_pid(&mut self) -> Option<u32> {
        self.new_tunnel_pid.take()
    }

    /// Sends a change; `expect`: what it is, to tell how it went.
    pub(crate) fn exec(&mut self, db: Option<String>, sql: String, expect: Option<Expect>) {
        self.next_tag += 1;
        if let Some(e) = expect {
            self.expect.insert(self.next_tag, e);
        }
        let entry = self.remember(&sql, db.clone().or_else(|| self.db.clone()), true);
        if let Some(id) = entry {
            self.exec_entries.insert(self.next_tag, (id, Instant::now()));
        }
        self.send(Request::Exec { db, sql, tag: self.next_tag });
    }

    /// A change made through the interface: its SQL shown first (unless the setting says not to).
    pub(crate) fn change(&mut self, change: Change) {
        if self.confirm_changes {
            self.dialog = Some(Dialog::Review(change));
        } else {
            self.run_change(change);
        }
    }

    pub(crate) fn run_change(&mut self, change: Change) {
        let reload = change.reload.then(|| self.rows.as_ref().map(|r| (r.db.clone(), r.table.clone(), r.offset, r.order.clone()))).flatten();
        self.exec(change.db, change.sql, change.expect);
        if let Some(user) = change.select_user {
            self.user = Some(user);
        }
        // Read after the change (one request at a time).
        if let Some((d, tb, offset, order)) = reload {
            self.load_rows(d, tb, offset, order);
        }
    }

    /// Sets how the history entry `id` ended.
    pub(crate) fn finish_entry(&mut self, id: u64, since: Instant, outcome: history::Outcome) {
        if let Some(e) = self.history.iter_mut().find(|e| e.id == id) {
            e.ms = Some(since.elapsed().as_millis() as u64);
            e.outcome = Some(outcome);
            history::save(self.id, &self.history);
        }
    }

    pub(crate) fn notify(&mut self, text: String, warning: bool) {
        self.notice = Some(Notice { text, warning, at: Instant::now() });
    }

    pub(crate) fn send(&self, request: Request) {
        if let Some(conn) = &self.conn {
            conn.send(request);
        }
    }

    /// Handles what the server sent (every frame, for every tab).
    pub(crate) fn poll(&mut self) {
        let Some(conn) = &self.conn else { return };
        for event in conn.poll() {
            match event {
                Event::Connected { version } => {
                    self.status = Status::Ready(version);
                    self.columns_asked.clear();
                    self.send(Request::Databases);
                    for d in self.expanded.clone() {
                        self.ask_lists(d);
                    }
                    if let (Some(d), Some(t)) = (self.db.clone(), self.table.clone()) {
                        self.load_rows(d, t, 0, None);
                    }
                }
                Event::Databases(d) => self.databases = d,
                Event::Tables { db, tables } => {
                    self.tables.insert(db, tables);
                }
                Event::Columns { db, columns } => {
                    self.columns.insert(db, columns);
                }
                // Orphan rows asked: one query per foreign key, in a SQL tab of their own.
                Event::ForeignKeys { db, table, keys } => {
                    if keys.is_empty() {
                        self.pending_notice = Some((PendingNotice::NoForeignKeys, 0));
                    } else {
                        let mut tab = SqlTab::new(self.next_sql_tab);
                        self.next_sql_tab += 1;
                        tab.sql = db::orphans_sql(&db, &table, &keys);
                        let (id, sql) = (tab.id, tab.sql.clone());
                        self.sql_tabs.push(tab);
                        self.sql_tab = self.sql_tabs.len() - 1;
                        self.page = Page::Sql;
                        self.query_for = Some(id);
                        self.send_query(Some(db), sql);
                    }
                }
                Event::Structure { db, table, structure } => self.structure = Some((db, table, structure)),
                Event::Routines { db, routines } => {
                    self.routines.insert(db, routines);
                }
                Event::Triggers { db, triggers } => {
                    self.triggers.insert(db, triggers);
                }
                Event::Definition { db, kind, name, sql } => {
                    // Read again after a save: replaces the text unless it was changed meanwhile.
                    let mssql = self.dialect.mssql();
                    if let Some(c) = self.code.as_mut().filter(|c| c.db == db && c.kind == kind && c.name.as_deref() == Some(name.as_str())) {
                        c.loaded(sql, mssql);
                    }
                }
                Event::Rows { db, table, offset, result, total, exact, sql } => {
                    if self.db.as_deref() == Some(&db) && self.table.as_deref() == Some(&table) && (self.table_sql.trim().is_empty() || self.table_sql == self.table_sql_auto) {
                        self.table_sql_auto = history::format(&sql);
                        self.table_sql = self.table_sql_auto.clone();
                    }
                    let order = self.rows.as_ref().filter(|r| r.db == db && r.table == table).and_then(|r| r.order.clone());
                    self.rows = Some(RowsView { db, table, offset, order, result, total, exact });
                    self.rows_loading = false;
                    self.selected.clear();
                    self.editing = None;
                }
                Event::Query { results, elapsed, error } => {
                    if let Some((id, since)) = self.running_entry.take() {
                        let outcome = match (&error, results.iter().rev().find(|r| !r.columns.is_empty())) {
                            (Some(e), _) => history::Outcome::Error(e.clone()),
                            (None, Some(r)) => history::Outcome::Rows(r.rows.len() as u64),
                            (None, None) => history::Outcome::Affected(results.iter().map(|r| r.affected).sum()),
                        };
                        self.finish_entry(id, since, outcome);
                    }
                    // A change (UPDATE, DROP...), or a script stopped partway: the rows shown are reloaded,
                    // wherever it was typed.
                    let changed = error.is_some() || results.iter().any(|r| r.columns.is_empty());
                    let out = Some((results, elapsed, error));
                    match self.query_for.take() {
                        // A tab closed meanwhile: the result has nowhere to go.
                        Some(id) => {
                            if let Some(tab) = self.sql_tabs.iter_mut().find(|tab| tab.id == id) {
                                tab.out = out;
                            }
                        }
                        None => self.table_out = out,
                    }
                    self.sql_running = false;
                    // A query may have changed what is listed (and the columns, if it changed something).
                    if changed {
                        self.columns_asked.clear();
                        if let Some(r) = &self.rows {
                            let (d, tb, o, order) = (r.db.clone(), r.table.clone(), r.offset, r.order.clone());
                            self.load_rows(d, tb, o, order);
                        }
                    }
                    self.refresh_lists();
                }
                Event::Progress { fraction, text } => {
                    if let Some(t) = &mut self.transfer {
                        (t.1, t.2) = (fraction, text);
                    }
                }
                Event::Transfer(result) => {
                    self.transfer = None;
                    self.transfer_done = Some(result);
                }
                Event::Failed { mut error, tag } => {
                    if let Some(Expect::Saved { fresh, .. }) = self.expect.remove(&tag) {
                        if let Some(c) = &mut self.code {
                            c.saving = false;
                        }
                        // New: nothing was there before.
                        if fresh {
                            error = error.trim_start_matches(db::RESTORED).trim_start_matches(db::LOST).to_owned();
                        } else if error.starts_with(db::LOST) {
                            // The old one couldn't be put back: its code is kept in a SQL tab.
                            if let Some(original) = self.code.as_ref().map(|c| c.original.clone()) {
                                let page = self.page;
                                self.open_sql_tab(original, None);
                                self.page = page;
                            }
                        }
                    }
                    if let Some((id, since)) = self.exec_entries.remove(&tag) {
                        self.finish_entry(id, since, history::Outcome::Error(error.clone()));
                    }
                    self.error = Some(error);
                    self.rows_loading = false;
                    // Part of it may have been applied (tables dropped before the one refused).
                    self.columns_asked.clear();
                    self.refresh();
                }
                Event::Done { affected, tag } => {
                    self.columns_asked.clear();
                    if let Some((id, since)) = self.exec_entries.remove(&tag) {
                        self.finish_entry(id, since, history::Outcome::Affected(affected));
                    }
                    match self.expect.remove(&tag) {
                        Some(Expect::Cell) if affected == 0 => self.pending_notice = Some((PendingNotice::CellUnchanged, 0)),
                        Some(Expect::Cell) => {}
                        Some(Expect::Delete) => self.pending_notice = Some((PendingNotice::Deleted, affected)),
                        Some(Expect::Insert) => self.pending_notice = Some((PendingNotice::Inserted, affected)),
                        Some(Expect::Open(d, tb)) => self.open_after = Some((d, tb)),
                        Some(Expect::Saved { db, kind, name, .. }) => {
                            let dialect = self.dialect;
                            if let Some(c) = self.code.as_mut().filter(|c| c.db == db && c.saving) {
                                c.saved(dialect);
                                c.kind = kind;
                                c.name = Some(name.clone());
                            }
                            // As the server keeps it.
                            self.send(Request::Definition { db, kind, name });
                            self.pending_notice = Some((PendingNotice::CodeSaved, 0));
                        }
                        Some(Expect::Dropped { db, kind, name }) => {
                            if self.code.as_ref().is_some_and(|c| c.db == db && c.kind == kind && c.name.as_deref() == Some(name.as_str())) {
                                self.code = None;
                            }
                        }
                        Some(Expect::Users) => {
                            self.send(Request::Users);
                            if let Some((u, h)) = self.user.clone() {
                                self.send(Request::Grants { user: u, host: h });
                            }
                        }
                        None => {}
                    }
                    self.refresh_lists();
                    // A change of the table shown (its columns...): read it again.
                    if let (Some(d), Some(tb)) = (self.db.clone(), self.table.clone()) {
                        self.send(Request::Structure { db: d.clone(), table: tb.clone() });
                        if self.page == Page::Structure {
                            let (o, order) = self.rows.as_ref().map_or((0, None), |r| (r.offset, r.order.clone()));
                            self.load_rows(d, tb, o, order);
                        }
                    }
                }
                Event::Users(users) => self.users = Some(users),
                Event::Grants { user, host, grants } => self.grants = Some((user, host, grants)),
                Event::Error(e) => {
                    if let Some(c) = self.code.as_mut().filter(|c| c.loading) {
                        c.loading = false;
                    }
                    // Accounts that can't be listed (not allowed): the page says so instead of waiting.
                    if self.users_asked && self.users.is_none() {
                        self.users = Some(Vec::new());
                    }
                    if let (Some((u, h)), None) = (&self.user, &self.grants) {
                        self.grants = Some((u.clone(), h.clone(), Vec::new()));
                    }
                    self.error = Some(e);
                    self.rows_loading = false;
                    self.sql_running = false;
                }
                Event::Closed(e) => {
                    self.status = Status::Closed(e);
                    self.rows_loading = false;
                    self.sql_running = false;
                }
            }
        }
        if matches!(self.status, Status::Closed(_)) {
            self.conn = None;
        }
    }

    /// The columns of the selected database, asked for once a SQL field is typed in.
    pub(crate) fn want_columns(&mut self) {
        if let (Some(d), Status::Ready(_)) = (&self.db, &self.status) {
            if self.columns_asked.insert(d.clone()) {
                self.send(Request::Columns(d.clone()));
            }
        }
    }

    pub(crate) fn refresh_lists(&mut self) {
        self.send(Request::Databases);
        for d in self.expanded.clone() {
            self.ask_lists(d);
        }
    }

    /// The tables of database `d`, its procedures and functions, its triggers.
    pub(crate) fn ask_lists(&mut self, d: String) {
        self.send(Request::Tables(d.clone()));
        self.send(Request::Routines(d.clone()));
        self.send(Request::Triggers(d));
    }

    pub(crate) fn refresh(&mut self) {
        self.refresh_lists();
        if let Some(r) = &self.rows {
            let (d, t, o, order) = (r.db.clone(), r.table.clone(), r.offset, r.order.clone());
            self.load_rows(d, t, o, order);
        }
    }

    pub(crate) fn select_db(&mut self, name: &str) {
        if !self.tables.contains_key(name) {
            self.ask_lists(name.to_owned());
        }
        self.expanded.insert(name.to_owned());
        self.db = Some(name.to_owned());
        self.table = None;
        self.page = Page::Database;
        self.detail = None;
    }

    pub(crate) fn select_table(&mut self, db: &str, table: &str) {
        // Another table: its own query field and search.
        let other = self.table.as_deref() != Some(table) || self.db.as_deref() != Some(db);
        self.db = Some(db.to_owned());
        self.table = Some(table.to_owned());
        if !matches!(self.page, Page::Content | Page::Structure | Page::Triggers) {
            self.page = Page::Content;
        }
        self.detail = None;
        if other {
            self.table_sql.clear();
            self.table_sql_auto.clear();
            self.search.clear();
            self.search_typed.clear();
        }
        self.table_query = false;
        self.load_rows(db.to_owned(), table.to_owned(), 0, None);
        self.send(Request::Structure { db: db.to_owned(), table: table.to_owned() });
    }

    /// How to find row `row` of the page shown: by the table's primary key, or by all its values when it
    /// has none (binary values can't be matched then). None if it can't be told.
    pub(crate) fn row_condition(&self, db_name: &str, table: &str, row: usize) -> Option<String> {
        let rows = self.rows.as_ref().filter(|r| r.db == db_name && r.table == table)?;
        let values = rows.result.rows.get(row)?;
        let keys: Vec<String> = self.structure.as_ref().filter(|(a, b, _)| a == db_name && b == table).map(|(_, _, s)| row_key(s)).unwrap_or_default();
        let by_all = keys.is_empty();
        let d = self.dialect;
        // SQL Server can't compare these with "=".
        let kind = |name: &str| self.structure.as_ref().and_then(|(_, _, s)| s.columns.iter().find(|c| c.first() == Some(&Cell::Text(name.to_owned())))).and_then(|c| match c.get(1) {
            Some(Cell::Text(k)) => Some(k.to_lowercase()),
            _ => None,
        });
        let uncomparable = |name: &str| d.mssql() && kind(name).is_some_and(|k| matches!(k.as_str(), "text" | "ntext" | "image" | "xml") || k.ends_with("(max)") && k.contains("binary"));
        let mut conditions = Vec::new();
        for (i, name) in rows.result.columns.iter().enumerate() {
            if !by_all && !keys.contains(name) {
                continue;
            }
            if by_all && uncomparable(name) {
                continue;
            }
            conditions.push(match &values[i] {
                Cell::Null => format!("{} IS NULL", d.ident(name)),
                Cell::Text(v) => format!("{} = {}", d.ident(name), d.literal(v)),
                Cell::Bytes(_) if by_all => continue,
                Cell::Bytes(_) => return None,
            });
        }
        (!conditions.is_empty()).then(|| format!("({})", conditions.join(" AND ")))
    }

    pub(crate) fn cancel_query(&self) {
        if let Some(conn) = &self.conn {
            conn.cancel_query();
        }
    }

    /// Writes a new value (None: NULL) in cell (row, col) of the content shown, then reloads it.
    /// `back`: the dialog it was typed in, shown again if the change is cancelled.
    pub(crate) fn update_cell(&mut self, db_name: &str, table: &str, row: usize, col: usize, value: Option<String>, back: Option<Box<Dialog>>) {
        let Some(condition) = self.row_condition(db_name, table, row) else { return };
        let Some(rows) = self.rows.as_ref() else { return };
        let Some(column) = rows.result.columns.get(col) else { return };
        let d = self.dialect;
        let new_value = value.map_or_else(|| "NULL".to_owned(), |v| d.literal(&v));
        let sql = if d.mssql() {
            format!("UPDATE TOP (1) {} SET {} = {new_value} WHERE {condition}", d.table(db_name, table), d.ident(column))
        } else {
            format!("UPDATE {} SET {} = {new_value} WHERE {condition} LIMIT 1", d.table(db_name, table), d.ident(column))
        };
        self.change(Change { reload: true, back, ..Change::new(sql, Some(Expect::Cell)) });
    }

    pub(crate) fn new_table_dialog(&mut self, d: &str) {
        let (int, text) = if self.dialect.mssql() { ("INT", "NVARCHAR(255)") } else { ("INT UNSIGNED", "VARCHAR(255)") };
        let id = NewColumn { name: "id".into(), kind: int.into(), nullable: false, default: String::new(), primary: true, auto: true };
        let empty = NewColumn { name: String::new(), kind: text.into(), nullable: true, default: String::new(), primary: false, auto: false };
        self.dialog = Some(Dialog::NewTable { db: d.to_owned(), name: String::new(), columns: vec![id, empty], fresh: true });
    }

    /// A row to add, from the table's columns.
    pub(crate) fn insert_dialog(&mut self, d: &str, tb: &str) {
        let Some((_, _, s)) = self.structure.as_ref().filter(|(a, b, _)| a == d && b == tb) else { return };
        let text = |c: Option<&Cell>| match c {
            Some(Cell::Text(v)) => v.clone(),
            _ => String::new(),
        };
        let fields = s
            .columns
            .iter()
            .map(|c| {
                let nullable = text(c.get(2)) == "YES";
                let has_default = matches!(c.get(4), Some(Cell::Text(_)));
                let extra = text(c.get(5)).to_uppercase();
                // Filled by the server: AUTO_INCREMENT, generated (MySQL), IDENTITY, computed, rowversion (SQL Server).
                let auto = ["AUTO_INCREMENT", "GENERATED", "IDENTITY", "COMPUTED", "ROWVERSION"].iter().any(|k| extra.contains(k));
                let mode = if auto || has_default { FieldMode::Default } else if nullable { FieldMode::Null } else { FieldMode::Value };
                InsertField { name: text(c.first()), kind: text(c.get(1)), mode, text: String::new(), nullable }
            })
            .collect();
        self.dialog = Some(Dialog::Insert(fields));
    }

    /// Asks before deleting the rows ticked.
    pub(crate) fn confirm_delete_rows(&mut self, db_name: &str, table: &str, t: &Strings) {
        let mut rows: Vec<usize> = self.selected.iter().copied().collect();
        rows.sort_unstable();
        let conditions: Vec<String> = rows.iter().filter_map(|r| self.row_condition(db_name, table, *r)).collect();
        if conditions.is_empty() {
            return;
        }
        let (d, n) = (self.dialect, conditions.len());
        let sql = if d.mssql() {
            format!("DELETE TOP ({n}) FROM {} WHERE {}", d.table(db_name, table), conditions.join(" OR "))
        } else {
            format!("DELETE FROM {} WHERE {} LIMIT {n}", d.table(db_name, table), conditions.join(" OR "))
        };
        self.dialog = Some(Dialog::Confirm { sql, db: None, reason: t.db_delete_rows_reason.to_owned(), query: false, expect: Some(Expect::Delete), fk: None });
    }

    pub(crate) fn load_rows(&mut self, db: String, table: String, offset: u64, order: Option<(String, bool)>) {
        self.rows_loading = true;
        if let Some(r) = self.rows.as_mut().filter(|r| r.db == db && r.table == table) {
            r.order = order.clone();
        }
        // Searched in the columns of the rows shown (the table's).
        let columns: Vec<String> = self.rows.as_ref().filter(|r| r.db == db && r.table == table).map(|r| r.result.columns.clone()).unwrap_or_default();
        let search = (!self.search.is_empty()).then(|| (self.search.clone(), columns));
        self.send(Request::Rows { db, table, offset, limit: self.limit, order, search });
    }

    /// Export or import: the options asked first (SQL Server's scripts have none: the file at once).
    pub(crate) fn transfer_dialog(&mut self, db: Option<String>, table: Option<String>, import: bool) {
        if import && self.dialect.mssql() {
            self.wants_file = Some(FileWanted::Import(db));
        } else {
            self.dialog = Some(Dialog::Transfer { db, table, import, gzip: self.gzip, check_fk: self.check_fk });
        }
    }

    /// The file an export of `name` (or only its `table`) is offered to be written to: its name, and
    /// whether compressed (.sql.gz).
    pub(crate) fn export_name(&self, name: &str, table: Option<&str>) -> String {
        let what = table.unwrap_or(name);
        let ext = if self.gzip { "sql.gz" } else { "sql" };
        format!("{what}-{}.{ext}", chrono::Local::now().format("%Y%m%d-%H%M"))
    }

    /// Writes database `name` (or only its `table`) to `path` (.sql.gz: compressed).
    pub(crate) fn export(&mut self, name: &str, table: Option<&str>, path: PathBuf, t: &Strings) {
        let what = table.unwrap_or(name);
        self.start_transfer(t.db_exporting.replace("{db}", what), false);
        self.send(Request::Export { db: name.to_owned(), tables: table.map(|t| vec![t.to_owned()]), path, check_fk: self.check_fk });
    }

    /// Writes the rows of a table to `path` (.csv).
    pub(crate) fn export_csv(&mut self, name: &str, table: &str, path: PathBuf, t: &Strings) {
        self.start_transfer(t.db_exporting.replace("{db}", table), false);
        self.send(Request::ExportCsv { db: name.to_owned(), table: table.to_owned(), path });
    }


    pub(crate) fn import_file(&mut self, db: Option<String>, path: std::path::PathBuf, check_fk: bool, t: &Strings) {
        self.start_transfer(t.db_importing.replace("{file}", &path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()), true);
        self.last_import = Some((db.clone(), path.clone(), check_fk));
        self.send(Request::Import { db, path, check_fk });
    }

    pub(crate) fn start_transfer(&mut self, what: String, import: bool) {
        self.transfer = Some((what, 0.0, String::new()));
        self.transfer_done = None;
        self.transfer_import = import;
        self.transfer_eta = Default::default();
    }

    /// A query's rows written to `path` (.csv).
    pub(crate) fn save_csv(&mut self, result: &QueryResult, path: PathBuf, t: &Strings) {
        let written = std::fs::File::create(&path).and_then(|f| {
            let mut out = std::io::BufWriter::new(f);
            db::write_csv(&mut out, &result.columns, &result.rows)?;
            std::io::Write::flush(&mut out)
        });
        match written {
            Ok(()) => self.notify(format!("✓  {}", t.db_csv_saved.replace("{n}", &result.rows.len().to_string())), false),
            Err(e) => self.error = Some(format!("{} : {e}", path.display())),
        }
    }

    /// Remembers a query run or a change made (the latest first); its entry's id, for its outcome.
    pub(crate) fn remember(&mut self, sql: &str, db: Option<String>, ui: bool) -> Option<u64> {
        if sql.trim().is_empty() {
            return None;
        }
        let entry = history::Entry::new(sql, db, ui);
        let id = entry.id;
        self.history.insert(0, entry);
        self.history.truncate(history::HISTORY_MAX);
        history::save(self.id, &self.history);
        Some(id)
    }

    pub(crate) fn clear_history(&mut self) {
        self.history.clear();
        history::save(self.id, &self.history);
    }

    /// Sends a query typed, remembered with its outcome to come.
    pub(crate) fn send_query(&mut self, db: Option<String>, sql: String) {
        self.running_entry = self.remember(&sql, db.clone(), false).map(|id| (id, Instant::now()));
        self.sql_running = true;
        self.send(Request::Query { db, sql });
    }

    /// Runs the SQL typed in the SQL tab shown, asking first when it destroys a lot.
    pub(crate) fn run_sql(&mut self, t: &Strings) {
        let tab = &self.sql_tabs[self.sql_tab];
        let sql = tab.sql.trim().to_owned();
        self.query_for = Some(tab.id);
        self.run_query(sql, t);
    }

    pub(crate) fn run_query(&mut self, sql: String, t: &Strings) {
        if sql.is_empty() {
            return;
        }
        if let Some(danger) = crate::guard::check(&sql, false) {
            let reason = match danger {
                crate::guard::Danger::DropDatabase => t.guard_drop.to_owned(),
                crate::guard::Danger::EmptyTable => t.guard_table.to_owned(),
                crate::guard::Danger::UpdateAll => t.guard_update.to_owned(),
                crate::guard::Danger::DropTable => t.guard_drop_table.to_owned(),
                crate::guard::Danger::DropColumn => t.guard_drop_column.to_owned(),
                _ => String::new(),
            };
            self.dialog = Some(Dialog::Confirm { sql, db: self.db.clone(), reason, query: true, expect: None, fk: None });
            return;
        }
        self.send_query(self.db.clone(), sql);
    }

    /// Opens the database `name` (now, or once connected).
    pub(crate) fn show_database(&mut self, name: String) {
        self.want_db = Some(name);
    }

    /// Whether it is closed (not connected, nor connecting).
    pub(crate) fn closed(&self) -> bool {
        matches!(self.status, Status::Closed(_))
    }
}

/// What the drawing asks of the view: the actions of its pages and menus, with what used to be done
/// between two egui widgets.
impl DbView {
    /// At each frame, before drawing: a database asked for opened once connected, what the last
    /// changes did told, a table just created or renamed shown.
    pub(crate) fn frame(&mut self, t: &Strings) {
        if matches!(self.status, Status::Ready(_))
            && let Some(name) = self.want_db.take()
        {
            self.select_db(&name);
        }
        if let Some((kind, n)) = self.pending_notice.take() {
            match kind {
                PendingNotice::CellUnchanged => self.notify(format!("⚠  {}", t.db_cell_unchanged), true),
                PendingNotice::Deleted => self.notify(format!("✓  {}", t.db_rows_deleted.replace("{n}", &n.to_string())), false),
                PendingNotice::Inserted => self.notify(format!("✓  {}", t.db_row_inserted.replace("{n}", &n.to_string())), false),
                PendingNotice::NoForeignKeys => self.notify(format!("ⓘ  {}", t.db_orphans_none), false),
                PendingNotice::CodeSaved => self.notify(format!("✓  {}", t.db_code_saved), false),
            }
        }
        if let Some((d, tb)) = self.open_after.take() {
            self.select_table(&d, &tb);
        }
        // A notice that went well goes after 5 s (warnings stay until closed).
        if self.notice.as_ref().is_some_and(|n| !n.warning && n.at.elapsed() > Duration::from_secs(5)) {
            self.notice = None;
        }
    }

    pub(crate) fn ready(&self) -> bool {
        matches!(self.status, Status::Ready(_))
    }

    pub(crate) fn connecting(&self) -> bool {
        matches!(self.status, Status::Connecting)
    }

    /// The databases as listed: the user's first, the system ones after (dimmed).
    pub(crate) fn sorted_databases(&self) -> Vec<DatabaseInfo> {
        let mut dbs = self.databases.clone();
        let dialect = self.dialect;
        dbs.sort_by_key(|d| (system_db(dialect, &d.name), d.name.to_lowercase()));
        dbs
    }

    pub(crate) fn is_system_db(&self, name: &str) -> bool {
        system_db(self.dialect, name)
    }

    /// A database's tables unfolded or folded in the tree.
    pub(crate) fn toggle_db(&mut self, name: &str) {
        if !self.expanded.remove(name) {
            self.expanded.insert(name.to_owned());
            if !self.tables.contains_key(name) {
                self.ask_lists(name.to_owned());
            }
        }
    }

    pub(crate) fn new_database_dialog(&mut self) {
        self.dialog = Some(Dialog::NewDatabase { name: String::new(), fresh: true });
    }

    pub(crate) fn drop_database(&mut self, name: &str, t: &Strings) {
        self.dialog = Some(Dialog::Confirm { sql: format!("DROP DATABASE {}", self.dialect.ident(name)), db: None, reason: t.guard_drop.to_owned(), query: false, expect: None, fk: None });
    }

    pub(crate) fn export_dialog(&mut self, db: String, table: Option<String>) {
        self.transfer_dialog(Some(db), table, false);
    }

    pub(crate) fn import_dialog(&mut self, db: String) {
        self.transfer_dialog(Some(db), None, true);
    }

    pub(crate) fn export_csv_wanted(&mut self, db: String, table: String) {
        self.wants_file = Some(FileWanted::ExportCsv { db, table });
    }

    pub(crate) fn rename_table_dialog(&mut self, db: String, table: String) {
        self.dialog = Some(Dialog::RenameTable { db, old: table.clone(), name: table, fresh: true });
    }

    pub(crate) fn truncate_table(&mut self, db: &str, table: &str, t: &Strings) {
        let q = self.dialect.table(db, table);
        self.dialog = Some(Dialog::Confirm { sql: format!("TRUNCATE TABLE {q}"), db: None, reason: t.guard_table.to_owned(), query: false, expect: None, fk: (!self.dialect.mssql()).then_some(self.check_fk) });
    }

    pub(crate) fn drop_table(&mut self, db: &str, table: &str, view: bool, t: &Strings) {
        let q = self.dialect.table(db, table);
        let what = if view { "VIEW" } else { "TABLE" };
        self.dialog = Some(Dialog::Confirm { sql: format!("DROP {what} {q}"), db: None, reason: t.db_drop_table_reason.to_owned(), query: false, expect: None, fk: (!self.dialect.mssql()).then_some(self.check_fk) });
    }

    /// The rows of `table` that refer to nothing (one query per foreign key, in a SQL tab).
    pub(crate) fn orphans(&mut self, db: &str, table: &str) {
        self.select_table(db, table);
        self.send(Request::ForeignKeys { db: db.to_owned(), table: table.to_owned() });
    }

    /// A page of a database (or of one of its tables).
    pub(crate) fn open_page(&mut self, db: &str, table: Option<&str>, page: Page) {
        match table {
            Some(tb) => self.select_table(db, tb),
            None => self.select_db(db),
        }
        self.page = page;
    }

    /// A new procedure, function or trigger of `db` (a trigger: on `table`), its page shown.
    pub(crate) fn new_object_at(&mut self, db: &str, table: Option<String>, kind: ObjectKind) {
        match &table {
            Some(tb) => self.select_table(db, tb),
            None => self.select_db(db),
        }
        self.page = if kind == ObjectKind::Trigger { Page::Triggers } else { Page::Routines };
        self.new_object(db, table, kind);
    }

    /// The tabs of the right side, with how many triggers and routines there are; the page shown kept
    /// to one of them.
    pub(crate) fn pages(&mut self, t: &Strings) -> Vec<(Page, String)> {
        let counted = |label: &str, n: Option<usize>| match n {
            Some(n) if n > 0 => format!("{label}  {n}"),
            _ => label.to_owned(),
        };
        let triggers = |table: Option<&String>| self.db.as_ref().and_then(|d| self.triggers.get(d)).map(|ts| ts.iter().filter(|x| table.is_none_or(|tb| x.table == *tb)).count());
        let routines = self.db.as_ref().and_then(|d| self.routines.get(d)).map(Vec::len);
        let pages: Vec<(Page, String)> = match (&self.db, &self.table) {
            (Some(_), Some(tb)) => vec![
                (Page::Content, t.db_page_content.to_owned()),
                (Page::Structure, t.db_page_structure.to_owned()),
                (Page::Triggers, counted(t.db_page_triggers, triggers(Some(tb)))),
                (Page::Sql, t.db_page_sql.to_owned()),
            ],
            (Some(_), None) => vec![
                (Page::Database, t.db_page_tables.to_owned()),
                (Page::Routines, counted(t.db_page_routines, routines)),
                (Page::Triggers, counted(t.db_page_triggers, triggers(None))),
                (Page::Sql, t.db_page_sql.to_owned()),
            ],
            _ => vec![(Page::Sql, t.db_page_sql.to_owned())],
        };
        if !pages.iter().any(|(p, _)| *p == self.page) && self.page != Page::Users {
            self.page = pages[0].0;
        }
        pages
    }

    /// Where we are, above the page.
    pub(crate) fn crumb(&self, t: &Strings) -> String {
        match (&self.db, &self.table) {
            _ if self.page == Page::Users => format!("{}  ›  {}", self.name, t.db_users),
            (Some(d), Some(tb)) => format!("{d}  ›  {tb}"),
            (Some(d), None) => d.clone(),
            _ => self.name.clone(),
        }
    }

    /// The last error, with whether a procedure, function or trigger refused is still there.
    pub(crate) fn error_text(&self, t: &Strings) -> Option<String> {
        let e = self.error.clone()?;
        Some(if let Some(rest) = e.strip_prefix(db::RESTORED) {
            format!("{rest}\n{}", t.db_code_restored)
        } else if let Some(rest) = e.strip_prefix(db::LOST) {
            format!("{rest}\n{}", t.db_code_lost)
        } else {
            e
        })
    }

    pub(crate) fn cancel_transfer(&self) {
        if let Some(conn) = &self.conn {
            conn.cancel_transfer();
        }
    }

    /// How the last export or import ended (text, and 0 done, 1 cancelled, 2 failed), and the import to
    /// try again without the foreign key checks when they stopped it.
    pub(crate) fn transfer_end(&self, t: &Strings) -> Option<(String, u8, bool)> {
        let done = self.transfer_done.as_ref()?;
        let (text, kind) = match done {
            Ok(summary) => (format!("✓  {}  ·  {summary}", t.db_transfer_done), 0),
            Err(e) if e == db::CANCELLED => (format!("■  {}", t.db_cancelled), 1),
            Err(e) if self.transfer_import => (format!("✗  {e}\n{}", t.db_import_partial), 2),
            Err(e) => (format!("✗  {e}"), 2),
        };
        let fk_failed = self.transfer_import && matches!(done, Err(e) if e.contains("1452") || e.contains("1451") || e.to_lowercase().contains("foreign key constraint fails"));
        let retry = self.last_import.as_ref().is_some_and(|(_, _, checked)| fk_failed && *checked);
        Some((text, kind, retry))
    }

    pub(crate) fn retry_import_without_fk(&mut self, t: &Strings) {
        if let Some((db, path, _)) = self.last_import.clone() {
            self.check_fk = false;
            self.import_file(db, path, false, t);
        }
    }

    /// A file picked by the window for what was asked (`wants_file`).
    pub(crate) fn file_picked(&mut self, wanted: FileWanted, path: PathBuf, t: &Strings) {
        match wanted {
            FileWanted::Import(db) => self.import_file(db, path, self.check_fk, t),
            FileWanted::Export { db, table } => self.export(&db, table.as_deref(), path, t),
            FileWanted::ExportCsv { db, table } => self.export_csv(&db, &table, path, t),
            FileWanted::SaveCsv(result) => self.save_csv(&result, path, t),
        }
    }

    // Accounts.

    /// The accounts listed once their page is shown.
    pub(crate) fn users_shown(&mut self) {
        if !self.users_asked {
            self.users_asked = true;
            self.send(Request::Users);
        }
    }

    pub(crate) fn reload_users(&self) {
        self.send(Request::Users);
    }

    pub(crate) fn new_user_dialog(&mut self) {
        let database = self.db.clone().unwrap_or_default();
        self.dialog = Some(Dialog::NewUser { user: String::new(), host: "%".into(), password: String::new(), reveal: false, access: Access::Write, database });
    }

    pub(crate) fn pick_user(&mut self, user: String, host: String) {
        self.user = Some((user.clone(), host.clone()));
        self.grants = None;
        self.send(Request::Grants { user, host });
    }

    /// The buttons of the account picked: 0 drop it, 1 revoke all, 2 grant, 3 its password.
    pub(crate) fn user_action(&mut self, action: u8, t: &Strings) {
        let Some((user, host)) = self.user.clone() else { return };
        let acct = db::account(&user, &host);
        self.dialog = Some(match action {
            0 => Dialog::Confirm { sql: format!("DROP USER {acct}"), db: None, reason: t.db_drop_user_reason.to_owned(), query: false, expect: Some(Expect::Users), fk: None },
            1 => Dialog::Confirm { sql: format!("REVOKE ALL PRIVILEGES, GRANT OPTION FROM {acct}"), db: None, reason: t.db_revoke_reason.to_owned(), query: false, expect: Some(Expect::Users), fk: None },
            2 => Dialog::Grant { user, host, access: Access::Write, database: self.db.clone().unwrap_or_default() },
            _ => Dialog::Password { user, host, password: String::new(), reveal: false },
        });
    }

    // A database's tables.

    /// The tables of database `d` searched (its own search; by name or comment), and all of them.
    pub(crate) fn searched_tables(&mut self, d: &str) -> Option<(Vec<TableInfo>, Vec<TableInfo>)> {
        let tables = self.tables.get(d)?.clone();
        if self.table_search.0 != d {
            self.table_search = (d.to_owned(), String::new());
        }
        // Ticks don't follow to another database, and forget tables that are gone.
        if self.ticked.0 != d {
            self.ticked = (d.to_owned(), HashSet::new());
        }
        self.ticked.1.retain(|name| tables.iter().any(|x| &x.name == name));
        let wanted = self.table_search.1.trim().to_lowercase();
        let shown = if wanted.is_empty() { tables.clone() } else { tables.iter().filter(|x| x.name.to_lowercase().contains(&wanted) || x.comment.to_lowercase().contains(&wanted)).cloned().collect() };
        Some((shown, tables))
    }

    /// The tables ticked dropped (or emptied) at once, once confirmed.
    pub(crate) fn drop_ticked(&mut self, drop: bool, t: &Strings) {
        let d = self.ticked.0.clone();
        let Some(full) = self.tables.get(&d) else { return };
        let ticked: Vec<&TableInfo> = full.iter().filter(|x| self.ticked.1.contains(&x.name)).collect();
        let emptied = ticked.iter().filter(|x| !x.view).count();
        let dialect = self.dialect;
        let names = |view: bool| ticked.iter().filter(|x| x.view == view).map(|x| dialect.table(&d, &x.name)).collect::<Vec<_>>();
        let mut statements = Vec::new();
        if drop {
            for (view, what) in [(false, "TABLE"), (true, "VIEW")] {
                let list = names(view);
                if !list.is_empty() {
                    // Some may already be gone (a first try stopped by a foreign key).
                    statements.push(format!("DROP {what} IF EXISTS {}", list.join(", ")));
                }
            }
        } else {
            statements.extend(names(false).into_iter().map(|q| format!("TRUNCATE TABLE {q}")));
        }
        if statements.is_empty() {
            return;
        }
        let n = if drop { ticked.len() } else { emptied };
        let reason = if drop { t.db_drop_tables_reason } else { t.db_truncate_tables_reason }.replace("{n}", &n.to_string());
        self.dialog = Some(Dialog::Confirm { sql: statements.join(";\n"), db: None, reason, query: false, expect: None, fk: (!dialect.mssql()).then_some(self.check_fk) });
    }

    // A table's content.

    /// The query typed above the table run: its result shown instead of the rows.
    pub(crate) fn run_table_sql(&mut self, t: &Strings) {
        if self.sql_running || self.table_sql.trim().is_empty() {
            return;
        }
        self.table_query = true;
        self.query_for = None;
        let sql = self.table_sql.trim().to_owned();
        self.run_query(sql, t);
    }

    /// Another page of the rows (`offset`), sorted by `order`.
    pub(crate) fn go_rows(&mut self, offset: u64) {
        let Some(r) = &self.rows else { return };
        let (d, tb, order) = (r.db.clone(), r.table.clone(), r.order.clone());
        self.load_rows(d, tb, offset, order);
    }

    /// Sorted by `column` (again: the other way).
    pub(crate) fn sort_rows(&mut self, column: String) {
        let Some(r) = &self.rows else { return };
        let asc = !matches!(&r.order, Some((c, true)) if *c == column);
        let (d, tb) = (r.db.clone(), r.table.clone());
        self.load_rows(d, tb, 0, Some((column, asc)));
    }

    pub(crate) fn set_limit(&mut self, n: u64) {
        if self.limit != n {
            self.limit = n;
            self.go_rows(0);
        }
    }

    /// Text searched in the table's columns (empty: the whole table again).
    pub(crate) fn search_rows(&mut self, text: String) {
        self.search = text;
        self.go_rows(0);
    }

    /// A long or multi-line value: edited in a window rather than in its cell.
    pub(crate) fn long_cell(&self, row: usize, col: usize) -> bool {
        self.rows.as_ref().and_then(|r| r.result.rows.get(row)?.get(col).cloned()).is_some_and(|c| matches!(c, Cell::Text(s) if s.contains('\n') || s.chars().count() > 200))
    }

    /// Cell (row, col) edited: in place (binary data stays as it is), or in a window when long.
    pub(crate) fn edit_cell(&mut self, row: usize, col: usize, window: bool) {
        let Some(rows) = &self.rows else { return };
        let Some(value) = rows.result.rows.get(row).and_then(|r| r.get(col)) else { return };
        let text = match value {
            Cell::Bytes(_) => return,
            Cell::Null => String::new(),
            Cell::Text(s) => s.clone(),
        };
        if window || self.long_cell(row, col) {
            self.dialog = Some(Dialog::Cell { row, col, column: rows.result.columns[col].clone(), text });
        } else {
            self.editing = Some(CellEdit { row, col, text, fresh: true });
        }
    }

    /// The cell being edited written (`keep`) or given up.
    pub(crate) fn finish_edit(&mut self, keep: bool) {
        let Some(e) = self.editing.take() else { return };
        if keep && let (Some(d), Some(tb)) = (self.db.clone(), self.table.clone()) {
            self.update_cell(&d, &tb, e.row, e.col, Some(e.text), None);
        }
    }

    pub(crate) fn set_null(&mut self, row: usize, col: usize) {
        if let (Some(d), Some(tb)) = (self.db.clone(), self.table.clone()) {
            self.update_cell(&d, &tb, row, col, None, None);
        }
    }

    pub(crate) fn copy_cell(&mut self, row: usize, col: usize) {
        if let Some(c) = self.rows.as_ref().and_then(|r| r.result.rows.get(row)?.get(col)) {
            self.to_copy = Some(c.text());
        }
    }

    pub(crate) fn delete_ticked_rows(&mut self, t: &Strings) {
        if let (Some(d), Some(tb)) = (self.db.clone(), self.table.clone()) {
            self.confirm_delete_rows(&d, &tb, t);
        }
    }

    pub(crate) fn insert_row_dialog(&mut self) {
        if let (Some(d), Some(tb)) = (self.db.clone(), self.table.clone()) {
            self.insert_dialog(&d, &tb);
        }
    }

    pub(crate) fn table_is_view(&self) -> bool {
        let (Some(d), Some(tb)) = (&self.db, &self.table) else { return false };
        self.tables.get(d).and_then(|ts| ts.iter().find(|x| &x.name == tb)).is_some_and(|x| x.view)
    }

    // A table's structure.

    pub(crate) fn new_column_dialog(&mut self) {
        self.dialog = Some(Dialog::Column(ColumnEdit {
            original: None,
            name: String::new(),
            kind: if self.dialect.mssql() { "NVARCHAR(255)" } else { "VARCHAR(255)" }.into(),
            nullable: true,
            default: String::new(),
            default_null: true,
            default_expr: false,
            extra: String::new(),
            comment: String::new(),
            charset: String::new(),
            collation: String::new(),
        }));
    }

    /// Column `row` of the structure shown changed in a window.
    pub(crate) fn edit_column_dialog(&mut self, row: usize) {
        let Some((_, _, s)) = &self.structure else { return };
        let Some(c) = s.columns.get(row) else { return };
        let text = |c: Option<&Cell>| match c {
            Some(Cell::Text(v)) => v.clone(),
            _ => String::new(),
        };
        let name = text(c.first());
        let default = c.get(4);
        let extra = text(c.get(5));
        let (value, expr) = parse_default(&text(default), &extra);
        self.dialog = Some(Dialog::Column(ColumnEdit {
            original: Some(name.clone()),
            name,
            kind: text(c.get(1)),
            nullable: text(c.get(2)) == "YES",
            default_null: matches!(default, Some(Cell::Null) | None) || text(default) == "NULL",
            default: if value == "NULL" { String::new() } else { value },
            default_expr: expr,
            extra,
            comment: text(c.get(6)),
            charset: text(c.get(7)),
            collation: text(c.get(8)),
        }));
    }

    // The SQL page.

    pub(crate) fn new_sql_tab(&mut self) {
        self.sql_tabs.push(SqlTab::new(self.next_sql_tab));
        self.next_sql_tab += 1;
        self.sql_tab = self.sql_tabs.len() - 1;
    }

    pub(crate) fn close_sql_tab(&mut self, i: usize) {
        if self.sql_tabs.len() < 2 || i >= self.sql_tabs.len() {
            return;
        }
        self.sql_tabs.remove(i);
        if self.sql_tab > i || self.sql_tab >= self.sql_tabs.len() {
            self.sql_tab = self.sql_tab.saturating_sub(1);
        }
    }

    /// The SQL tab shown laid out (only spaces and case change).
    pub(crate) fn format_sql_tab(&mut self) {
        let tab = &mut self.sql_tabs[self.sql_tab];
        if !tab.sql.trim().is_empty() {
            tab.sql = history::format(&tab.sql);
        }
    }

    pub(crate) fn running_here(&self) -> bool {
        self.sql_running && self.query_for == Some(self.sql_tabs[self.sql_tab].id)
    }

    /// The suggestions of a SQL field at byte `cursor`.
    pub(crate) fn complete(&self, sql: &str, cursor: usize, forced: bool, db: Option<&str>) -> Option<complete::Completion> {
        let db = db.or(self.db.as_deref());
        let schema = complete::Schema {
            brackets: self.dialect.mssql(),
            db,
            databases: self.databases.iter().map(|d| d.name.as_str()).collect(),
            tables: &self.tables,
            columns: db.and_then(|d| self.columns.get(d)),
            table: self.table.as_deref(),
        };
        complete::complete(sql, cursor, &schema, forced)
    }

    /// A SQL field typed in: the columns of the database, to complete it.
    pub(crate) fn typing_sql(&mut self) {
        self.want_columns();
    }

    pub(crate) fn save_result_csv(&mut self, result: QueryResult) {
        self.wants_file = Some(FileWanted::SaveCsv(result));
    }

    // The dialogs.

    /// From the window of a column: dropping it, asked again like any destruction.
    pub(crate) fn drop_column(&mut self, t: &Strings) {
        let Some(Dialog::Column(c)) = &self.dialog else { return };
        let Some(column) = c.original.clone() else { return };
        let (d, tb) = (self.db.clone().unwrap_or_default(), self.table.clone().unwrap_or_default());
        let sql = format!("ALTER TABLE {} DROP COLUMN {}", self.dialect.table(&d, &tb), self.dialect.ident(&column));
        self.dialog = Some(Dialog::Confirm { sql, db: None, reason: t.db_drop_column_reason.to_owned(), query: false, expect: None, fk: None });
    }

    /// The SQL a dialog shows as it is filled (a new table, a column, a grant).
    pub(crate) fn dialog_sql(&self) -> Option<String> {
        let dialect = self.dialect;
        match self.dialog.as_ref()? {
            Dialog::NewTable { db: d, name, columns, .. } => Some(create_table_sql(dialect, d, name, columns)),
            Dialog::Column(c) => {
                let (d, tb) = (self.db.clone().unwrap_or_default(), self.table.clone().unwrap_or_default());
                Some(c.sql(dialect, &d, &tb))
            }
            Dialog::Grant { user, host, access, database } => grant_sql(*access, database, user, host),
            _ => None,
        }
    }

    /// A dialog closed: its action done (`ok`), or given up (a change reviewed: back to where it was
    /// made).
    pub(crate) fn dialog_done(&mut self, ok: bool, t: &Strings) {
        let dialect = self.dialect;
        let Some(dialog) = self.dialog.take() else { return };
        if !ok {
            if let Dialog::Review(change) = dialog {
                self.dialog = change.back.map(|b| *b);
            }
            return;
        }
        // Shown again if the change it makes is cancelled.
        let back = Some(Box::new(dialog.clone()));
        match dialog {
            Dialog::Review(change) => self.run_change(change),
            Dialog::Transfer { db, table, import, gzip, check_fk } => {
                // Kept for the next time.
                (self.gzip, self.check_fk) = (gzip, check_fk);
                if import {
                    self.wants_file = Some(FileWanted::Import(db));
                } else if let Some(d) = db {
                    self.wants_file = Some(FileWanted::Export { db: d, table });
                }
            }
            Dialog::Column(c) => {
                let (d, tb) = (self.db.clone().unwrap_or_default(), self.table.clone().unwrap_or_default());
                if !c.name.trim().is_empty() && !c.kind.trim().is_empty() && !c.generated() {
                    // sp_rename works in the table's database.
                    let db = dialect.mssql().then(|| d.clone());
                    self.change(Change { back, db, ..Change::new(c.sql(dialect, &d, &tb), None) });
                }
            }
            Dialog::NewTable { db: d, name, columns, .. } => {
                if !name.trim().is_empty() && columns.iter().any(|c| !c.name.trim().is_empty()) {
                    let expect = Some(Expect::Open(d.clone(), with_schema(dialect, &name)));
                    self.change(Change { back, ..Change::new(create_table_sql(dialect, &d, &name, &columns), expect) });
                }
            }
            Dialog::RenameTable { db: d, old, name, .. } => {
                let name = name.trim().to_owned();
                if !name.is_empty() && name != old {
                    if dialect.mssql() {
                        // The new name stays in the table's schema.
                        let schema = old.split_once('.').map_or("dbo", |(s, _)| s);
                        let bare = name.rsplit('.').next().unwrap_or(&name).to_owned();
                        let sql = format!("EXEC sp_rename {}, {}", dialect.literal(&dialect.local_table(&old)), dialect.literal(&bare));
                        let open = Expect::Open(d.clone(), format!("{schema}.{bare}"));
                        self.change(Change { back, db: Some(d), ..Change::new(sql, Some(open)) });
                    } else {
                        let sql = format!("RENAME TABLE {0}.{1} TO {0}.{2}", db::ident(&d), db::ident(&old), db::ident(&name));
                        self.change(Change { back, ..Change::new(sql, Some(Expect::Open(d, name))) });
                    }
                }
            }
            Dialog::Insert(fields) => {
                if let (Some(d), Some(tb)) = (self.db.clone(), self.table.clone()) {
                    self.change(Change { reload: true, back, ..Change::new(insert_sql(dialect, &d, &tb, &fields), Some(Expect::Insert)) });
                }
            }
            Dialog::Cell { row, col, text, .. } => {
                if let (Some(d), Some(tb)) = (self.db.clone(), self.table.clone()) {
                    self.update_cell(&d, &tb, row, col, Some(text), back);
                }
            }
            Dialog::NewUser { user, host, password, access, database, .. } => {
                let (user, host) = (user.trim().to_owned(), if host.trim().is_empty() { "%".to_owned() } else { host.trim().to_owned() });
                if !user.is_empty() {
                    let mut sql = format!("CREATE USER {} IDENTIFIED BY {}", db::account(&user, &host), db::literal(&password));
                    if let Some(grant) = grant_sql(access, &database, &user, &host) {
                        sql.push_str(";\n");
                        sql.push_str(&grant);
                    }
                    self.change(Change { select_user: Some((user, host)), back, ..Change::new(sql, Some(Expect::Users)) });
                }
            }
            Dialog::Password { user, host, password, .. } => {
                let sql = format!("ALTER USER {} IDENTIFIED BY {}", db::account(&user, &host), db::literal(&password));
                self.change(Change { back, ..Change::new(sql, Some(Expect::Users)) });
            }
            Dialog::Grant { user, host, access, database } => {
                if let Some(sql) = grant_sql(access, &database, &user, &host) {
                    self.change(Change { back, ..Change::new(sql, Some(Expect::Users)) });
                }
            }
            Dialog::NewDatabase { name, .. } => {
                let name = name.trim();
                if !name.is_empty() {
                    let sql = if dialect.mssql() { format!("CREATE DATABASE {}", dialect.ident(name)) } else { format!("CREATE DATABASE {} CHARACTER SET utf8mb4 COLLATE utf8mb4_unicode_ci", db::ident(name)) };
                    self.change(Change { back, ..Change::new(sql, None) });
                }
            }
            Dialog::Confirm { sql, db, query, expect, fk, .. } => {
                if matches!(expect, Some(Expect::Dropped { .. })) {
                    self.exec(db, sql, expect);
                } else if query {
                    self.send_query(db, sql);
                } else {
                    // What was just removed is no longer selected.
                    if sql.starts_with("DROP DATABASE") {
                        self.db = None;
                        self.table = None;
                    } else if sql.starts_with("DROP") || sql.contains("\nDROP ") {
                        self.table = None;
                    }
                    let reload = self.rows.as_ref().map(|r| (r.db.clone(), r.table.clone(), r.offset, r.order.clone()));
                    let keep_rows = sql.starts_with("DELETE FROM") || sql.starts_with("DELETE TOP") || sql.starts_with("TRUNCATE") || sql.contains("\nTRUNCATE ");
                    if !keep_rows {
                        self.rows = None;
                    }
                    // Tables that refer to each other: MySQL refuses to drop or empty them unless the
                    // checks are off (for this session only; db.rs turns them back on even on failure).
                    let sql = if fk == Some(false) { format!("SET FOREIGN_KEY_CHECKS = 0;\n{sql};\nSET FOREIGN_KEY_CHECKS = 1") } else { sql };
                    self.exec(db, sql, expect);
                    if let (true, Some((d, tb, _, order))) = (keep_rows, reload) {
                        self.load_rows(d, tb, 0, order);
                    }
                }
            }
        }
        let _ = t;
    }
}

/// "12", "3,4 k", "1,2 M".
pub(crate) fn short_count(n: u64) -> String {
    match n {
        0..1000 => n.to_string(),
        1000..1_000_000 => format!("{:.1} k", n as f64 / 1000.0),
        _ => format!("{:.1} M", n as f64 / 1_000_000.0),
    }
}

pub(crate) fn format_size(bytes: u64, t: &Strings) -> String {
    let units = [t.unit_b, t.unit_kb, t.unit_mb, t.unit_gb, t.unit_tb];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < units.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    let text = if unit == 0 { bytes.to_string() } else { format!("{value:.1}") };
    let text = if t.decimal_comma { text.replace('.', ",") } else { text };
    format!("{text} {}", units[unit])
}

#[cfg(test)]
mod tests {
    use super::*;

    const MYSQL: Dialect = Dialect(crate::config::Engine::Mysql);
    const MSSQL: Dialect = Dialect(crate::config::Engine::Sqlserver);

    #[test]
    fn writes_column_changes() {
        let column = |name: &str, kind: &str, default: &str, extra: &str| {
            let (default, default_expr) = parse_default(default, extra);
            ColumnEdit { original: Some(name.into()), name: name.into(), kind: kind.into(), nullable: false, default, default_null: false, default_expr, extra: extra.into(), comment: String::new(), charset: String::new(), collation: String::new() }
        };
        let mut c = column("nom", "VARCHAR(100)", "'x''y'", "");
        c.name = "name".into();
        c.charset = "latin1".into();
        c.collation = "latin1_swedish_ci".into();
        c.comment = "Nom d'usage".into();
        assert_eq!(c.sql(MYSQL, "app", "users"), "ALTER TABLE `app`.`users` CHANGE COLUMN `nom` `name` VARCHAR(100) CHARACTER SET latin1 COLLATE latin1_swedish_ci NOT NULL DEFAULT 'x''y' COMMENT 'Nom d''usage'");
        c.original = None;
        c.nullable = true;
        c.default_null = true;
        c.kind = "INT".into();
        c.comment.clear();
        assert_eq!(c.sql(MYSQL, "app", "users"), "ALTER TABLE `app`.`users` ADD COLUMN `name` INT NULL DEFAULT NULL");
        let id = column("id", "int(11)", "", "auto_increment");
        assert_eq!(id.sql(MYSQL, "app", "users"), "ALTER TABLE `app`.`users` CHANGE COLUMN `id` `id` int(11) NOT NULL AUTO_INCREMENT");
        // MariaDB and MySQL spell expressions differently; both stay expressions.
        let ts = column("at", "TIMESTAMP(3)", "current_timestamp(3)", "on update current_timestamp(3)");
        assert_eq!(ts.sql(MYSQL, "a", "b"), "ALTER TABLE `a`.`b` CHANGE COLUMN `at` `at` TIMESTAMP(3) NOT NULL DEFAULT current_timestamp(3) ON UPDATE CURRENT_TIMESTAMP(3)");
        let mysql = column("at", "datetime", "CURRENT_TIMESTAMP", "DEFAULT_GENERATED");
        assert_eq!(mysql.sql(MYSQL, "a", "b"), "ALTER TABLE `a`.`b` CHANGE COLUMN `at` `at` datetime NOT NULL DEFAULT CURRENT_TIMESTAMP");
        let uuid = column("u", "char(36)", "uuid()", "");
        assert!(uuid.default_expr);
        assert!(column("g", "int", "", "VIRTUAL GENERATED").generated());
    }

    #[test]
    fn writes_sql_server_changes() {
        let mut c = ColumnEdit { original: Some("nom".into()), name: "name".into(), kind: "nvarchar(100)".into(), nullable: false, default: String::new(), default_null: false, default_expr: false, extra: String::new(), comment: String::new(), charset: String::new(), collation: "French_CI_AS".into() };
        assert_eq!(c.sql(MSSQL, "app", "sales.users"), "ALTER TABLE [app].[sales].[users] ALTER COLUMN [nom] nvarchar(100) COLLATE French_CI_AS NOT NULL;\nEXEC sp_rename N'[sales].[users].[nom]', N'name', 'COLUMN'");
        c.original = None;
        c.nullable = true;
        c.default = "x'y".into();
        assert_eq!(c.sql(MSSQL, "app", "users"), "ALTER TABLE [app].[dbo].[users] ADD [name] nvarchar(100) NULL DEFAULT N'x''y'");
        let id = NewColumn { name: "id".into(), kind: "INT".into(), nullable: false, default: String::new(), primary: true, auto: true };
        let label = NewColumn { name: "label".into(), kind: "NVARCHAR(255)".into(), nullable: true, default: "a\\b".into(), primary: false, auto: false };
        assert_eq!(create_table_sql(MSSQL, "app", "items", &[id, label]), "CREATE TABLE [app].[dbo].[items] (\n  [id] INT IDENTITY(1,1) NOT NULL,\n  [label] NVARCHAR(255) NULL DEFAULT N'a\\b',\n  PRIMARY KEY ([id])\n)");
        let field = |name: &str, mode: FieldMode, text: &str| InsertField { name: name.into(), kind: String::new(), mode, text: text.into(), nullable: true };
        assert_eq!(insert_sql(MSSQL, "app", "dbo.items", &[field("id", FieldMode::Default, ""), field("label", FieldMode::Value, "é"), field("n", FieldMode::Null, "")]), "INSERT INTO [app].[dbo].[items] ([label], [n]) VALUES (N'é', NULL)");
        assert_eq!(insert_sql(MSSQL, "app", "dbo.items", &[field("id", FieldMode::Default, "")]), "INSERT INTO [app].[dbo].[items] DEFAULT VALUES");
        assert_eq!(with_schema(MSSQL, "items"), "dbo.items");
        assert_eq!(with_schema(MYSQL, "items"), "items");
    }
}

