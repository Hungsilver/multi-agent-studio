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
    /// "idle" | "open" | "failed" after the statements ran, so the UI can warn
    /// about uncommitted work. None when it could not be determined.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub transaction: Option<&'static str>,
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
        QueryResponse { omitted_results: self.total.saturating_sub(self.results.len()), results: self.results, elapsed_ms: started.elapsed().as_millis() as u64, transaction: None }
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

/// `now() = statement_timestamp()` is true outside a transaction block; inside
/// a failed one every query errors with 25P02.
async fn probe_tx(c: &Client) -> std::result::Result<bool, Option<tokio_postgres::error::SqlState>> {
    match c.simple_query("SELECT now() = statement_timestamp()").await {
        Ok(msgs) => Ok(msgs.iter().any(|m| matches!(m, SimpleQueryMessage::Row(r) if r.get(0) == Some("t")))),
        Err(e) => Err(e.code().cloned()),
    }
}

fn tx_label(probe: std::result::Result<bool, Option<tokio_postgres::error::SqlState>>) -> Option<&'static str> {
    match probe {
        Ok(true) => Some("idle"),
        Ok(false) => Some("open"),
        Err(Some(code)) if code == tokio_postgres::error::SqlState::IN_FAILED_SQL_TRANSACTION => Some("failed"),
        Err(_) => None,
    }
}

/// Readable text for a driver error. `Display` on a server error is just "db error";
/// the message (plus detail/hint) and the source chain carry the actual reason.
fn pg_text(e: &tokio_postgres::Error) -> String {
    if let Some(d) = e.as_db_error() {
        let mut s = d.message().to_string();
        if let Some(detail) = d.detail() {
            s.push_str(&format!("\n{detail}"));
        }
        if let Some(hint) = d.hint() {
            s.push_str(&format!("\nGợi ý: {hint}"));
        }
        return s;
    }
    let mut s = e.to_string();
    let mut src = std::error::Error::source(e);
    while let Some(cause) = src {
        s.push_str(&format!(": {cause}"));
        src = cause.source();
    }
    s
}

/// `kr:<uuid>` handle -> keyring key, rejecting anything that could address another entry.
fn cred_key(cred: &str) -> Option<&str> {
    cred.strip_prefix("kr:").filter(|k| !k.is_empty() && k.len() <= 64 && k.chars().all(|ch| ch.is_ascii_hexdigit() || ch == '-'))
}

fn lost() -> AppError {
    AppError::new("CLOSED", "Mất kết nối tới máy chủ PostgreSQL (máy chủ tắt hoặc mạng gián đoạn). Hãy kết nối lại.")
}

fn busy() -> AppError {
    AppError::new("BUSY", "Kết nối này đang chạy một câu lệnh khác. Đợi xong hoặc bấm Dừng.")
}

fn tls_verify_failed(err: &str) -> bool {
    let e = err.to_lowercase();
    ["certificate", "cert_", "untrusted", "hostname mismatch", "0x800b0109", "0x800b010f"].iter().any(|k| e.contains(k))
}

fn quote_ident(s: &str) -> String {
    format!("\"{}\"", s.replace('"', "\"\""))
}

/// How many connections may be open at once (each is a real server backend).
const MAX_CONNECTIONS: usize = 10;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnInfo {
    pub id: String,
    pub host: String,
    pub port: i64,
    pub database: String,
    pub user: String,
    pub ssl: bool,
}

impl ConnInfo {
    fn of(id: &str, c: &ConnInput) -> Self {
        Self { id: id.into(), host: c.host.clone(), port: c.port, database: c.database.clone(), user: c.user.clone(), ssl: c.ssl }
    }
}

/// One open connection. The client sits behind its own lock so a slow query
/// only blocks that connection; info and cancel token sit outside it so the
/// list and "stop" keep working while a query runs.
struct Conn {
    /// Resolved input incl. password: lets the core switch database without the
    /// UI ever holding the password. Lives in memory only, never persisted.
    session: Mutex<(ConnInput, Client)>,
    info: parking_lot::Mutex<ConnInfo>,
    cancel: parking_lot::Mutex<tokio_postgres::CancelToken>,
}

pub struct DbModule {
    ctx: Arc<Ctx>,
    conns: parking_lot::Mutex<std::collections::HashMap<String, Arc<Conn>>>,
}

