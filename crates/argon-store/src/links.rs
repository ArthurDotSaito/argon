use argon_core::PrRef;
use chrono::Utc;
use rusqlite::params;

use crate::Store;
use crate::error::Result;

fn normalized(pr: &PrRef) -> (String, i64) {
    (pr.repo.to_lowercase(), pr.number as i64)
}

impl Store {
    pub fn link_prs(&mut self, host: &str, a: &PrRef, b: &PrRef) -> Result<()> {
        let (a, b) = (normalized(a), normalized(b));
        if a == b {
            return Ok(());
        }
        let (low, high) = if a <= b { (a, b) } else { (b, a) };
        self.conn.execute(
            "INSERT OR IGNORE INTO pr_links (host, repo_a, number_a, repo_b, number_b, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                host,
                low.0,
                low.1,
                high.0,
                high.1,
                Utc::now().timestamp_millis()
            ],
        )?;
        Ok(())
    }

    pub fn unlink_prs(&mut self, host: &str, a: &PrRef, b: &PrRef) -> Result<()> {
        let (a, b) = (normalized(a), normalized(b));
        let (low, high) = if a <= b { (a, b) } else { (b, a) };
        self.conn.execute(
            "DELETE FROM pr_links
             WHERE host = ?1 AND repo_a = ?2 AND number_a = ?3 AND repo_b = ?4 AND number_b = ?5",
            params![host, low.0, low.1, high.0, high.1],
        )?;
        Ok(())
    }

    pub fn pr_links(&self, host: &str, pr: &PrRef) -> Result<Vec<PrRef>> {
        let (repo, number) = normalized(pr);
        let mut stmt = self.conn.prepare(
            "SELECT repo, number FROM (
                 SELECT repo_b AS repo, number_b AS number, created_at, rowid AS id FROM pr_links
                     WHERE host = ?1 AND repo_a = ?2 AND number_a = ?3
                 UNION ALL
                 SELECT repo_a, number_a, created_at, rowid FROM pr_links
                     WHERE host = ?1 AND repo_b = ?2 AND number_b = ?3
             ) ORDER BY created_at, id",
        )?;
        let rows = stmt.query_map(params![host, repo, number], |row| {
            Ok(PrRef {
                repo: row.get(0)?,
                number: row.get::<_, i64>(1)? as u64,
            })
        })?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }
}

#[cfg(test)]
#[path = "links_tests.rs"]
mod tests;
