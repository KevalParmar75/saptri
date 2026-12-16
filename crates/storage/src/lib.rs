use chrono::{DateTime, Utc};
use saptri_core::{
    default_claim_type, normalize_claim_type, CheckpointRecord, ContentBlock, FindingRecord,
    HistoryHit, Message, ResearchError, ResearchPlan, Result, Role, Session, SessionStatus,
    SourceRecord, TokenUsage, ToolExecutionRecord, UsageRecord,
};
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::Value;
use std::path::Path;
use std::sync::{Arc, Mutex};

#[derive(Clone)]
pub struct SqliteStore {
    conn: Arc<Mutex<Connection>>,
}

impl SqliteStore {
    pub fn open(db_path: impl AsRef<Path>) -> Result<Self> {
        if let Some(parent) = db_path.as_ref().parent() {
            std::fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(db_path.as_ref())
            .map_err(|e| ResearchError::Storage(format!("failed to open sqlite db: {e}")))?;
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA foreign_keys = ON;",
        )
        .map_err(|e| ResearchError::Storage(e.to_string()))?;

        let store = Self {
            conn: Arc::new(Mutex::new(conn)),
        };
        store.migrate()?;
        Ok(store)
    }

    fn migrate(&self) -> Result<()> {
        let conn = self.conn.lock().map_err(|e| ResearchError::Storage(e.to_string()))?;
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS sessions (
                id TEXT PRIMARY KEY,
                title TEXT NOT NULL,
                workspace_dir TEXT NOT NULL,
                provider_id TEXT,
                model_id TEXT,
                status TEXT NOT NULL,
                created_at TEXT NOT NULL,
                updated_at TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS messages (
                id TEXT PRIMARY KEY,
                session_id TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
                seq INTEGER NOT NULL,
                role TEXT NOT NULL,
                blocks_json TEXT NOT NULL,
                provider_id TEXT,
                model_id TEXT,
                usage_json TEXT,
                provider_metadata_json TEXT,
                created_at TEXT NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_messages_session_seq ON messages(session_id, seq);

            CREATE TABLE IF NOT EXISTS tool_executions (
                id TEXT PRIMARY KEY,
                session_id TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
                tool_name TEXT NOT NULL,
                args_json TEXT NOT NULL,
                status TEXT NOT NULL,
                output TEXT NOT NULL,
                approved_by TEXT NOT NULL,
                provider_used TEXT,
                duration_ms INTEGER NOT NULL DEFAULT 0,
                result_count INTEGER,
                error_detail TEXT,
                created_at TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS sources (
                id TEXT PRIMARY KEY,
                session_id TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
                url TEXT NOT NULL,
                title TEXT NOT NULL,
                snippet TEXT NOT NULL,
                fetched_at TEXT NOT NULL,
                metadata_json TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS findings (
                id TEXT PRIMARY KEY,
                session_id TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
                claim TEXT NOT NULL,
                evidence_json TEXT NOT NULL,
                confidence TEXT NOT NULL,
                claim_type TEXT NOT NULL DEFAULT 'unverified_hypothesis',
                created_at TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS plans (
                session_id TEXT PRIMARY KEY REFERENCES sessions(id) ON DELETE CASCADE,
                plan_json TEXT NOT NULL,
                updated_at TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS usage_logs (
                id TEXT PRIMARY KEY,
                session_id TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
                turn_id INTEGER NOT NULL,
                provider_id TEXT NOT NULL,
                model_id TEXT NOT NULL,
                input_tokens INTEGER NOT NULL,
                output_tokens INTEGER NOT NULL,
                total_tokens INTEGER NOT NULL,
                estimated_cost_usd REAL,
                recorded_at TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS checkpoints (
                id TEXT PRIMARY KEY,
                session_id TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
                turn INTEGER NOT NULL,
                phase TEXT NOT NULL,
                state_json TEXT NOT NULL,
                created_at TEXT NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_checkpoints_session ON checkpoints(session_id, created_at);",
        )
        .map_err(|e| ResearchError::Storage(format!("migration failed: {e}")))?;
        let _ = conn.execute(
            "ALTER TABLE messages ADD COLUMN provider_metadata_json TEXT",
            [],
        );
        let _ = conn.execute(
            "ALTER TABLE tool_executions ADD COLUMN provider_used TEXT",
            [],
        );
        let _ = conn.execute(
            "ALTER TABLE tool_executions ADD COLUMN duration_ms INTEGER NOT NULL DEFAULT 0",
            [],
        );
        let _ = conn.execute(
            "ALTER TABLE tool_executions ADD COLUMN result_count INTEGER",
            [],
        );
        let _ = conn.execute(
            "ALTER TABLE tool_executions ADD COLUMN error_detail TEXT",
            [],
        );
        let _ = conn.execute(
            "ALTER TABLE findings ADD COLUMN claim_type TEXT NOT NULL DEFAULT 'unverified_hypothesis'",
            [],
        );
        Ok(())
    }

    pub fn create_session(
        &self,
        title: impl Into<String>,
        workspace_dir: impl Into<String>,
        provider_id: Option<String>,
        model_id: Option<String>,
    ) -> Result<Session> {
        let now = Utc::now();
        let session = Session {
            id: uuid::Uuid::new_v4().to_string(),
            title: title.into(),
            workspace_dir: workspace_dir.into(),
            provider_id,
            model_id,
            status: SessionStatus::Active,
            created_at: now,
            updated_at: now,
        };
        let conn = self.conn.lock().map_err(|e| ResearchError::Storage(e.to_string()))?;
        conn.execute(
            "INSERT INTO sessions (id, title, workspace_dir, provider_id, model_id, status, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                session.id,
                session.title,
                session.workspace_dir,
                session.provider_id,
                session.model_id,
                session.status.as_str(),
                session.created_at.to_rfc3339(),
                session.updated_at.to_rfc3339(),
            ],
        )
        .map_err(|e| ResearchError::Storage(e.to_string()))?;
        Ok(session)
    }

    pub fn get_session(&self, id_or_prefix: &str) -> Result<Session> {
        let conn = self.conn.lock().map_err(|e| ResearchError::Storage(e.to_string()))?;
        let mut stmt = conn
            .prepare(
                "SELECT id, title, workspace_dir, provider_id, model_id, status, created_at, updated_at
                 FROM sessions WHERE id = ?1 OR id LIKE ?2 ORDER BY updated_at DESC LIMIT 1",
            )
            .map_err(|e| ResearchError::Storage(e.to_string()))?;
        let prefix = format!("{id_or_prefix}%");
        let row = stmt
            .query_row(params![id_or_prefix, prefix], |r| {
                Ok(Session {
                    id: r.get(0)?,
                    title: r.get(1)?,
                    workspace_dir: r.get(2)?,
                    provider_id: r.get(3)?,
                    model_id: r.get(4)?,
                    status: SessionStatus::from_str_lossy(&r.get::<_, String>(5)?),
                    created_at: parse_dt(&r.get::<_, String>(6)?),
                    updated_at: parse_dt(&r.get::<_, String>(7)?),
                })
            })
            .optional()
            .map_err(|e| ResearchError::Storage(e.to_string()))?;

        row.ok_or_else(|| ResearchError::SessionNotFound(id_or_prefix.to_string()))
    }

    pub fn list_sessions(&self, limit: usize) -> Result<Vec<Session>> {
        let conn = self.conn.lock().map_err(|e| ResearchError::Storage(e.to_string()))?;
        let mut stmt = conn
            .prepare(
                "SELECT id, title, workspace_dir, provider_id, model_id, status, created_at, updated_at
                 FROM sessions ORDER BY updated_at DESC LIMIT ?1",
            )
            .map_err(|e| ResearchError::Storage(e.to_string()))?;
        let rows = stmt
            .query_map(params![limit as i64], |r| {
                Ok(Session {
                    id: r.get(0)?,
                    title: r.get(1)?,
                    workspace_dir: r.get(2)?,
                    provider_id: r.get(3)?,
                    model_id: r.get(4)?,
                    status: SessionStatus::from_str_lossy(&r.get::<_, String>(5)?),
                    created_at: parse_dt(&r.get::<_, String>(6)?),
                    updated_at: parse_dt(&r.get::<_, String>(7)?),
                })
            })
            .map_err(|e| ResearchError::Storage(e.to_string()))?;

        let mut out = Vec::new();
        for item in rows {
            out.push(item.map_err(|e| ResearchError::Storage(e.to_string()))?);
        }
        Ok(out)
    }

    /// Removes leftover empty placeholder sessions (`New Research Session` with no messages,
    /// sources, findings, tool runs, or plans) so repeated launches never clutter session tabs.
    pub fn prune_empty_sessions(&self, keep_id: Option<&str>) -> Result<usize> {
        let conn = self.conn.lock().map_err(|e| ResearchError::Storage(e.to_string()))?;
        let deleted = conn
            .execute(
                "DELETE FROM sessions
                 WHERE title = 'New Research Session'
                   AND (?1 IS NULL OR id != ?1)
                   AND NOT EXISTS (SELECT 1 FROM messages m WHERE m.session_id = sessions.id)
                   AND NOT EXISTS (SELECT 1 FROM sources s WHERE s.session_id = sessions.id)
                   AND NOT EXISTS (SELECT 1 FROM findings f WHERE f.session_id = sessions.id)
                   AND NOT EXISTS (SELECT 1 FROM tool_executions t WHERE t.session_id = sessions.id)
                   AND NOT EXISTS (SELECT 1 FROM plans p WHERE p.session_id = sessions.id)",
                params![keep_id],
            )
            .map_err(|e| ResearchError::Storage(e.to_string()))?;
        Ok(deleted)
    }

    pub fn update_session_model(
        &self,
        session_id: &str,
        provider_id: Option<&str>,
        model_id: Option<&str>,
    ) -> Result<()> {
        let conn = self.conn.lock().map_err(|e| ResearchError::Storage(e.to_string()))?;
        conn.execute(
            "UPDATE sessions SET provider_id = ?2, model_id = ?3, updated_at = ?4 WHERE id = ?1",
            params![session_id, provider_id, model_id, Utc::now().to_rfc3339()],
        )
        .map_err(|e| ResearchError::Storage(e.to_string()))?;
        Ok(())
    }

    pub fn update_session_status(&self, session_id: &str, status: SessionStatus) -> Result<()> {
        let conn = self.conn.lock().map_err(|e| ResearchError::Storage(e.to_string()))?;
        conn.execute(
            "UPDATE sessions SET status = ?2, updated_at = ?3 WHERE id = ?1",
            params![session_id, status.as_str(), Utc::now().to_rfc3339()],
        )
        .map_err(|e| ResearchError::Storage(e.to_string()))?;
        Ok(())
    }

    pub fn update_session_title(&self, session_id: &str, title: &str) -> Result<()> {
        let conn = self.conn.lock().map_err(|e| ResearchError::Storage(e.to_string()))?;
        conn.execute(
            "UPDATE sessions SET title = ?2, updated_at = ?3 WHERE id = ?1",
            params![session_id, title, Utc::now().to_rfc3339()],
        )
        .map_err(|e| ResearchError::Storage(e.to_string()))?;
        Ok(())
    }

    pub fn append_message(&self, session_id: &str, msg: &Message) -> Result<()> {
        let conn = self.conn.lock().map_err(|e| ResearchError::Storage(e.to_string()))?;
        let next_seq: i64 = conn
            .query_row(
                "SELECT COALESCE(MAX(seq), 0) + 1 FROM messages WHERE session_id = ?1",
                params![session_id],
                |r| r.get(0),
            )
            .map_err(|e| ResearchError::Storage(e.to_string()))?;

        let role_str = match msg.role {
            Role::System => "system",
            Role::User => "user",
            Role::Assistant => "assistant",
            Role::Tool => "tool",
        };
        let blocks_json = serde_json::to_string(&msg.blocks)?;
        let usage_json = msg
            .usage
            .as_ref()
            .map(serde_json::to_string)
            .transpose()?;
        let provider_metadata_json = msg
            .provider_metadata
            .as_ref()
            .map(serde_json::to_string)
            .transpose()?;

        conn.execute(
            "INSERT INTO messages (id, session_id, seq, role, blocks_json, provider_id, model_id, usage_json, provider_metadata_json, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![
                msg.id,
                session_id,
                next_seq,
                role_str,
                blocks_json,
                msg.provider_id,
                msg.model_id,
                usage_json,
                provider_metadata_json,
                msg.created_at.to_rfc3339(),
            ],
        )
        .map_err(|e| ResearchError::Storage(e.to_string()))?;

        conn.execute(
            "UPDATE sessions SET updated_at = ?2 WHERE id = ?1",
            params![session_id, Utc::now().to_rfc3339()],
        )
        .map_err(|e| ResearchError::Storage(e.to_string()))?;
        Ok(())
    }

    pub fn load_messages(&self, session_id: &str) -> Result<Vec<Message>> {
        let conn = self.conn.lock().map_err(|e| ResearchError::Storage(e.to_string()))?;
        let mut stmt = conn
            .prepare(
                "SELECT id, role, blocks_json, provider_id, model_id, usage_json, provider_metadata_json, created_at
                 FROM messages WHERE session_id = ?1 ORDER BY seq ASC",
            )
            .map_err(|e| ResearchError::Storage(e.to_string()))?;

        let rows = stmt
            .query_map(params![session_id], |r| {
                let role_s: String = r.get(1)?;
                let blocks_s: String = r.get(2)?;
                let usage_s: Option<String> = r.get(5)?;
                let meta_s: Option<String> = r.get(6)?;
                Ok((
                    r.get::<_, String>(0)?,
                    role_s,
                    blocks_s,
                    r.get::<_, Option<String>>(3)?,
                    r.get::<_, Option<String>>(4)?,
                    usage_s,
                    meta_s,
                    r.get::<_, String>(7)?,
                ))
            })
            .map_err(|e| ResearchError::Storage(e.to_string()))?;

        let mut messages = Vec::new();
        for row in rows {
            let (id, role_s, blocks_s, provider_id, model_id, usage_s, meta_s, created_s) =
                row.map_err(|e| ResearchError::Storage(e.to_string()))?;
            let role = match role_s.as_str() {
                "system" => Role::System,
                "user" => Role::User,
                "assistant" => Role::Assistant,
                "tool" => Role::Tool,
                _ => Role::User,
            };
            let blocks: Vec<ContentBlock> = serde_json::from_str(&blocks_s)?;
            let usage: Option<TokenUsage> =
                usage_s.as_deref().map(serde_json::from_str).transpose()?;
            let provider_metadata: Option<Value> =
                meta_s.as_deref().map(serde_json::from_str).transpose()?;
            messages.push(Message {
                id,
                role,
                blocks,
                provider_id,
                model_id,
                usage,
                provider_metadata,
                created_at: parse_dt(&created_s),
            });
        }
        Ok(messages)
    }

    pub fn record_tool_execution(&self, rec: &ToolExecutionRecord) -> Result<()> {
        let conn = self.conn.lock().map_err(|e| ResearchError::Storage(e.to_string()))?;
        conn.execute(
            "INSERT INTO tool_executions
             (id, session_id, tool_name, args_json, status, output, approved_by, provider_used, duration_ms, result_count, error_detail, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
            params![
                rec.id,
                rec.session_id,
                rec.tool_name,
                serde_json::to_string(&rec.args)?,
                rec.status,
                rec.output,
                rec.approved_by,
                rec.provider_used,
                rec.duration_ms as i64,
                rec.result_count.map(|v| v as i64),
                rec.error_detail,
                rec.created_at.to_rfc3339(),
            ],
        )
        .map_err(|e| ResearchError::Storage(e.to_string()))?;
        Ok(())
    }

    pub fn list_tool_executions(&self, session_id: &str) -> Result<Vec<ToolExecutionRecord>> {
        let conn = self.conn.lock().map_err(|e| ResearchError::Storage(e.to_string()))?;
        let mut stmt = conn
            .prepare(
                "SELECT id, session_id, tool_name, args_json, status, output, approved_by,
                        provider_used, duration_ms, result_count, error_detail, created_at
                 FROM tool_executions WHERE session_id = ?1 ORDER BY created_at ASC",
            )
            .map_err(|e| ResearchError::Storage(e.to_string()))?;
        let rows = stmt
            .query_map(params![session_id], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, String>(5)?,
                    r.get::<_, String>(6)?,
                    r.get::<_, Option<String>>(7)?,
                    r.get::<_, i64>(8).unwrap_or(0),
                    r.get::<_, Option<i64>>(9).unwrap_or(None),
                    r.get::<_, Option<String>>(10)?,
                    r.get::<_, String>(11)?,
                ))
            })
            .map_err(|e| ResearchError::Storage(e.to_string()))?;

        let mut out = Vec::new();
        for row in rows {
            let (
                id,
                sid,
                tool_name,
                args_s,
                status,
                output,
                approved_by,
                provider_used,
                duration_ms,
                result_count,
                error_detail,
                created,
            ) = row.map_err(|e| ResearchError::Storage(e.to_string()))?;
            let args: Value = serde_json::from_str(&args_s).unwrap_or(Value::Null);
            out.push(ToolExecutionRecord {
                id,
                session_id: sid,
                tool_name,
                args,
                status,
                output,
                approved_by,
                provider_used,
                duration_ms: duration_ms.max(0) as u64,
                result_count: result_count.and_then(|v| usize::try_from(v).ok()),
                error_detail,
                created_at: parse_dt(&created),
            });
        }
        Ok(out)
    }

    pub fn add_source(&self, rec: &SourceRecord) -> Result<()> {
        let conn = self.conn.lock().map_err(|e| ResearchError::Storage(e.to_string()))?;
        let norm_url = normalize_source_url(&rec.url);
        let existing_id: Option<String> = conn
            .query_row(
                "SELECT id FROM sources WHERE session_id = ?1 AND (url = ?2 OR url = ?3) LIMIT 1",
                params![rec.session_id, rec.url, norm_url],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| ResearchError::Storage(e.to_string()))?;

        if let Some(id) = existing_id {
            conn.execute(
                "UPDATE sources SET title = ?2, snippet = ?3, fetched_at = ?4, metadata_json = ?5 WHERE id = ?1",
                params![
                    id,
                    rec.title,
                    rec.snippet,
                    rec.fetched_at.to_rfc3339(),
                    serde_json::to_string(&rec.metadata)?,
                ],
            )
            .map_err(|e| ResearchError::Storage(e.to_string()))?;
        } else {
            conn.execute(
                "INSERT INTO sources (id, session_id, url, title, snippet, fetched_at, metadata_json)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    rec.id,
                    rec.session_id,
                    norm_url,
                    rec.title,
                    rec.snippet,
                    rec.fetched_at.to_rfc3339(),
                    serde_json::to_string(&rec.metadata)?,
                ],
            )
            .map_err(|e| ResearchError::Storage(e.to_string()))?;
        }
        Ok(())
    }

    pub fn list_sources(&self, session_id: &str) -> Result<Vec<SourceRecord>> {
        let conn = self.conn.lock().map_err(|e| ResearchError::Storage(e.to_string()))?;
        let mut stmt = conn
            .prepare(
                "SELECT id, session_id, url, title, snippet, fetched_at, metadata_json
                 FROM sources WHERE session_id = ?1 ORDER BY fetched_at ASC",
            )
            .map_err(|e| ResearchError::Storage(e.to_string()))?;
        let rows = stmt
            .query_map(params![session_id], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, String>(5)?,
                    r.get::<_, String>(6)?,
                ))
            })
            .map_err(|e| ResearchError::Storage(e.to_string()))?;

