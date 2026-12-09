use crate::model::{
    format_timestamp, AggregateRow, ImportStats, QueryFilter, SourceKind, TokenAccuracy, UsageEvent,
};
use crate::pricing::normalize_model;
use anyhow::{Context, Result};
use jiff::Timestamp;
use rusqlite::{params, types::Value, Connection, TransactionBehavior};
use std::path::Path;
use std::str::FromStr;

/// Bump when local log parsing changes to auto-refresh stale `local_log` rows.
pub const CURRENT_PARSER_VERSION: u32 = 6;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GroupBy {
    Provider,
    Source,
    Model,
    Day,
    Month,
    Year,
}

impl FromStr for GroupBy {
    type Err = anyhow::Error;

    fn from_str(s: &str) -> Result<Self> {
        match s.to_lowercase().as_str() {
            "provider" => Ok(GroupBy::Provider),
            "source" => Ok(GroupBy::Source),
            "model" => Ok(GroupBy::Model),
            "day" | "daily" => Ok(GroupBy::Day),
            "month" | "monthly" => Ok(GroupBy::Month),
            "year" | "yearly" => Ok(GroupBy::Year),
            other => anyhow::bail!(
                "Invalid group_by '{}'. Expected one of: provider, source, model, day, month, year",
                other
            ),
        }
    }
}

impl GroupBy {
    fn sql_expr(&self) -> &'static str {
        match self {
            GroupBy::Provider => "provider",
            GroupBy::Source => "source",
            GroupBy::Model => "model",
            GroupBy::Day => "substr(timestamp, 1, 10)",
            GroupBy::Month => "substr(timestamp, 1, 7)",
            GroupBy::Year => "substr(timestamp, 1, 4)",
        }
    }

    fn order_clause(&self) -> &'static str {
        match self {
            GroupBy::Day | GroupBy::Month | GroupBy::Year => "grp ASC",
            _ => "total_tokens DESC",
        }
    }
}

#[cfg(unix)]
fn enforce_unix_db_perms(path: &Path) {
    use std::ffi::OsString;
    use std::os::unix::fs::PermissionsExt;

    let perms = std::fs::Permissions::from_mode(0o600);
    let _ = std::fs::set_permissions(path, perms.clone());
    for suffix in ["-wal", "-shm"] {
        let mut sidecar = OsString::from(path.as_os_str());
        sidecar.push(suffix);
        let sidecar_path = Path::new(&sidecar);
        if sidecar_path.exists() {
            let _ = std::fs::set_permissions(sidecar_path, perms.clone());
        }
    }
}

pub struct Database {
    conn: Connection,
}