impl DbModule {
    pub fn new(ctx: Arc<Ctx>) -> Arc<Self> {
        Arc::new(Self { ctx, conns: Default::default() })
    }

    async fn resolve(&self, input: Value, credential: Option<String>) -> Result<ConnInput> {
        let mut c: ConnInput = serde_json::from_value(input).map_err(|_| AppError::invalid("Thông tin kết nối không hợp lệ."))?;
        c = c.validate()?;
        if !c.password.is_empty() {
            return Ok(c);
        }
        let Some(cred) = credential else { return Ok(c) };
        let bad = || AppError::new("CREDENTIAL", "Không dùng được mật khẩu đã lưu cho kết nối này. Hãy nhập lại mật khẩu.");
        let key = cred_key(&cred).ok_or_else(bad)?;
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
            use tokio_postgres::error::SqlState;
            let s = pg_text(&e);
            let code = e.code().cloned();
            if code == Some(SqlState::INVALID_PASSWORD) {
                AppError::new("AUTH", format!("Sai mật khẩu cho người dùng \"{}\".", c.user))
            } else if code == Some(SqlState::INVALID_AUTHORIZATION_SPECIFICATION) {
                AppError::new("AUTH", format!("Máy chủ không cho người dùng \"{}\" đăng nhập vào \"{}\" ({s}). Kiểm tra tên người dùng và pg_hba.conf.", c.user, c.database))
            } else if code == Some(SqlState::INVALID_CATALOG_NAME) {
                AppError::new("NOT_FOUND", format!("Database \"{}\" không tồn tại trên {}:{}.", c.database, c.host, c.port))
            } else if s.to_lowercase().contains("timed out") || s.contains("10060") {
                AppError::new("TIMEOUT", format!("Hết thời gian chờ kết nối tới {}:{} (8 giây). Kiểm tra mạng, VPN hoặc tường lửa.", c.host, c.port))
            } else if s.to_lowercase().contains("refused") || s.contains("10061") {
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

    fn conn(&self, id: &str) -> Result<Arc<Conn>> {
        self.conns.lock().get(id).cloned().ok_or_else(|| AppError::new("CLOSED", "Kết nối PostgreSQL đã đóng. Hãy kết nối lại."))
    }

    async fn connect(&self, c: ConnInput) -> Result<ConnInfo> {
        if self.conns.lock().len() >= MAX_CONNECTIONS {
            fail!("TOO_MANY", "Đã mở {MAX_CONNECTIONS} kết nối. Hãy ngắt bớt kết nối không dùng.");
        }
        let client = Self::open(&c).await?;
        let id = mas_core::new_id();
        let info = ConnInfo::of(&id, &c);
        let conn = Conn { cancel: parking_lot::Mutex::new(client.cancel_token()), info: parking_lot::Mutex::new(info.clone()), session: Mutex::new((c, client)) };
        self.conns.lock().insert(id, Arc::new(conn));
        Ok(info)
    }

    /// Reconnect an open connection to another database on the same server.
    /// Refused while a transaction is open: dropping the client would roll it back.
    async fn switch_database(&self, id: &str, database: String) -> Result<ConnInfo> {
        require(&database, "Tên database", 255)?;
        let conn = self.conn(id)?;
        let mut s = conn.session.try_lock().map_err(|_| busy())?;
        switch_guard(probe_tx(&s.1).await)?;
        let input = ConnInput { database, ..s.0.clone() };
        let client = Self::open(&input).await?;
        *conn.cancel.lock() = client.cancel_token();
        let info = ConnInfo::of(id, &input);
        *conn.info.lock() = info.clone();
        *s = (input, client);
        Ok(info)
    }

    /// Ask the server to cancel whatever this connection is running.
    async fn cancel(&self, id: &str) -> Result<()> {
        let conn = self.conn(id)?;
        let (token, ssl) = (conn.cancel.lock().clone(), conn.info.lock().ssl);
        let res = if ssl {
            let tls = native_tls::TlsConnector::new().map_err(|e| AppError::new("TLS", e.to_string()))?;
            token.cancel_query(postgres_native_tls::MakeTlsConnector::new(tls)).await
        } else {
            token.cancel_query(tokio_postgres::NoTls).await
        };
        res.map_err(|e| AppError::new("POSTGRES", format!("Không huỷ được câu lệnh: {e}")))
    }

    /// Close a connection. Refused (TX_OPEN) while a transaction is open unless
    /// `force`: closing rolls it back.
    async fn disconnect(&self, id: &str, force: bool) -> Result<()> {
        let Ok(conn) = self.conn(id) else { return Ok(()) };
        if !force {
            let s = conn.session.try_lock().map_err(|_| busy())?;
            switch_guard(probe_tx(&s.1).await)?;
        }
        self.conns.lock().remove(id);
        Ok(())
    }

    async fn with<T>(&self, id: &str, f: impl AsyncFnOnce(&Client) -> Result<T>) -> Result<T> {
        let conn = self.conn(id)?;
        let s = conn.session.try_lock().map_err(|_| busy())?;
        // The server went away (restart, network): forget the connection so the UI
        // can offer to reconnect instead of failing on every click.
        if s.1.is_closed() {
            self.conns.lock().remove(id);
            return Err(lost());
        }
        let res = f(&s.1).await;
        if s.1.is_closed() {
            self.conns.lock().remove(id);
            if res.is_err() {
                return Err(lost());
            }
        }
        res
    }

    async fn run_sql(client: &Client, sql: &str, max_rows: usize) -> Result<QueryResponse> {
        let started = Instant::now();
        let pg = |e: tokio_postgres::Error| {
            if e.is_closed() {
                return lost();
            }
            if e.code() == Some(&tokio_postgres::error::SqlState::QUERY_CANCELED) {
                return AppError::new("CANCELLED", "Đã dừng câu lệnh (hoặc câu lệnh vượt quá 30 giây).");
            }
            AppError::new("POSTGRES", pg_text(&e))
        };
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
            m.connect(c).await
        });
        route!(r, s, "switchPostgresDatabase", |m, a| m.switch_database(&a.get::<String>(0)?, a.get(1)?).await);
        route!(r, s, "cancelPostgresQuery", |m, a| m.cancel(&a.get::<String>(0)?).await);
        route!(r, s, "listPostgresConnections", |m, _a| {
            let mut v: Vec<ConnInfo> = m.conns.lock().values().map(|c| c.info.lock().clone()).collect();
            v.sort_by(|a, b| (&a.host, &a.database, &a.id).cmp(&(&b.host, &b.database, &b.id)));
            Ok(v)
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
        route!(r, s, "forgetPostgresPassword", |m, a| {
            // Deleting a saved connection must not leave its password in the credential store.
            let cred: String = a.get(0)?;
            let key = cred_key(&cred).ok_or_else(|| AppError::invalid("Mã mật khẩu đã lưu không hợp lệ."))?;
            m.ctx.secrets.delete(&format!("postgres:{key}")).await
        });
        route!(r, s, "revealPostgresPassword", |m, a| Ok(m.resolve(a.get(0)?, a.opt(1)?).await?.password));
        route!(r, s, "listPostgresDatabases", |m, a| {
            m.with(&a.get::<String>(0)?, async |c| {
                let rows = c
                    .query("SELECT datname FROM pg_catalog.pg_database WHERE datallowconn AND NOT datistemplate AND pg_catalog.has_database_privilege(oid, 'CONNECT') ORDER BY datname", &[])
                    .await
                    .map_err(|e| AppError::new("POSTGRES", pg_text(&e)))?;
                Ok(rows.iter().map(|r| r.get::<_, String>(0)).collect::<Vec<_>>())
            })
            .await
        });
        route!(r, s, "disconnectPostgres", |m, a| m.disconnect(&a.get::<String>(0)?, a.or(1, false)?).await);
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
                    .map_err(|e| AppError::new("POSTGRES", pg_text(&e)))?;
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
            m.with(&id, async |c| {
                let res = DbModule::run_sql(c, &sql, 500).await;
                let tx = tx_label(probe_tx(c).await);
                match res {
                    Ok(mut r) => {
                        r.transaction = tx;
                        Ok(r)
                    }
                    Err(mut e) if tx == Some("failed") => {
                        e.message.push_str("\nTransaction hiện đang lỗi: chạy ROLLBACK trước khi chạy câu lệnh khác.");
                        Err(e)
                    }
                    Err(e) => Err(e),
                }
            })
            .await
        });
    }

