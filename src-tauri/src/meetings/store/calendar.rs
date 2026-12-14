use super::MeetingsStore;
use crate::meetings::calendar::Invitation;
use anyhow::Result;
use rusqlite::{params, Connection, OptionalExtension};

// Only the application's queries use this projection. MCP sees neither the
// event title nor a calendar-only match through the shared full-text index.
pub(super) const DISPLAY_TITLE: &str = "CASE WHEN title_edited = 1 THEN title ELSE COALESCE(
        (SELECT event_title FROM meeting_calendar WHERE meeting_id = meetings.id), title) END";

fn names(conn: &Connection, id: i64) -> Result<Vec<String>> {
    let json: Option<String> = conn
        .query_row(
            "SELECT invitees FROM meeting_calendar WHERE meeting_id = ?1",
            [id],
            |row| row.get(0),
        )
        .optional()?;
    Ok(json
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default())
}

pub(super) fn suggestion(conn: &Connection, id: i64) -> Result<Option<String>> {
    let mut names = names(conn, id)?;
    Ok(if names.len() == 1 { names.pop() } else { None })
}

impl MeetingsStore {
    pub(in crate::meetings) fn save_invitation(
        &self,
        id: i64,
        invitation: &Invitation,
    ) -> Result<()> {
        self.connection()?.execute(
            "INSERT INTO meeting_calendar (meeting_id,event_title,invitees)
             SELECT id,?2,?3 FROM meetings WHERE id = ?1 ON CONFLICT(meeting_id) DO NOTHING",
            params![
                id,
                invitation.title,
                serde_json::to_string(&invitation.people)?
            ],
        )?;
        Ok(())
    }

    pub(in crate::meetings) fn invitees(&self, id: i64) -> Result<Vec<String>> {
        names(&self.connection()?, id)
    }
}