impl Database {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                #[cfg(unix)]
                let existed = parent.exists();
                std::fs::create_dir_all(parent)
                    .with_context(|| format!("Failed to create directory {}", parent.display()))?;
                #[cfg(unix)]
                if !existed {
                    use std::os::unix::fs::PermissionsExt;
                    let _ =
                        std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o700));
                }
            }
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            let _ = std::fs::OpenOptions::new()
                .create(true)
                .write(true)
                .truncate(false)
                .mode(0o600)
                .open(path);
        }
        let conn = Connection::open(path)
            .with_context(|| format!("Failed to open SQLite database at {}", path.display()))?;
        let mut db = Self { conn };
        db.init_schema()?;
        #[cfg(unix)]
        enforce_unix_db_perms(path);
        Ok(db)
    }

    pub fn open_in_memory() -> Result<Self> {
        let conn = Connection::open_in_memory()?;
        let mut db = Self { conn };
        db.init_schema()?;
        Ok(db)
    }

    fn init_schema(&mut self) -> Result<()> {
        self.conn.execute_batch(
            r#"
            PRAGMA journal_mode = WAL;
            PRAGMA synchronous = NORMAL;

            CREATE TABLE IF NOT EXISTS meta (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS usage_events (
                id TEXT PRIMARY KEY,
                timestamp TEXT NOT NULL,
                provider TEXT NOT NULL,
                source TEXT NOT NULL,
                source_kind TEXT NOT NULL,
                model TEXT NOT NULL,
                input_tokens INTEGER NOT NULL,
                output_tokens INTEGER NOT NULL,
                cache_read_tokens INTEGER NOT NULL,
                cache_write_tokens INTEGER NOT NULL,
                reasoning_tokens INTEGER NOT NULL,
                cost_usd REAL,
                accuracy TEXT NOT NULL,
                session_id TEXT,
                project TEXT,
                title TEXT,
                cost_is_fallback INTEGER NOT NULL DEFAULT 0
            );

            CREATE INDEX IF NOT EXISTS idx_usage_timestamp ON usage_events(timestamp);
            CREATE INDEX IF NOT EXISTS idx_usage_provider ON usage_events(provider);
            CREATE INDEX IF NOT EXISTS idx_usage_source ON usage_events(source);
            CREATE INDEX IF NOT EXISTS idx_usage_model ON usage_events(model);
            "#,
        )?;
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let has_column: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info('usage_events') WHERE name = 'cost_is_fallback')",
            [],
            |row| row.get(0),
        )?;
        if !has_column {
            tx.execute(
                "ALTER TABLE usage_events ADD COLUMN cost_is_fallback INTEGER NOT NULL DEFAULT 0",
                [],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn ensure_parser_version(&mut self) -> Result<bool> {
        let stored: u32 = self
            .conn
            .query_row(
                "SELECT value FROM meta WHERE key = 'parser_version'",
                [],
                |r| r.get::<_, String>(0),
            )
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(0);

        let existing_local: i64 = self
            .conn
            .query_row(
                "SELECT COUNT(*) FROM usage_events WHERE source_kind = 'local_log'",
                [],
                |r| r.get(0),
            )
            .unwrap_or(0);

        let refreshed = if stored < CURRENT_PARSER_VERSION && existing_local > 0 {
            self.conn.execute(
                "DELETE FROM usage_events WHERE source_kind = 'local_log'",
                [],
            )?;
            true
        } else {
            false
        };

        self.conn.execute(
            "INSERT INTO meta (key, value) VALUES ('parser_version', ?1)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            [CURRENT_PARSER_VERSION.to_string()],
        )?;

        Ok(refreshed)
    }

    pub fn clear_local_logs(&mut self) -> Result<usize> {
        let deleted = self.conn.execute(
            "DELETE FROM usage_events WHERE source_kind = 'local_log'",
            [],
        )?;
        Ok(deleted)
    }

    pub fn clear_all(&mut self) -> Result<usize> {
        let deleted = self.conn.execute("DELETE FROM usage_events", [])?;
        Ok(deleted)
    }

    pub fn date_span(&self, filter: &QueryFilter) -> Result<Option<(String, String)>> {
        let (where_sql, values) = Self::build_where(filter);
        let sql = format!(
            "SELECT substr(MIN(timestamp), 1, 10), substr(MAX(timestamp), 1, 10) FROM usage_events {where_sql}"
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let res: (Option<String>, Option<String>) = stmt
            .query_row(rusqlite::params_from_iter(values), |row| {
                Ok((row.get(0)?, row.get(1)?))
            })?;
        match res {
            (Some(min_d), Some(max_d)) => Ok(Some((min_d, max_d))),
            _ => Ok(None),
        }
    }

    pub fn insert_events(&mut self, source: &str, events: &[UsageEvent]) -> Result<ImportStats> {
        let mut stats = ImportStats {
            source: source.to_string(),
            scanned: events.len(),
            ..Default::default()
        };

        let tx = self.conn.transaction()?;
        {
            let mut stmt = tx.prepare_cached(
                r#"
                INSERT INTO usage_events (
                    id, timestamp, provider, source, source_kind, model,
                    input_tokens, output_tokens, cache_read_tokens, cache_write_tokens,
                    reasoning_tokens, cost_usd, accuracy, session_id, project, title, cost_is_fallback
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)
                ON CONFLICT(id) DO UPDATE SET
                    input_tokens = excluded.input_tokens,
                    output_tokens = excluded.output_tokens,
                    cache_read_tokens = excluded.cache_read_tokens,
                    cache_write_tokens = excluded.cache_write_tokens,
                    reasoning_tokens = excluded.reasoning_tokens,
                    cost_usd = excluded.cost_usd,
                    cost_is_fallback = excluded.cost_is_fallback,
                    model = excluded.model,
                    accuracy = excluded.accuracy
                WHERE (excluded.input_tokens + excluded.output_tokens + excluded.cache_read_tokens + excluded.cache_write_tokens + excluded.reasoning_tokens)
                    > (usage_events.input_tokens + usage_events.output_tokens + usage_events.cache_read_tokens + usage_events.cache_write_tokens + usage_events.reasoning_tokens)
                "#,
            )?;

            for ev in events {
                let changed = stmt.execute(params![
                    ev.id,
                    format_timestamp(ev.timestamp),
                    ev.provider,
                    ev.source,
                    ev.source_kind.as_str(),
                    normalize_model(&ev.model),
                    ev.input_tokens.min(i64::MAX as u64) as i64,
                    ev.output_tokens.min(i64::MAX as u64) as i64,
                    ev.cache_read_tokens.min(i64::MAX as u64) as i64,
                    ev.cache_write_tokens.min(i64::MAX as u64) as i64,
                    ev.reasoning_tokens.min(i64::MAX as u64) as i64,
                    ev.cost_usd,
                    ev.accuracy.as_str(),
                    ev.session_id,
                    ev.project,
                    ev.title,
                    ev.cost_is_fallback,
                ])?;
                if changed > 0 {
                    stats.inserted += 1;
                } else {
                    stats.skipped_duplicates += 1;
                }
            }
        }
        tx.commit()?;
        Ok(stats)
    }

    fn build_where(filter: &QueryFilter) -> (String, Vec<Value>) {
        let mut clauses = Vec::new();
        let mut values = Vec::new();

        if let Some(ref p) = filter.provider {
            clauses.push("LOWER(provider) = LOWER(?)".to_string());
            values.push(Value::Text(p.clone()));
        }
        if let Some(ref s) = filter.source {
            clauses.push("LOWER(source) = LOWER(?)".to_string());
            values.push(Value::Text(s.clone()));
        }
        if let Some(ref m) = filter.model {
            clauses.push("LOWER(model) LIKE LOWER(?)".to_string());
            values.push(Value::Text(format!("%{}%", m)));
        }
        if let Some(since) = filter.since {
            clauses.push("timestamp >= ?".to_string());
            values.push(Value::Text(format_timestamp(since)));
        }
        if let Some(until) = filter.until {
            clauses.push("timestamp <= ?".to_string());
            values.push(Value::Text(format_timestamp(until)));
        }

        if clauses.is_empty() {
            (String::new(), values)
        } else {
            (format!("WHERE {}", clauses.join(" AND ")), values)
        }
    }

    pub fn query_events(&self, filter: &QueryFilter) -> Result<Vec<UsageEvent>> {
        let (where_sql, values) = Self::build_where(filter);
        let sql = format!(
            r#"
            SELECT id, timestamp, provider, source, source_kind, model,
                   input_tokens, output_tokens, cache_read_tokens, cache_write_tokens,
                   reasoning_tokens, cost_usd, accuracy, session_id, project, title, cost_is_fallback
            FROM usage_events
            {where_sql}
            ORDER BY timestamp ASC
            "#
        );

        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map(rusqlite::params_from_iter(values), |row| {
            let ts_str: String = row.get(1)?;
            let ts = ts_str
                .parse::<Timestamp>()
                .unwrap_or_else(|_| Timestamp::now());
            let sk: String = row.get(4)?;
            let acc: String = row.get(12)?;
            Ok(UsageEvent {
                id: row.get(0)?,
                timestamp: ts,
                provider: row.get(2)?,
                source: row.get(3)?,
                source_kind: SourceKind::from_str(&sk).unwrap_or(SourceKind::LocalLog),
                model: row.get(5)?,
                input_tokens: row.get::<_, i64>(6)?.max(0) as u64,
                output_tokens: row.get::<_, i64>(7)?.max(0) as u64,
                cache_read_tokens: row.get::<_, i64>(8)?.max(0) as u64,
                cache_write_tokens: row.get::<_, i64>(9)?.max(0) as u64,
                reasoning_tokens: row.get::<_, i64>(10)?.max(0) as u64,
                cost_usd: row.get(11)?,
                cost_is_fallback: row.get(16)?,
                accuracy: TokenAccuracy::from_str(&acc).unwrap_or(TokenAccuracy::Estimated),
                session_id: row.get(13)?,
                project: row.get(14)?,
                title: row.get(15)?,
            })
        })?;

        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn aggregate_by(
        &self,
        group_by: GroupBy,
        filter: &QueryFilter,
    ) -> Result<Vec<AggregateRow>> {
        let (where_sql, values) = Self::build_where(filter);
        let expr = group_by.sql_expr();
        let order = group_by.order_clause();
        let sql = format!(
            r#"
            SELECT
                {expr} AS grp,
                COUNT(*) AS events,
                COALESCE(SUM(input_tokens), 0) AS input_tokens,
                COALESCE(SUM(output_tokens), 0) AS output_tokens,
                COALESCE(SUM(cache_read_tokens), 0) AS cache_read_tokens,
                COALESCE(SUM(cache_write_tokens), 0) AS cache_write_tokens,
                COALESCE(SUM(reasoning_tokens), 0) AS reasoning_tokens,
                COALESCE(SUM(input_tokens + output_tokens + cache_read_tokens + cache_write_tokens + reasoning_tokens), 0) AS total_tokens,
                COALESCE(SUM(CASE WHEN accuracy = 'exact' THEN input_tokens + output_tokens + cache_read_tokens + cache_write_tokens + reasoning_tokens ELSE 0 END), 0) AS exact_tokens,
                COALESCE(SUM(CASE WHEN accuracy != 'exact' THEN input_tokens + output_tokens + cache_read_tokens + cache_write_tokens + reasoning_tokens ELSE 0 END), 0) AS estimated_tokens,
                COALESCE(SUM(cost_usd), 0.0) AS cost_usd,
                COALESCE(SUM(CASE WHEN cost_is_fallback THEN cost_usd END), 0.0) AS fallback_cost_usd
            FROM usage_events
            {where_sql}
            GROUP BY grp
            ORDER BY {order}
            "#
        );

        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map(rusqlite::params_from_iter(values), |row| {
            Ok(AggregateRow {
                key: row.get(0)?,
                events: row.get::<_, i64>(1)?.max(0) as u64,
                input_tokens: row.get::<_, i64>(2)?.max(0) as u64,
                output_tokens: row.get::<_, i64>(3)?.max(0) as u64,
                cache_read_tokens: row.get::<_, i64>(4)?.max(0) as u64,
                cache_write_tokens: row.get::<_, i64>(5)?.max(0) as u64,
                reasoning_tokens: row.get::<_, i64>(6)?.max(0) as u64,
                total_tokens: row.get::<_, i64>(7)?.max(0) as u64,
                exact_tokens: row.get::<_, i64>(8)?.max(0) as u64,
                estimated_tokens: row.get::<_, i64>(9)?.max(0) as u64,
                cost_usd: row.get(10)?,
                fallback_cost_usd: row.get(11)?,
            })
        })?;

        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn totals(&self, filter: &QueryFilter) -> Result<AggregateRow> {
        let (where_sql, values) = Self::build_where(filter);
        let sql = format!(
            r#"
            SELECT
                COUNT(*) AS events,
                COALESCE(SUM(input_tokens), 0),
                COALESCE(SUM(output_tokens), 0),
                COALESCE(SUM(cache_read_tokens), 0),
                COALESCE(SUM(cache_write_tokens), 0),
                COALESCE(SUM(reasoning_tokens), 0),
                COALESCE(SUM(input_tokens + output_tokens + cache_read_tokens + cache_write_tokens + reasoning_tokens), 0),
                COALESCE(SUM(CASE WHEN accuracy = 'exact' THEN input_tokens + output_tokens + cache_read_tokens + cache_write_tokens + reasoning_tokens ELSE 0 END), 0),
                COALESCE(SUM(CASE WHEN accuracy != 'exact' THEN input_tokens + output_tokens + cache_read_tokens + cache_write_tokens + reasoning_tokens ELSE 0 END), 0),
                COALESCE(SUM(cost_usd), 0.0),
                COALESCE(SUM(CASE WHEN cost_is_fallback THEN cost_usd END), 0.0)
            FROM usage_events
            {where_sql}
            "#
        );

        let mut stmt = self.conn.prepare(&sql)?;
        let row = stmt.query_row(rusqlite::params_from_iter(values), |row| {
            Ok(AggregateRow {
                key: "TOTAL".to_string(),
                events: row.get::<_, i64>(0)?.max(0) as u64,
                input_tokens: row.get::<_, i64>(1)?.max(0) as u64,
                output_tokens: row.get::<_, i64>(2)?.max(0) as u64,
                cache_read_tokens: row.get::<_, i64>(3)?.max(0) as u64,
                cache_write_tokens: row.get::<_, i64>(4)?.max(0) as u64,
                reasoning_tokens: row.get::<_, i64>(5)?.max(0) as u64,
                total_tokens: row.get::<_, i64>(6)?.max(0) as u64,
                exact_tokens: row.get::<_, i64>(7)?.max(0) as u64,
                estimated_tokens: row.get::<_, i64>(8)?.max(0) as u64,
                cost_usd: row.get(9)?,
                fallback_cost_usd: row.get(10)?,
            })
        })?;
        Ok(row)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn migration_defaults_legacy_costs_and_aggregates_new_fallback_costs() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("usage.db");
        let mut db = Database::open(&path)?;
        let mut event: UsageEvent = serde_json::from_value(serde_json::json!({
            "id": "legacy",
            "timestamp": "2026-12-09T00:00:00Z",
            "provider": "claude",
            "source": "claude-code",
            "source_kind": "local_log",
            "model": "Anthropic/Claude-Opus-4-5",
            "input_tokens": 1000000,
            "output_tokens": 0,
            "cache_read_tokens": 0,
            "cache_write_tokens": 0,
            "reasoning_tokens": 0,
            "cost_usd": 5.0,
            "accuracy": "exact"
        }))?;
        db.insert_events("claude-code", &[event.clone()])?;
        db.conn
            .execute("ALTER TABLE usage_events DROP COLUMN cost_is_fallback", [])?;
        drop(db);

        let mut db = Database::open(&path)?;
        let filter = QueryFilter::default();
        let legacy = db.query_events(&filter)?.remove(0);
        assert_eq!(legacy.model, "claude-opus-4.5");
        assert!(!legacy.cost_is_fallback);

        event.id = "fallback".to_string();
        event.model = "claude-unknown".to_string();
        event.cost_usd = Some(3.0);
        event.cost_is_fallback = true;
        db.insert_events("claude-code", &[event])?;

        let totals = db.totals(&filter)?;
        assert_eq!(totals.cost_usd, 8.0);
        assert_eq!(totals.fallback_cost_usd, 3.0);
        let providers = db.aggregate_by(GroupBy::Provider, &filter)?;
        assert_eq!(providers[0].fallback_cost_usd, 3.0);
        Ok(())
    }
}