        let mut out = Vec::new();
        for row in rows {
            let (id, sid, url, title, snippet, fetched, meta_s) =
                row.map_err(|e| ResearchError::Storage(e.to_string()))?;
            let metadata: Value = serde_json::from_str(&meta_s).unwrap_or(Value::Null);
            out.push(SourceRecord {
                id,
                session_id: sid,
                url,
                title,
                snippet,
                fetched_at: parse_dt(&fetched),
                metadata,
            });
        }
        Ok(out)
    }

    pub fn add_finding(&self, rec: &FindingRecord) -> Result<()> {
        let conn = self.conn.lock().map_err(|e| ResearchError::Storage(e.to_string()))?;
        let claim_type = if rec.claim_type.trim().is_empty() {
            default_claim_type()
        } else {
            normalize_claim_type(&rec.claim_type).to_string()
        };
        conn.execute(
            "INSERT INTO findings (id, session_id, claim, evidence_json, confidence, claim_type, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                rec.id,
                rec.session_id,
                rec.claim,
                serde_json::to_string(&rec.evidence)?,
                rec.confidence,
                claim_type,
                rec.created_at.to_rfc3339(),
            ],
        )
        .map_err(|e| ResearchError::Storage(e.to_string()))?;
        Ok(())
    }

    pub fn list_findings(&self, session_id: &str) -> Result<Vec<FindingRecord>> {
        let conn = self.conn.lock().map_err(|e| ResearchError::Storage(e.to_string()))?;
        let mut stmt = conn
            .prepare(
                "SELECT id, session_id, claim, evidence_json, confidence, claim_type, created_at
                 FROM findings WHERE session_id = ?1 ORDER BY created_at ASC",
            )
            .map_err(|e| ResearchError::Storage(e.to_string()))?;
        let rows = stmt
            .query_map(params![session_id], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, String>(5)?,
                    r.get::<_, String>(6)?,
                ))
            })
            .map_err(|e| ResearchError::Storage(e.to_string()))?;

        let mut out = Vec::new();
        for row in rows {
            let (id, sid, claim, ev_s, confidence, claim_type, created) =
                row.map_err(|e| ResearchError::Storage(e.to_string()))?;
            let evidence: Vec<String> = serde_json::from_str(&ev_s).unwrap_or_default();
            out.push(FindingRecord {
                id,
                session_id: sid,
                claim,
                evidence,
                confidence,
                claim_type: normalize_claim_type(&claim_type).to_string(),
                created_at: parse_dt(&created),
            });
        }
        Ok(out)
    }

    pub fn save_plan(&self, session_id: &str, plan: &ResearchPlan) -> Result<()> {
        let conn = self.conn.lock().map_err(|e| ResearchError::Storage(e.to_string()))?;
        conn.execute(
            "INSERT INTO plans (session_id, plan_json, updated_at) VALUES (?1, ?2, ?3)
             ON CONFLICT(session_id) DO UPDATE SET plan_json = excluded.plan_json, updated_at = excluded.updated_at",
            params![
                session_id,
                serde_json::to_string(plan)?,
                Utc::now().to_rfc3339(),
            ],
        )
        .map_err(|e| ResearchError::Storage(e.to_string()))?;
        Ok(())
    }

    pub fn load_plan(&self, session_id: &str) -> Result<Option<ResearchPlan>> {
        let conn = self.conn.lock().map_err(|e| ResearchError::Storage(e.to_string()))?;
        let raw: Option<String> = conn
            .query_row(
                "SELECT plan_json FROM plans WHERE session_id = ?1",
                params![session_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| ResearchError::Storage(e.to_string()))?;
        raw.as_deref().map(serde_json::from_str).transpose().map_err(Into::into)
    }

    pub fn session_token_totals(&self, session_id: &str) -> Result<TokenUsage> {
        let msgs = self.load_messages(session_id)?;
        let mut total = TokenUsage::default();
        for m in msgs {
            if let Some(u) = m.usage {
                total.accumulate(&u);
            }
        }
        Ok(total)
    }

    pub fn record_usage(&self, rec: &UsageRecord) -> Result<()> {
        let conn = self.conn.lock().map_err(|e| ResearchError::Storage(e.to_string()))?;
        conn.execute(
            "INSERT INTO usage_logs (id, session_id, turn_id, provider_id, model_id, input_tokens, output_tokens, total_tokens, estimated_cost_usd, recorded_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![
                uuid::Uuid::new_v4().to_string(),
                rec.session_id,
                rec.turn_id as i64,
                rec.provider_id,
                rec.model_id,
                rec.usage.input_tokens as i64,
                rec.usage.output_tokens as i64,
                rec.usage.total_tokens as i64,
                rec.estimated_cost_usd,
                rec.recorded_at.to_rfc3339(),
            ],
        )
        .map_err(|e| ResearchError::Storage(e.to_string()))?;
        Ok(())
    }

    pub fn list_usage(&self, session_id: &str) -> Result<Vec<UsageRecord>> {
        let conn = self.conn.lock().map_err(|e| ResearchError::Storage(e.to_string()))?;
        let mut stmt = conn
            .prepare(
                "SELECT session_id, turn_id, provider_id, model_id, input_tokens, output_tokens, total_tokens, estimated_cost_usd, recorded_at
                 FROM usage_logs WHERE session_id = ?1 ORDER BY recorded_at ASC",
            )
            .map_err(|e| ResearchError::Storage(e.to_string()))?;
        let rows = stmt
            .query_map(params![session_id], |r| {
                Ok(UsageRecord {
                    session_id: r.get(0)?,
                    turn_id: r.get::<_, i64>(1)? as usize,
                    provider_id: r.get(2)?,
                    model_id: r.get(3)?,
                    usage: TokenUsage {
                        input_tokens: r.get::<_, i64>(4)? as u64,
                        output_tokens: r.get::<_, i64>(5)? as u64,
                        total_tokens: r.get::<_, i64>(6)? as u64,
                        reasoning_tokens: None,
                        cached_tokens: None,
                    },
                    estimated_cost_usd: r.get(7)?,
                    recorded_at: parse_dt(&r.get::<_, String>(8)?),
                })
            })
            .map_err(|e| ResearchError::Storage(e.to_string()))?;

        let mut out = Vec::new();
        for item in rows {
            out.push(item.map_err(|e| ResearchError::Storage(e.to_string()))?);
        }
        Ok(out)
    }

    pub fn save_checkpoint(&self, rec: &CheckpointRecord) -> Result<()> {
        let conn = self.conn.lock().map_err(|e| ResearchError::Storage(e.to_string()))?;
        conn.execute(
            "INSERT INTO checkpoints (id, session_id, turn, phase, state_json, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                rec.id,
                rec.session_id,
                rec.turn as i64,
                rec.phase,
                serde_json::to_string(&rec.state)?,
                rec.created_at.to_rfc3339(),
            ],
        )
        .map_err(|e| ResearchError::Storage(e.to_string()))?;
        Ok(())
    }

    pub fn latest_checkpoint(&self, session_id: &str) -> Result<Option<CheckpointRecord>> {
        let conn = self.conn.lock().map_err(|e| ResearchError::Storage(e.to_string()))?;
        let row = conn
            .query_row(
                "SELECT id, session_id, turn, phase, state_json, created_at
                 FROM checkpoints WHERE session_id = ?1 ORDER BY rowid DESC LIMIT 1",
                params![session_id],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, i64>(2)? as usize,
                        r.get::<_, String>(3)?,
                        r.get::<_, String>(4)?,
                        r.get::<_, String>(5)?,
                    ))
                },
            )
            .optional()
            .map_err(|e| ResearchError::Storage(e.to_string()))?;
        match row {
            Some((id, sid, turn, phase, state_s, created)) => Ok(Some(CheckpointRecord {
                id,
                session_id: sid,
                turn,
                phase,
                state: serde_json::from_str(&state_s).unwrap_or(Value::Null),
                created_at: parse_dt(&created),
            })),
            None => Ok(None),
        }
    }

    pub fn search_history(&self, query: &str, limit: usize) -> Result<Vec<HistoryHit>> {
        let conn = self.conn.lock().map_err(|e| ResearchError::Storage(e.to_string()))?;
        let pattern = format!("%{}%", query.trim());
        let mut hits = Vec::new();

        // Findings matching query
        {
            let mut stmt = conn
                .prepare(
                    "SELECT f.session_id, s.title, f.claim, f.created_at
                     FROM findings f
                     JOIN sessions s ON s.id = f.session_id
                     WHERE f.claim LIKE ?1
                     ORDER BY f.created_at DESC LIMIT ?2",
                )
                .map_err(|e| ResearchError::Storage(e.to_string()))?;
            let rows = stmt
                .query_map(params![pattern, limit as i64], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, String>(3)?,
                    ))
                })
                .map_err(|e| ResearchError::Storage(e.to_string()))?;
            for row in rows {
                let (sid, title, claim, ts) = row.map_err(|e| ResearchError::Storage(e.to_string()))?;
                hits.push(HistoryHit {
                    session_id: sid,
                    session_title: title,
                    kind: "finding".to_string(),
                    snippet: claim,
                    timestamp: parse_dt(&ts),
                });
            }
        }

        // Sources matching query
        {
            let mut stmt = conn
                .prepare(
                    "SELECT src.session_id, s.title, src.title || ' (' || src.url || ')', src.fetched_at
                     FROM sources src
                     JOIN sessions s ON s.id = src.session_id
                     WHERE src.title LIKE ?1 OR src.url LIKE ?1 OR src.snippet LIKE ?1
                     ORDER BY src.fetched_at DESC LIMIT ?2",
                )
                .map_err(|e| ResearchError::Storage(e.to_string()))?;
            let rows = stmt
                .query_map(params![pattern, limit as i64], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, String>(3)?,
                    ))
                })
                .map_err(|e| ResearchError::Storage(e.to_string()))?;
            for row in rows {
                let (sid, title, snippet, ts) =
                    row.map_err(|e| ResearchError::Storage(e.to_string()))?;
                hits.push(HistoryHit {
                    session_id: sid,
                    session_title: title,
                    kind: "source".to_string(),
                    snippet,
                    timestamp: parse_dt(&ts),
                });
            }
        }

        // Sessions matching query
        {
            let mut stmt = conn
                .prepare(
                    "SELECT id, title, status, updated_at
                     FROM sessions WHERE title LIKE ?1
                     ORDER BY updated_at DESC LIMIT ?2",
                )
                .map_err(|e| ResearchError::Storage(e.to_string()))?;
            let rows = stmt
                .query_map(params![pattern, limit as i64], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, String>(3)?,
                    ))
                })
                .map_err(|e| ResearchError::Storage(e.to_string()))?;
            for row in rows {
                let (sid, title, status, ts) =
                    row.map_err(|e| ResearchError::Storage(e.to_string()))?;
                hits.push(HistoryHit {
                    session_id: sid,
                    session_title: title.clone(),
                    kind: "session".to_string(),
                    snippet: format!("{title} [{status}]"),
                    timestamp: parse_dt(&ts),
                });
            }
        }

        hits.sort_by(|a, b| b.timestamp.cmp(&a.timestamp));
        hits.truncate(limit);
        Ok(hits)
    }
}

