use super::*;
use std::time::{Duration, Instant};

pub(super) fn configure(conn: &Connection, on_disk: bool) -> Result<(), StorageError> {
    let timeout = Duration::from_secs(5);
    conn.busy_timeout(timeout)?;
    conn.pragma_update(None, "foreign_keys", "ON")?;
    check_setting(conn, "foreign_keys", 1)?;
    if on_disk {
        // Concurrent first opens can race the switch from DELETE to WAL. SQLite
        // may return BUSY for the lock upgrade without invoking its busy handler.
        let start = Instant::now();
        let journal: String = loop {
            match conn.pragma_update_and_check(None, "journal_mode", "WAL", |r| r.get(0)) {
                Err(err)
                    if err.sqlite_error_code() == Some(rusqlite::ErrorCode::DatabaseBusy)
                        && start.elapsed() < timeout =>
                {
                    std::thread::sleep(Duration::from_millis(10))
                }
                result => break result?,
            }
        };
        if !journal.eq_ignore_ascii_case("wal") {
            return Err(StorageError::InvalidValue(format!(
                "expected WAL, got {journal}"
            )));
        }
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        check_setting(conn, "synchronous", 1)?;
    }
    Ok(())
}

fn check_setting(conn: &Connection, name: &str, expected: i64) -> Result<(), StorageError> {
    let value: i64 = conn.pragma_query_value(None, name, |r| r.get(0))?;
    if value != expected {
        return Err(StorageError::InvalidValue(format!(
            "PRAGMA {name}={value}, expected {expected}"
        )));
    }
    Ok(())
}

pub(super) fn apply(conn: &Connection, version: &str, sql: &str) -> Result<(), StorageError> {
    match version {
        "0032_mission_projection_pk" => {
            // The original migration owns a transaction. Run its body under
            // the registry transaction so COMMIT also covers its version row.
            let body = sql
                .split_once("BEGIN IMMEDIATE;")
                .and_then(|(_, body)| body.trim().strip_suffix("COMMIT;"))
                .ok_or_else(|| StorageError::InvalidValue(version.into()))?;
            conn.execute_batch(body)?;
        }
        // These historical migrations could commit individual statements before
        // registering their version. Only these fixed scripts have simple ';'
        // delimiters (no triggers or embedded semicolons).
        "0021_run_threads"
        | "0025_evolution_evidence"
        | "0026_knowledge_memory"
        | "0027_memory_layer"
        | "0028_mission_kernel"
        | "0029_mission_learning"
        | "0030_mission_trace"
        | "0031_edit_journal_workspace"
        | "0033_opportunity_project_scope"
        | "0036_project_workspaces" => {
            for statement in sql.split_terminator(';') {
                let ddl = statement
                    .lines()
                    .filter(|line| !line.trim_start().starts_with("--"))
                    .collect::<Vec<_>>()
                    .join("\n");
                let ddl = ddl.trim();
                if !ddl.is_empty() && !already_applied(conn, ddl)? {
                    conn.execute_batch(ddl)?;
                }
            }
        }
        _ => conn.execute_batch(sql)?,
    }
    Ok(())
}

fn schema_sql(conn: &Connection, name: &str) -> Result<Option<String>, StorageError> {
    Ok(conn
        .query_row(
            "SELECT sql FROM sqlite_schema WHERE name=?1 AND type IN ('table','index')",
            [name],
            |row| row.get(0),
        )
        .optional()?)
}

fn normalized(sql: &str) -> String {
    // SQLite omits IF NOT EXISTS and quotes identifiers after ALTER ... RENAME.
    // Inside quoted defaults, even a single space changes the stored value.
    let sql = sql
        .trim()
        .replace("CREATE TABLE IF NOT EXISTS ", "CREATE TABLE ")
        .replace("CREATE INDEX IF NOT EXISTS ", "CREATE INDEX ");
    let mut quoted = false;
    let mut out = String::new();
    for ch in sql.chars() {
        if ch == '\'' {
            quoted = !quoted;
        }
        if !quoted && ch.is_whitespace() {
            if !out.ends_with(' ') {
                out.push(' ');
            }
        } else if quoted || ch != '"' {
            out.push(ch);
        }
    }
    out
}

fn already_applied(conn: &Connection, ddl: &str) -> Result<bool, StorageError> {
    let words: Vec<_> = ddl.split_whitespace().collect();
    let mismatch = |name: &str| {
        StorageError::InvalidValue(format!("incompatible migration schema for {name}"))
    };
    match words.as_slice() {
        ["ALTER", "TABLE", table, "ADD", "COLUMN", column, ..] => {
            let exists: bool = conn.query_row(
                "SELECT EXISTS(SELECT 1 FROM pragma_table_xinfo(?1) WHERE name=?2)",
                params![table, column],
                |row| row.get(0),
            )?;
            if !exists {
                return Ok(false);
            }
            // All historical added columns have scalar defaults. Compare the
            // full declaration including type, nullability and default value.
            let sql = schema_sql(conn, table)?.ok_or_else(|| mismatch(table))?;
            let expected = normalized(&words[5..].join(" "));
            if !sql
                .trim_end_matches(')')
                .split(',')
                .any(|part| normalized(part) == expected)
            {
                return Err(mismatch(&format!("{table}.{column}")));
            }
        }
        ["ALTER", "TABLE", _, "RENAME", "TO", legacy] => {
            let Some(sql) = schema_sql(conn, legacy)? else {
                return Ok(false);
            };
            let initial = include_str!("../../../migrations/0010_missions.sql");
            let expected = initial
                .replace("mission_handoffs", "legacy_mission_handoffs")
                .replace("missions", "legacy_missions");
            // Foreign key references change only after the second rename.
            let actual =
                normalized(&sql.replace("REFERENCES missions", "REFERENCES legacy_missions"));
            if !expected.split(';').any(|part| normalized(part) == actual) {
                return Err(mismatch(legacy));
            }
        }
        ["CREATE", "TABLE" | "INDEX", ..] => {
            let name = if words[2] == "IF" { words[5] } else { words[2] };
            let Some(sql) = schema_sql(conn, name)? else {
                return Ok(false);
            };
            if normalized(&sql) != normalized(ddl) {
                return Err(mismatch(name));
            }
        }
        _ => return Ok(false),
    }
    Ok(true)
}
