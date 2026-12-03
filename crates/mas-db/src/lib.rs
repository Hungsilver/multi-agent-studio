//! Database module (PostgreSQL). Port of v1 `postgres-workspace.ts`.
//!
//! Saved passwords live in the OS credential store; the UI only keeps an
//! opaque `kr:<id>` handle bound to host/port/user/ssl.

use std::sync::Arc;
use std::time::{Duration, Instant};

use mas_core::{fail, route, AppError, Ctx, Module, Result, Router};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use futures::StreamExt;
use tokio::sync::Mutex;
use tokio_postgres::{Client, SimpleQueryMessage};

const MAX_RESULTS: usize = 20;
const MAX_CELL: usize = 8192;
const MAX_CHARS: i64 = 1_000_000;
const PREVIEW: usize = 100;

#[derive(Debug, Clone, Deserialize)]
pub struct ConnInput {
    pub host: String,
    pub port: i64,
    pub database: String,
    pub user: String,
    #[serde(default)]
    pub password: String,
    pub ssl: bool,
}

fn require(v: &str, label: &str, max: usize) -> Result<()> {
    if v.trim().is_empty() || v.chars().count() > max || v.contains('\0') {
        fail!("INVALID_INPUT", "{label} không hợp lệ.");
    }
    Ok(())
}

