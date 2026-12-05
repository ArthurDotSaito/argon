use std::time::Duration;

use argon_core::{Finding, PrRef, Severity, Side};
use chrono::Utc;
use rusqlite::{OptionalExtension, Row, Transaction, params};
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::Store;
use crate::agents::{FindingState, SessionStatus, StoredFinding, invalid};
use crate::error::Result;

const BUSY_TIMEOUT: Duration = Duration::from_secs(5);
const FINDING_COLUMNS: &str = "f.id, f.session_id, f.severity, f.path, f.line, f.side, f.title, \
     f.body, f.suggestion, f.state, f.target_pr_id, m.repo, m.number";
const FINDING_FROM: &str = "FROM findings f LEFT JOIN agent_session_members m
     ON m.session_id = f.session_id AND m.pr_id = f.target_pr_id";

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SessionWrite {
    pub session_id: String,
    pub events: Vec<(i64, String)>,
    pub status: Option<SessionStatus>,
    pub model: Option<String>,
}

fn target_ref(row: &Row<'_>) -> rusqlite::Result<Option<PrRef>> {
    let repo: Option<String> = row.get(11)?;
    let number: Option<i64> = row.get(12)?;
    Ok(repo
        .zip(number)
        .map(|(repo, number)| PrRef::new(&repo, u64::try_from(number).unwrap_or_default())))
}

fn finding_from_row(row: &Row<'_>) -> rusqlite::Result<StoredFinding> {
    let severity: String = row.get(2)?;
    let side: String = row.get(5)?;
    let state: String = row.get(9)?;
    Ok(StoredFinding {
        id: row.get(0)?,
        session_id: row.get(1)?,
        finding: Finding {
            severity: Severity::parse(&severity)
                .ok_or_else(|| invalid(2, "severity", &severity))?,
            file: row.get(3)?,
            line: row.get(4)?,
            side: Side::from_graphql(&side).ok_or_else(|| invalid(5, "side", &side))?,
            title: row.get(6)?,
            body: row.get(7)?,
            suggestion: row.get(8)?,
            target: target_ref(row)?,
        },
        state: FindingState::parse(&state).ok_or_else(|| invalid(9, "state", &state))?,
        target_pr_id: row.get(10)?,
    })
}

fn apply_write(tx: &Transaction<'_>, write: &SessionWrite, now: i64) -> Result<()> {
    {
        let mut insert = tx.prepare_cached(
            "INSERT INTO agent_events (session_id, seq, data) VALUES (?1, ?2, ?3)",
        )?;
        for (seq, data) in &write.events {
            insert.execute(params![write.session_id, seq, data])?;
        }
    }
    if let Some(status) = write.status {
        tx.execute(
            "UPDATE agent_sessions
                 SET status = ?1, failure_reason = CASE WHEN ?1 = 'failed' THEN failure_reason END
             WHERE id = ?2 AND status <> 'archived'",
            params![status.as_str(), write.session_id],
        )?;
    }
    if let Some(model) = &write.model {
        tx.execute(
            "UPDATE agent_sessions SET model = ?1 WHERE id = ?2",
            params![model, write.session_id],
        )?;
    }
    tx.execute(
        "UPDATE agent_sessions SET updated_at = ?1 WHERE id = ?2",
        params![now, write.session_id],
    )?;
    Ok(())
}

impl Store {
    pub fn tune_for_background_writes(&self) -> Result<()> {
        self.conn.pragma_update(None, "synchronous", "NORMAL")?;
        self.conn.busy_timeout(BUSY_TIMEOUT)?;
        Ok(())
    }

