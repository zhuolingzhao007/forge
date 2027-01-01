use super::{Storage, StorageError};
use rusqlite::{params, OptionalExtension};

const LANE_COLUMNS: &str =
    "id, project_id, agent_id, title, thread_id, created_at, updated_at";

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentChatLane {
    pub id: String,
    pub project_id: String,
    pub agent_id: String,
    pub title: String,
    pub thread_id: String,
    pub created_at: i64,
    pub updated_at: i64,
}

fn map_lane(row: &rusqlite::Row<'_>) -> rusqlite::Result<AgentChatLane> {
    Ok(AgentChatLane {
        id: row.get(0)?,
        project_id: row.get(1)?,
        agent_id: row.get(2)?,
        title: row.get(3)?,
        thread_id: row.get(4)?,
        created_at: row.get(5)?,
        updated_at: row.get(6)?,
    })
}

impl Storage {
    pub fn agent_chat_lane_for_thread(
        &self,
        thread_id: &str,
    ) -> Result<Option<AgentChatLane>, StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            &format!("SELECT {LANE_COLUMNS} FROM agent_chat_lanes WHERE thread_id=?1"),
            params![thread_id],
            map_lane,
        )
        .optional()
        .map_err(Into::into)
    }

    pub fn list_agent_chat_lanes(
        &self,
        project_id: &str,
    ) -> Result<Vec<AgentChatLane>, StorageError> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(&format!(
            "SELECT {LANE_COLUMNS} FROM agent_chat_lanes WHERE project_id=?1 \
             ORDER BY updated_at DESC, created_at DESC, id ASC"
        ))?;
        let rows = stmt.query_map(params![project_id], map_lane)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    /// Open the default lane for `(project_id, agent_id)` (or always create a new
    /// one when `new_lane` is true). Runs under an IMMEDIATE transaction so two
    /// concurrent default opens cannot insert duplicate default lanes.
    pub fn open_agent_chat_lane(
        &self,
        project_id: &str,
        agent_id: &str,
        title: &str,
        new_lane: bool,
        new_id: &str,
        new_thread_id: &str,
        now: i64,
    ) -> Result<AgentChatLane, StorageError> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        if !new_lane {
            let existing = tx
                .query_row(
                    &format!(
                        "SELECT {LANE_COLUMNS} FROM agent_chat_lanes \
                         WHERE project_id=?1 AND agent_id=?2 \
                         ORDER BY created_at ASC, rowid ASC LIMIT 1"
                    ),
                    params![project_id, agent_id],
                    map_lane,
                )
                .optional()?;
            if let Some(lane) = existing {
                tx.commit()?;
                return Ok(lane);
            }
        }
        tx.execute(
            "INSERT INTO agent_chat_lanes(id, project_id, agent_id, title, thread_id, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![new_id, project_id, agent_id, title, new_thread_id, now, now],
        )?;
        tx.commit()?;
        Ok(AgentChatLane {
            id: new_id.to_string(),
            project_id: project_id.to_string(),
            agent_id: agent_id.to_string(),
            title: title.to_string(),
            thread_id: new_thread_id.to_string(),
            created_at: now,
            updated_at: now,
        })
    }
}