    async fn shutdown(&self) {
        self.conns.lock().clear();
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

    /// Live check against a throwaway server: `MAS_TEST_PG=host:port:user` (trust auth,
    /// databases `shop` and `crm` present). Skipped when unset.
    #[tokio::test]
    async fn live_multiple_connections_switch_and_cancel() {
        let Ok(spec) = std::env::var("MAS_TEST_PG") else { return };
        let mut it = spec.split(':');
        let (host, port, user) = (it.next().unwrap().to_string(), it.next().unwrap().parse().unwrap(), it.next().unwrap().to_string());
        let input = |db: &str| ConnInput { host: host.clone(), port, database: db.into(), user: user.clone(), password: String::new(), ssl: false };
        let m = DbModule::new(Ctx::for_tests());

        // Server errors are readable, not the driver's bare "db error".
        let e = m.connect(input("khong_ton_tai")).await.unwrap_err();
        assert_eq!(e.code, "NOT_FOUND", "{}", e.message);
        assert!(e.message.contains("khong_ton_tai"));
        let e = m.with("x", async |_| Ok(())).await.unwrap_err();
        assert_eq!(e.code, "CLOSED");
        let a0 = m.connect(input("shop")).await.unwrap();
        let e = m.with(&a0.id, async |c| DbModule::run_sql(c, "SELECT * FROM bang_khong_co", 5).await).await.unwrap_err();
        assert!(e.message.contains("bang_khong_co") && !e.message.starts_with("db error"), "{}", e.message);
        m.disconnect(&a0.id, false).await.unwrap();

        // Two connections side by side (the old single-session core refused the second).
        let a = m.connect(input("shop")).await.unwrap();
        let b = m.connect(input("crm")).await.unwrap();
        assert_ne!(a.id, b.id);
        let db_of = |id: &str| {
            let id = id.to_string();
            let m = m.clone();
            async move { m.with(&id, async |c| DbModule::run_sql(c, "SELECT current_database()", 5).await).await.unwrap().results[0].rows[0][0].clone().unwrap() }
        };
        assert_eq!(db_of(&a.id).await, "shop");
        assert_eq!(db_of(&b.id).await, "crm");

        // Switch keeps the id; refused while a transaction is open.
        m.with(&a.id, async |c| DbModule::run_sql(c, "BEGIN", 5).await).await.unwrap();
        assert_eq!(m.switch_database(&a.id, "crm".into()).await.unwrap_err().code, "TX_OPEN");
        m.with(&a.id, async |c| DbModule::run_sql(c, "ROLLBACK", 5).await).await.unwrap();
        let switched = m.switch_database(&a.id, "crm".into()).await.unwrap();
        assert_eq!((switched.id.as_str(), switched.database.as_str()), (a.id.as_str(), "crm"));
        assert_eq!(db_of(&a.id).await, "crm");

        // A long query blocks only its own connection and can be cancelled.
        let mm = m.clone();
        let bid = b.id.clone();
        let slow = tokio::spawn(async move { mm.with(&bid, async |c| DbModule::run_sql(c, "SELECT pg_sleep(20)", 5).await).await });
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert_eq!(m.with(&b.id, async |_| Ok(())).await.unwrap_err().code, "BUSY");
        assert_eq!(db_of(&a.id).await, "crm", "other connection unaffected");
        let started = Instant::now();
        m.cancel(&b.id).await.unwrap();
        assert!(slow.await.unwrap().is_err(), "cancelled query reports an error");
        assert!(started.elapsed() < Duration::from_secs(5));
        assert_eq!(db_of(&b.id).await, "crm", "connection usable after cancel");

        let ids: Vec<String> = m.conns.lock().keys().cloned().collect();
        assert_eq!(ids.len(), 2);
        // Disconnect asks before rolling back an open transaction.
        m.with(&a.id, async |c| DbModule::run_sql(c, "BEGIN", 5).await).await.unwrap();
        assert_eq!(m.with(&a.id, async |c| Ok(tx_label(probe_tx(c).await))).await.unwrap(), Some("open"));
        assert_eq!(m.disconnect(&a.id, false).await.unwrap_err().code, "TX_OPEN");
        m.disconnect(&a.id, true).await.unwrap();
        assert_eq!(m.with(&a.id, async |_| Ok(())).await.unwrap_err().code, "CLOSED");
        m.disconnect(&b.id, false).await.unwrap();
        assert!(m.conns.lock().is_empty());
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
        assert_eq!(cred_key("kr:ab-12"), Some("ab-12"));
        assert!(cred_key("kr:").is_none() && cred_key("x:ab").is_none() && cred_key("kr:../x").is_none());
    }
}