    pub fn append_batch(&mut self, writes: &[SessionWrite]) -> Result<()> {
        let now = Utc::now().timestamp_millis();
        let tx = self.conn.transaction()?;
        for write in writes {
            apply_write(&tx, write, now)?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn append_event<E: Serialize>(&mut self, id: &str, event: &E) -> Result<i64> {
        let seq = self.last_event_seq(id)? + 1;
        self.append_batch(&[SessionWrite {
            session_id: id.to_owned(),
            events: vec![(seq, serde_json::to_string(event)?)],
            ..SessionWrite::default()
        }])?;
        Ok(seq)
    }

    pub fn last_event_seq(&self, id: &str) -> Result<i64> {
        Ok(self.conn.query_row(
            "SELECT COALESCE(MAX(seq), 0) FROM agent_events WHERE session_id = ?1",
            params![id],
            |row| row.get(0),
        )?)
    }

    pub fn events<E: DeserializeOwned>(&self, id: &str) -> Result<Vec<E>> {
        Ok(self
            .events_since(id, 0)?
            .into_iter()
            .map(|(_, event)| event)
            .collect())
    }

    pub fn events_since<E: DeserializeOwned>(&self, id: &str, after: i64) -> Result<Vec<(i64, E)>> {
        let mut stmt = self.conn.prepare(
            "SELECT seq, data FROM agent_events WHERE session_id = ?1 AND seq > ?2 ORDER BY seq",
        )?;
        let rows = stmt
            .query_map(params![id, after], |row| {
                Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows
            .into_iter()
            .filter_map(|(seq, data)| match serde_json::from_str(&data) {
                Ok(event) => Some((seq, event)),
                Err(error) => {
                    tracing::warn!(
                        session = %id,
                        seq,
                        %error,
                        "skipping agent event that could not be decoded"
                    );
                    None
                }
            })
            .collect())
    }

    pub fn save_findings(&mut self, id: &str, findings: &[Finding]) -> Result<Vec<StoredFinding>> {
        let tx = self.conn.transaction()?;
        let mut saved = Vec::with_capacity(findings.len());
        for finding in findings {
            let target_pr_id = match finding.target.as_ref() {
                None => None,
                Some(target) => {
                    let member = tx
                        .query_row(
                            "SELECT pr_id FROM agent_session_members
                             WHERE session_id = ?1 AND repo = ?2 COLLATE NOCASE AND number = ?3",
                            params![id, target.repo, i64::try_from(target.number).unwrap_or(-1)],
                            |row| row.get::<_, String>(0),
                        )
                        .optional()?;
                    if member.is_none() {
                        tracing::warn!(
                            session = %id,
                            repo = %target.repo,
                            number = target.number,
                            title = %finding.title,
                            "dropping finding aimed at a PR that is not a session member"
                        );
                        continue;
                    }
                    member
                }
            };
            let existing = tx
                .query_row(
                    &format!(
                        "SELECT {FINDING_COLUMNS} {FINDING_FROM}
                         WHERE f.session_id = ?1 AND f.path = ?2 AND f.line = ?3 AND f.title = ?4
                           AND f.target_pr_id IS ?5"
                    ),
                    params![id, finding.file, finding.line, finding.title, target_pr_id],
                    finding_from_row,
                )
                .optional()?;
            if let Some(existing) = existing {
                saved.push(existing);
                continue;
            }
            tx.execute(
                "INSERT INTO findings
                    (session_id, severity, path, line, side, title, body, suggestion, state,
                     target_pr_id)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                params![
                    id,
                    finding.severity.as_str(),
                    finding.file,
                    finding.line,
                    finding.side.as_graphql(),
                    finding.title,
                    finding.body,
                    finding.suggestion,
                    FindingState::New.as_str(),
                    target_pr_id,
                ],
            )?;
            let row_id = tx.last_insert_rowid();
            saved.push(tx.query_row(
                &format!("SELECT {FINDING_COLUMNS} {FINDING_FROM} WHERE f.id = ?1"),
                params![row_id],
                finding_from_row,
            )?);
        }
        tx.commit()?;
        Ok(saved)
    }

    pub fn findings(&self, session_id: &str) -> Result<Vec<StoredFinding>> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {FINDING_COLUMNS} {FINDING_FROM} WHERE f.session_id = ?1 ORDER BY f.id"
        ))?;
        let rows = stmt
            .query_map(params![session_id], finding_from_row)?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn set_finding_state(&mut self, finding_id: i64, state: FindingState) -> Result<()> {
        self.conn.execute(
            "UPDATE findings SET state = ?1 WHERE id = ?2",
            params![state.as_str(), finding_id],
        )?;
        Ok(())
    }
}

#[cfg(test)]
#[path = "agent_log_tests.rs"]
mod tests;