impl ConnInput {
    pub fn validate(mut self) -> Result<Self> {
        if !(1..=65535).contains(&self.port) {
            fail!("INVALID_INPUT", "Port PostgreSQL phải từ 1 đến 65535.");
        }
        if self.password.len() > 8192 || self.password.contains('\0') {
            fail!("INVALID_INPUT", "Thông tin xác thực không hợp lệ.");
        }
        require(&self.host, "Host", 255)?;
        require(&self.database, "Tên database", 255)?;
        require(&self.user, "Người dùng", 255)?;
        self.host = self.host.trim().into();
        Ok(self)
    }
    fn scope(&self) -> String {
        serde_json::to_string(&json!([self.host, self.port, self.user, self.ssl])).unwrap()
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QueryResult {
    pub command: String,
    pub row_count: Option<u64>,
    pub columns: Vec<String>,
    pub rows: Vec<Vec<Option<String>>>,
    pub truncated: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QueryResponse {
    pub results: Vec<QueryResult>,
    pub elapsed_ms: u64,
    pub omitted_results: usize,
}

/// Folds simple-query messages into display-safe result sets one at a time, so
/// rows past the display budget are dropped as they arrive instead of buffered.
struct Collector {
    results: Vec<QueryResult>,
    cur: Option<QueryResult>,
    budget: i64,
    total: usize,
    max_rows: usize,
}

impl Collector {
    fn new(max_rows: usize) -> Self {
        Self { results: Vec::new(), cur: None, budget: MAX_CHARS, total: 0, max_rows }
    }

    fn finish(self, started: Instant) -> QueryResponse {
        QueryResponse { omitted_results: self.total.saturating_sub(self.results.len()), results: self.results, elapsed_ms: started.elapsed().as_millis() as u64 }
    }

    fn push(&mut self, m: SimpleQueryMessage) {
        let Self { results, cur, budget, total, max_rows } = self;
        let max_rows = *max_rows;
        match m {
            SimpleQueryMessage::RowDescription(cols) => {
                *cur = Some(QueryResult { command: "SELECT".into(), row_count: None, columns: cols.iter().map(|c| c.name().to_string()).collect(), rows: vec![], truncated: false });
            }
            SimpleQueryMessage::Row(row) => {
                let r = cur.get_or_insert_with(|| QueryResult {
                    command: "SELECT".into(),
                    row_count: None,
                    columns: row.columns().iter().map(|c| c.name().to_string()).collect(),
                    rows: vec![],
                    truncated: false,
                });
                if r.rows.len() >= max_rows || *budget <= 0 {
                    r.truncated = true;
                    return;
                }
                let mut cells = Vec::with_capacity(row.len());
                for i in 0..row.len() {
                    cells.push(row.get(i).map(|v| {
                        if v.chars().count() > MAX_CELL {
                            r.truncated = true;
                            format!("{}…", v.chars().take(MAX_CELL).collect::<String>())
                        } else {
                            v.to_string()
                        }
                    }));
                }
                *budget -= cells.iter().map(|c| c.as_ref().map(|s| s.len()).unwrap_or(0) as i64 + 8).sum::<i64>();
                if *budget < 0 {
                    r.truncated = true;
                    return;
                }
                r.rows.push(cells);
            }
            SimpleQueryMessage::CommandComplete(n) => {
                *total += 1;
                let mut r = cur.take().unwrap_or(QueryResult { command: "OK".into(), row_count: None, columns: vec![], rows: vec![], truncated: false });
                r.row_count = Some(n);
                if results.len() < MAX_RESULTS {
                    results.push(r);
                }
            }
            _ => {}
        }
    }
}

/// Whether the current session may be replaced. `probe` is `now() = statement_timestamp()`
/// (true outside a transaction block) or the error code it failed with.
fn switch_guard(probe: std::result::Result<bool, Option<tokio_postgres::error::SqlState>>) -> Result<()> {
    match probe {
        Ok(true) => Ok(()),
        Ok(false) => fail!("TX_OPEN", "Phiên hiện tại còn transaction chưa kết thúc. Hãy COMMIT hoặc ROLLBACK trước khi chuyển database."),
        Err(Some(code)) if code == tokio_postgres::error::SqlState::IN_FAILED_SQL_TRANSACTION => {
            fail!("TX_OPEN", "Phiên hiện tại có transaction đang lỗi. Hãy ROLLBACK trước khi chuyển database.")
        }
        // Connection already gone: nothing uncommitted can survive it, replacing is safe.
        Err(_) => Ok(()),
    }
}

fn tls_verify_failed(err: &str) -> bool {
    let e = err.to_lowercase();
    ["certificate", "cert_", "untrusted", "hostname mismatch", "0x800b0109", "0x800b010f"].iter().any(|k| e.contains(k))
}

fn quote_ident(s: &str) -> String {
    format!("\"{}\"", s.replace('"', "\"\""))
}

struct Session {
    id: String,
    client: Client,
}

pub struct DbModule {
    ctx: Arc<Ctx>,
    session: Mutex<Option<Session>>,
}

impl DbModule {
    pub fn new(ctx: Arc<Ctx>) -> Arc<Self> {
        Arc::new(Self { ctx, session: Mutex::new(None) })
    }

    async fn resolve(&self, input: Value, credential: Option<String>) -> Result<ConnInput> {
        let mut c: ConnInput = serde_json::from_value(input).map_err(|_| AppError::invalid("Thông tin kết nối không hợp lệ."))?;
        c = c.validate()?;
        if !c.password.is_empty() {
            return Ok(c);
        }
        let Some(cred) = credential else { return Ok(c) };
        let bad = || AppError::new("CREDENTIAL", "Không dùng được mật khẩu đã lưu cho kết nối này. Hãy nhập lại mật khẩu.");
        let key = cred.strip_prefix("kr:").filter(|k| k.len() <= 64 && k.chars().all(|ch| ch.is_ascii_hexdigit() || ch == '-')).ok_or_else(bad)?;
        let raw = self.ctx.secrets.get(&format!("postgres:{key}")).await?.ok_or_else(bad)?;
        let stored: Value = serde_json::from_str(&raw).map_err(|_| bad())?;
        if stored["scope"].as_str() != Some(&c.scope()) {
            return Err(bad());
        }
        c.password = stored["password"].as_str().unwrap_or("").into();
        Ok(c)
    }

    async fn open(c: &ConnInput) -> Result<Client> {
        let mut cfg = tokio_postgres::Config::new();
        cfg.host(&c.host)
            .port(c.port as u16)
            .dbname(&c.database)
            .user(&c.user)
            .password(&c.password)
            .application_name("Multi-Agent Studio")
            .connect_timeout(Duration::from_secs(8))
            .keepalives(true)
            .options("-c statement_timeout=30000 -c idle_in_transaction_session_timeout=120000");
        let map_err = |e: tokio_postgres::Error| {
            let s = e.to_string();
            if s.to_lowercase().contains("refused") || s.contains("10061") {
                let local = ["localhost", "127.0.0.1", "::1"].contains(&c.host.to_lowercase().as_str());
                AppError::new(
                    "CONNECTION_REFUSED",
                    if local {
                        format!("Không có máy chủ PostgreSQL phản hồi ở {}:{}. Kiểm tra đã cài và khởi động PostgreSQL hoặc container, rồi đối chiếu port.", c.host, c.port)
                    } else {
                        format!("Máy chủ {}:{} từ chối kết nối. Kiểm tra host, port và dịch vụ PostgreSQL.", c.host, c.port)
                    },
                )
            } else if c.ssl && tls_verify_failed(&s) {
                // URL modes require/verify-ca/verify-full all map to full verification here.
                AppError::new("TLS_VERIFY", format!("Không xác thực được chứng chỉ TLS của máy chủ: {s}. App luôn kiểm tra chứng chỉ và hostname (tương đương sslmode=verify-full); với chứng chỉ tự ký, hãy cài CA của máy chủ vào Windows hoặc tắt SSL nếu mạng tin cậy."))
            } else {
                AppError::new("POSTGRES", s)
            }
        };
        if c.ssl {
            cfg.ssl_mode(tokio_postgres::config::SslMode::Require);
            let tls = native_tls::TlsConnector::new().map_err(|e| AppError::new("TLS", e.to_string()))?;
            let (client, conn) = cfg.connect(postgres_native_tls::MakeTlsConnector::new(tls)).await.map_err(map_err)?;
            tokio::spawn(async move {
                let _ = conn.await;
            });
            Ok(client)
        } else {
            let (client, conn) = cfg.connect(tokio_postgres::NoTls).await.map_err(map_err)?;
            tokio::spawn(async move {
                let _ = conn.await;
            });
            Ok(client)
        }
    }

    async fn connect(&self, c: ConnInput, replace: Option<String>) -> Result<Value> {
        let mut guard = self.session.lock().await;
        match (&*guard, &replace) {
            (Some(s), Some(r)) if &s.id != r => fail!("BUSY", "Hãy đợi thao tác hiện tại hoàn tất hoặc ngắt kết nối trước."),
            (Some(_), None) => fail!("BUSY", "Hãy đợi thao tác hiện tại hoàn tất hoặc ngắt kết nối trước."),
            (None, Some(_)) => fail!("CLOSED", "Kết nối PostgreSQL đã đóng."),
            _ => {}
        }
        if let Some(old) = &*guard {
            // Dropping the old client would roll back uncommitted work, so probe it first.
            let probe = match old.client.simple_query("SELECT now() = statement_timestamp()").await {
                Ok(msgs) => Ok(msgs.iter().any(|m| matches!(m, SimpleQueryMessage::Row(r) if r.get(0) == Some("t")))),
                Err(e) => Err(e.code().cloned()),
            };
            switch_guard(probe)?;
        }
        let client = Self::open(&c).await?;
        let id = mas_core::new_id();
        *guard = Some(Session { id: id.clone(), client });
        Ok(json!({ "id": id, "host": c.host, "port": c.port, "database": c.database, "user": c.user, "ssl": c.ssl }))
    }

    async fn with<T>(&self, id: &str, f: impl AsyncFnOnce(&Client) -> Result<T>) -> Result<T> {
        let guard = self.session.try_lock().map_err(|_| AppError::new("BUSY", "PostgreSQL đang xử lý một thao tác khác."))?;
        match &*guard {
            Some(s) if s.id == id => f(&s.client).await,
            _ => Err(AppError::new("CLOSED", "Kết nối PostgreSQL đã đóng. Hãy kết nối lại.")),
        }
    }

    async fn run_sql(client: &Client, sql: &str, max_rows: usize) -> Result<QueryResponse> {
        let started = Instant::now();
        let pg = |e: tokio_postgres::Error| AppError::new("POSTGRES", e.as_db_error().map(|d| d.message().to_string()).unwrap_or_else(|| e.to_string()));
        let stream = client.simple_query_raw(sql).await.map_err(pg)?;
        futures::pin_mut!(stream);
        let mut out = Collector::new(max_rows);
        // Drain to the end even past the budget so the connection stays in sync for the next query.
        while let Some(m) = stream.next().await {
            out.push(m.map_err(pg)?);
        }
        Ok(out.finish(started))
    }
}

#[mas_core::async_trait]
impl Module for DbModule {
    fn id(&self) -> &'static str {
        "db"
    }
    fn routes(self: Arc<Self>, r: &mut Router) {
        let s = self;
        route!(r, s, "connectPostgres", |m, a| {
            let c = m.resolve(a.get(0)?, a.opt(1)?).await?;
            m.connect(c, a.opt(2)?).await
        });
        route!(r, s, "testPostgres", |m, a| {
            let c = m.resolve(a.get(0)?, a.opt(1)?).await?;
            DbModule::open(&c).await.map(|_| ())
        });
        route!(r, s, "sealPostgresPassword", |m, a| {
            let c = m.resolve(a.get(0)?, a.opt(1)?).await?;
            if c.password.is_empty() {
                return Ok(None);
            }
            let key = uuid::Uuid::new_v4().to_string();
            m.ctx.secrets.set(&format!("postgres:{key}"), &json!({ "scope": c.scope(), "password": c.password }).to_string()).await?;
            Ok(Some(format!("kr:{key}")))
        });
        route!(r, s, "revealPostgresPassword", |m, a| Ok(m.resolve(a.get(0)?, a.opt(1)?).await?.password));
        route!(r, s, "listPostgresDatabases", |m, a| {
            m.with(&a.get::<String>(0)?, async |c| {
                let rows = c
                    .query("SELECT datname FROM pg_catalog.pg_database WHERE datallowconn AND NOT datistemplate AND pg_catalog.has_database_privilege(oid, 'CONNECT') ORDER BY datname", &[])
                    .await
                    .map_err(|e| AppError::new("POSTGRES", e.to_string()))?;
                Ok(rows.iter().map(|r| r.get::<_, String>(0)).collect::<Vec<_>>())
            })
            .await
        });
        route!(r, s, "disconnectPostgres", |m, a| {
            let id: String = a.get(0)?;
            let mut g = m.session.lock().await;
            if g.as_ref().map(|s| s.id == id).unwrap_or(false) {
                *g = None;
            }
            Ok(())
        });
        route!(r, s, "listPostgresRelations", |m, a| {
            m.with(&a.get::<String>(0)?, async |c| {
                let rows = c
                    .query(
                        "SELECT n.nspname, c.relname, CASE c.relkind WHEN 'v' THEN 'view' WHEN 'm' THEN 'materialized view' WHEN 'f' THEN 'foreign table' ELSE 'table' END
                         FROM pg_catalog.pg_class c JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace
                         WHERE c.relkind IN ('r','p','v','m','f') AND n.nspname !~ '^pg_' AND n.nspname <> 'information_schema'
                           AND pg_catalog.has_schema_privilege(n.oid, 'USAGE') ORDER BY n.nspname, c.relname",
                        &[],
                    )
                    .await
                    .map_err(|e| AppError::new("POSTGRES", e.to_string()))?;
                Ok(rows.iter().map(|r| json!({ "schema": r.get::<_, String>(0), "name": r.get::<_, String>(1), "kind": r.get::<_, String>(2) })).collect::<Vec<_>>())
            })
            .await
        });
        route!(r, s, "inspectPostgresRelation", |m, a| {
            let (id, schema, rel, mode): (String, String, String, String) = (a.get(0)?, a.get(1)?, a.get(2)?, a.get(3)?);
            require(&schema, "Schema", 255)?;
            require(&rel, "Tên bảng", 255)?;
            let sql = match mode.as_str() {
                "data" => format!("SELECT * FROM {}.{} LIMIT {}", quote_ident(&schema), quote_ident(&rel), PREVIEW + 1),
                "columns" => format!(
                    "SELECT a.attname AS \"Column\", pg_catalog.format_type(a.atttypid, a.atttypmod) AS \"Type\", NOT a.attnotnull AS \"Nullable\",
                       pg_catalog.pg_get_expr(d.adbin, d.adrelid) AS \"Default\"
                     FROM pg_catalog.pg_attribute a JOIN pg_catalog.pg_class c ON c.oid = a.attrelid
                     JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace
                     LEFT JOIN pg_catalog.pg_attrdef d ON d.adrelid = a.attrelid AND d.adnum = a.attnum
                     WHERE n.nspname = {} AND c.relname = {} AND a.attnum > 0 AND NOT a.attisdropped ORDER BY a.attnum",
                    quote_lit(&schema),
                    quote_lit(&rel)
                ),
                _ => fail!("INVALID_INPUT", "Chế độ xem bảng không hợp lệ."),
            };
            let max = if mode == "data" { PREVIEW } else { 500 };
            let mut res = m.with(&id, async |c| DbModule::run_sql(c, &sql, max).await).await?;
            if mode == "data" {
                // The preview runs with LIMIT PREVIEW+1, so its count is not the table size.
                res.results.iter_mut().for_each(|r| r.row_count = None);
            }
            Ok(res)
        });
        route!(r, s, "queryPostgres", |m, a| {
            let (id, sql): (String, String) = (a.get(0)?, a.get(1)?);
            require(&sql, "Câu SQL", 250_000)?;
            m.with(&id, async |c| DbModule::run_sql(c, &sql, 500).await).await
        });
    }

    async fn shutdown(&self) {
        *self.session.lock().await = None;
    }
}

fn quote_lit(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validation_and_quoting() {
        let ok = ConnInput { host: " db ".into(), port: 5432, database: "x".into(), user: "u".into(), password: String::new(), ssl: false }.validate().unwrap();
        assert_eq!(ok.host, "db");
        assert!(ConnInput { port: 0, ..ok.clone() }.validate().is_err());
        assert!(ConnInput { user: "".into(), ..ok.clone() }.validate().is_err());
        assert_eq!(quote_ident("we\"ird"), "\"we\"\"ird\"");
        assert_eq!(quote_lit("o'k"), "'o''k'");
    }

    #[test]
    fn switch_blocked_while_transaction_open_or_failed() {
        use tokio_postgres::error::SqlState;
        assert!(switch_guard(Ok(true)).is_ok(), "idle session");
        assert_eq!(switch_guard(Ok(false)).unwrap_err().code, "TX_OPEN");
        assert_eq!(switch_guard(Err(Some(SqlState::IN_FAILED_SQL_TRANSACTION))).unwrap_err().code, "TX_OPEN");
        assert!(switch_guard(Err(None)).is_ok(), "dead connection");
    }

    #[test]
    fn collector_caps_result_sets() {
        let mut c = Collector::new(10);
        for n in 0..(MAX_RESULTS as u64 + 5) {
            c.push(SimpleQueryMessage::CommandComplete(n));
        }
        let r = c.finish(Instant::now());
        assert_eq!(r.results.len(), MAX_RESULTS);
        assert_eq!(r.omitted_results, 5);
        assert_eq!(r.results[3].row_count, Some(3));
    }

    #[tokio::test]
    async fn sealed_password_is_scope_bound() {
        let ctx = Ctx::for_tests();
        let m = DbModule::new(ctx.clone());
        ctx.secrets.set("postgres:abc", &json!({ "scope": serde_json::to_string(&json!(["h", 5432, "u", false])).unwrap(), "password": "pw" }).to_string()).await.unwrap();
        let input = json!({ "host": "h", "port": 5432, "database": "d", "user": "u", "password": "", "ssl": false });
        assert_eq!(m.resolve(input.clone(), Some("kr:abc".into())).await.unwrap().password, "pw");
        let other = json!({ "host": "other", "port": 5432, "database": "d", "user": "u", "password": "", "ssl": false });
        assert_eq!(m.resolve(other, Some("kr:abc".into())).await.unwrap_err().code, "CREDENTIAL");
        assert!(m.resolve(input, Some("kr:../x".into())).await.is_err());
    }
}