fn normalize_source_url(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.len() > 8 && trimmed.ends_with('/') {
        trimmed.trim_end_matches('/').to_string()
    } else {
        trimmed.to_string()
    }
}

fn parse_dt(raw: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(raw)
        .map(|d| d.with_timezone(&Utc))
        .unwrap_or_else(|_| Utc::now())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn persists_and_resumes_provider_independent_session() {
        let dir = tempdir().unwrap();
        let store = SqliteStore::open(dir.path().join("state.db")).unwrap();

        let session = store
            .create_session("Test research", "/tmp/ws", Some("openai".into()), Some("gpt-4o".into()))
            .unwrap();
        store
            .append_message(&session.id, &Message::text(Role::User, "Compare Rust async runtimes"))
            .unwrap();

        // Switch provider mid-session
        store
            .update_session_model(&session.id, Some("anthropic"), Some("claude-sonnet-4-0"))
            .unwrap();

        let loaded = store.get_session(&session.id[..8]).unwrap();
        assert_eq!(loaded.provider_id.as_deref(), Some("anthropic"));
        assert_eq!(loaded.model_id.as_deref(), Some("claude-sonnet-4-0"));

        let msgs = store.load_messages(&loaded.id).unwrap();
        assert_eq!(msgs.len(), 1);
        assert_eq!(msgs[0].text_content(), "Compare Rust async runtimes");
    }

    #[test]
    fn prunes_empty_placeholder_sessions_without_touching_populated_ones() {
        let dir = tempdir().unwrap();
        let store = SqliteStore::open(dir.path().join("state.db")).unwrap();

        let empty_a = store
            .create_session("New Research Session", "/tmp/ws", None, None)
            .unwrap();
        let empty_keep = store
            .create_session("New Research Session", "/tmp/ws", None, None)
            .unwrap();
        let non_empty_placeholder = store
            .create_session("New Research Session", "/tmp/ws", None, None)
            .unwrap();
        store
            .append_message(&non_empty_placeholder.id, &Message::text(Role::User, "hello"))
            .unwrap();

        let removed = store.prune_empty_sessions(Some(&empty_keep.id)).unwrap();
        assert_eq!(removed, 1);

        let remaining = store.list_sessions(10).unwrap();
        let ids: Vec<&str> = remaining.iter().map(|s| s.id.as_str()).collect();
        assert!(!ids.contains(&empty_a.id.as_str()));
        assert!(ids.contains(&empty_keep.id.as_str()));
        assert!(ids.contains(&non_empty_placeholder.id.as_str()));
    }
}
