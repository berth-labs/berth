use super::normalizer::{normalize, object_input};
use super::schema::*;
use super::store::{ZCodeStore, table_columns};
use crate::agents::{CoreError, CoreResult};
use crate::environment::display_path;
use crate::migration::{DestinationWriter, PreparedWrite, WriteReceipt, WriterInput};
use crate::models::*;
use rusqlite::types::Value as SqlValue;
use rusqlite::{Connection, params_from_iter};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::time::Duration;

pub struct ZCodeWriter;

impl ZCodeWriter {
    pub const WRITER_VERSION: &'static str = "zcode-1";

    pub fn new() -> Self {
        Self
    }
}

impl Default for ZCodeWriter {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Debug, Default)]
pub struct ZCodePayload {
    pub sessions: Vec<ZCodeSessionRow>,
    pub messages: Vec<ZCodeMessageRow>,
    pub parts: Vec<ZCodePartRow>,
}

#[derive(Debug)]
pub struct ZCodeSessionRow {
    pub id: String,
    pub project_id: String,
    pub parent_id: Option<String>,
    pub slug: String,
    pub directory: String,
    pub title: String,
    pub version: String,
    pub task_type: String,
    pub time_created: i64,
    pub time_updated: i64,
}

#[derive(Debug)]
pub struct ZCodeMessageRow {
    pub id: String,
    pub session_id: String,
    pub time: i64,
    pub data: String,
}

#[derive(Debug)]
pub struct ZCodePartRow {
    pub id: String,
    pub message_id: String,
    pub session_id: String,
    pub time: i64,
    pub data: String,
}

impl DestinationWriter for ZCodeWriter {
    fn kind(&self) -> AgentKind {
        AgentKind::Zcode
    }

    fn writer_version(&self) -> String {
        Self::WRITER_VERSION.to_string()
    }

    fn prepare(
        &self,
        inputs: &[WriterInput],
        _destination: &Path,
        _existing_project_ids: &BTreeSet<String>,
    ) -> CoreResult<PreparedWrite> {
        let mut payload = ZCodePayload::default();
        let mut counts = LegacyCounts::default();
        let mut skipped: BTreeMap<String, usize> = BTreeMap::new();
        let mut ids: BTreeMap<String, String> = BTreeMap::new();
        let mut part_counter: usize = 0;

        for input in inputs {
            let session = &input.session;
            let origin = session.original_id.clone();
            let target_id = session_id(session.agent, &origin);
            ids.insert(origin.clone(), target_id.clone());
            let conversation = normalize(&input.messages);
            let created = millis_from_date(session.created_at.as_ref());
            let updated = millis_from_date(session.updated_at.as_ref()).max(created);
            let parent_origin = session
                .parent_session_id
                .as_deref()
                .map(origin_id_from_composite_id);

            let slug: String = target_id
                .chars()
                .rev()
                .take(12)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect();

            payload.sessions.push(ZCodeSessionRow {
                id: target_id.clone(),
                project_id: project_id_for_path(&session.project_path),
                parent_id: input.parent_target_id.clone(),
                slug,
                directory: session.project_path.clone(),
                title: session.title.clone(),
                version: "berth-migrated".to_string(),
                task_type: if session.is_subagent {
                    "subagent_child".to_string()
                } else {
                    "interactive".to_string()
                },
                time_created: created,
                time_updated: updated,
            });

            let mut first = true;
            for turn in &conversation.turns {
                let turn_millis = millis_from_date(turn.timestamp.as_ref());
                let time = if turn_millis == 0 {
                    created
                } else {
                    turn_millis
                };
                let message_id = message_id(session.agent, &origin, turn.source_ordinal);
                let mut data = Map::new();
                data.insert(
                    "role".to_string(),
                    Value::String(match turn.role {
                        MessageRole::User => "user".to_string(),
                        _ => "assistant".to_string(),
                    }),
                );
                data.insert("time".to_string(), serde_json::json!({ "created": time }));
                data.insert(
                    "agent".to_string(),
                    Value::String("zcode-agent".to_string()),
                );
                if first {
                    data.insert(
                        "metadata".to_string(),
                        Value::Object(origin_metadata(
                            session.agent,
                            &origin,
                            parent_origin.as_deref(),
                            session.is_subagent,
                        )),
                    );
                    first = false;
                }
                if turn.role == MessageRole::Assistant {
                    data.insert(
                        "time".to_string(),
                        serde_json::json!({ "created": time, "completed": time }),
                    );
                    data.insert(
                        "modelID".to_string(),
                        Value::String(
                            turn.model
                                .clone()
                                .or_else(|| session.model.clone())
                                .unwrap_or_default(),
                        ),
                    );
                    data.insert(
                        "finish".to_string(),
                        Value::String(
                            if turn.tools.is_empty() {
                                "stop"
                            } else {
                                "tool-calls"
                            }
                            .to_string(),
                        ),
                    );
                } else {
                    data.insert(
                        "semantics".to_string(),
                        serde_json::json!({
                            "origin": "real_user",
                            "kind": "user_prompt",
                            "uiVisibility": "visible",
                            "providerVisibility": "visible",
                            "transcriptVisibility": "visible",
                        }),
                    );
                }
                let data_text = serde_json::to_string(&Value::Object(data)).unwrap_or_default();
                payload.messages.push(ZCodeMessageRow {
                    id: message_id.clone(),
                    session_id: target_id.clone(),
                    time,
                    data: data_text,
                });

                let mut add_part = |object: Value, role: &str| {
                    part_counter += 1;
                    payload.parts.push(ZCodePartRow {
                        id: part_id(part_counter, session.agent, &origin, role),
                        message_id: message_id.clone(),
                        session_id: target_id.clone(),
                        time,
                        data: serde_json::to_string(&object).unwrap_or_default(),
                    });
                };

                if turn.role == MessageRole::Assistant {
                    add_part(
                        serde_json::json!({
                            "type": "step-start",
                            "time": { "start": time, "end": time },
                        }),
                        &format!("step-start:{message_id}"),
                    );
                }
                for (index, text) in turn.reasoning.iter().enumerate() {
                    add_part(
                        serde_json::json!({
                            "type": "reasoning",
                            "text": text,
                            "time": { "start": time, "end": time },
                        }),
                        &format!("reasoning:{message_id}:{index}"),
                    );
                }
                for (index, text) in turn.texts.iter().enumerate() {
                    add_part(
                        serde_json::json!({
                            "type": "text",
                            "text": text,
                            "time": { "start": time, "end": time },
                        }),
                        &format!("text:{message_id}:{index}"),
                    );
                }
                for tool in &turn.tools {
                    add_part(
                        serde_json::json!({
                            "type": "tool",
                            "callID": tool.call_id,
                            "tool": tool.name,
                            "state": {
                                "status": if tool.is_error { "error" } else { "completed" },
                                "input": object_input(&tool.input),
                                "output": tool.output,
                                "title": tool.name,
                                "time": { "start": time, "end": time },
                            },
                        }),
                        &format!("tool:{message_id}:{}", tool.call_id),
                    );
                    counts.tool_calls += 1;
                }
                if turn.role == MessageRole::Assistant {
                    add_part(
                        serde_json::json!({
                            "type": "step-finish",
                            "reason": if turn.tools.is_empty() { "stop" } else { "tool-calls" },
                            "time": { "start": time, "end": time },
                        }),
                        &format!("step-finish:{message_id}"),
                    );
                }
                counts.messages += 1;
                if turn.role == MessageRole::User {
                    counts.user_messages += 1;
                }
            }
            counts.sessions += 1;
            for (reason, count) in conversation.skipped {
                *skipped.entry(reason).or_insert(0) += count;
            }
        }
        counts.parts = payload.parts.len();
        Ok(PreparedWrite {
            counts,
            skipped,
            target_id_by_origin: ids,
            payload: Box::new(payload),
        })
    }

    fn apply(&self, prepared: &PreparedWrite, destination: &Path) -> CoreResult<WriteReceipt> {
        let Some(payload) = prepared.payload.downcast_ref::<ZCodePayload>() else {
            return Err(CoreError::msg("The ZCode payload was missing."));
        };
        if !destination.exists() {
            return Err(CoreError::msg(format!(
                "The destination store was not found at {}.",
                display_path(destination)
            )));
        }
        let status = ZCodeStore::new(destination).writer_status(Self::WRITER_VERSION)?;
        if !status.is_ready {
            return Err(CoreError::msg(status.detail));
        }

        let mut conn = Connection::open(destination)?;
        conn.busy_timeout(Duration::from_secs(5))?;
        let tx = conn.transaction()?;

        let existing: BTreeSet<String> = {
            let mut stmt = tx.prepare("SELECT id FROM session")?;
            let mapped = stmt.query_map([], |row| row.get::<_, Option<String>>(0))?;
            let mut sessions = BTreeSet::new();
            for row in mapped {
                if let Some(id) = row? {
                    sessions.insert(id);
                }
            }
            sessions
        };
        let session_columns = table_columns(&tx, "session")?;

        for session in &payload.sessions {
            if existing.contains(&session.id) {
                continue;
            }
            let mut columns: Vec<&str> = vec![
                "id",
                "project_id",
                "parent_id",
                "slug",
                "directory",
                "title",
                "version",
                "time_created",
                "time_updated",
            ];
            let mut values: Vec<SqlValue> = vec![
                SqlValue::Text(session.id.clone()),
                SqlValue::Text(session.project_id.clone()),
                session
                    .parent_id
                    .clone()
                    .map(SqlValue::Text)
                    .unwrap_or(SqlValue::Null),
                SqlValue::Text(session.slug.clone()),
                SqlValue::Text(session.directory.clone()),
                SqlValue::Text(session.title.clone()),
                SqlValue::Text(session.version.clone()),
                SqlValue::Integer(session.time_created),
                SqlValue::Integer(session.time_updated),
            ];
            if session_columns.contains("task_type") {
                columns.push("task_type");
                values.push(SqlValue::Text(session.task_type.clone()));
            }
            if session_columns.contains("title_source") {
                columns.push("title_source");
                values.push(SqlValue::Text("first_input".to_string()));
            }
            if session_columns.contains("path") {
                columns.push("path");
                values.push(SqlValue::Text(session.directory.clone()));
            }
            let mut writable_columns: Vec<&str> = Vec::new();
            let mut writable_values: Vec<SqlValue> = Vec::new();
            for (column, value) in columns.into_iter().zip(values.into_iter()) {
                if session_columns.contains(column) {
                    writable_columns.push(column);
                    writable_values.push(value);
                }
            }
            if writable_columns.is_empty() {
                return Err(CoreError::msg("No writable columns on session."));
            }
            let placeholders = vec!["?"; writable_columns.len()].join(", ");
            let sql = format!(
                "INSERT INTO session ({}) VALUES ({placeholders})",
                writable_columns.join(", ")
            );
            tx.execute(&sql, params_from_iter(writable_values.iter()))?;
        }

        let payload_ids: BTreeSet<String> = payload
            .sessions
            .iter()
            .map(|session| session.id.clone())
            .collect();
        let skipped_sessions: BTreeSet<String> =
            payload_ids.intersection(&existing).cloned().collect();

        let message_columns = table_columns(&tx, "message")?;
        for message in &payload.messages {
            if skipped_sessions.contains(&message.session_id) {
                continue;
            }
            insert_row(
                &tx,
                "message",
                &message_columns,
                vec![
                    ("data", SqlValue::Text(message.data.clone())),
                    ("id", SqlValue::Text(message.id.clone())),
                    ("session_id", SqlValue::Text(message.session_id.clone())),
                    ("sequence", SqlValue::Null),
                    ("time_created", SqlValue::Integer(message.time)),
                    ("time_updated", SqlValue::Integer(message.time)),
                ],
            )?;
        }

        let part_columns = table_columns(&tx, "part")?;
        for part in &payload.parts {
            if skipped_sessions.contains(&part.session_id) {
                continue;
            }
            insert_row(
                &tx,
                "part",
                &part_columns,
                vec![
                    ("data", SqlValue::Text(part.data.clone())),
                    ("id", SqlValue::Text(part.id.clone())),
                    ("message_id", SqlValue::Text(part.message_id.clone())),
                    ("sequence", SqlValue::Null),
                    ("session_id", SqlValue::Text(part.session_id.clone())),
                    ("time_created", SqlValue::Integer(part.time)),
                    ("time_updated", SqlValue::Integer(part.time)),
                ],
            )?;
        }

        tx.commit()?;
        Ok(WriteReceipt {
            created_paths: Vec::new(),
        })
    }
}

fn insert_row(
    conn: &Connection,
    table: &str,
    existing: &BTreeSet<String>,
    values: Vec<(&str, SqlValue)>,
) -> CoreResult<()> {
    let mut entries: Vec<(&str, SqlValue)> = values
        .into_iter()
        .filter(|(column, _)| existing.contains(*column))
        .collect();
    entries.sort_by(|a, b| a.0.cmp(b.0));
    if entries.is_empty() {
        return Err(CoreError::msg(format!("No writable columns on {table}.")));
    }
    let columns: Vec<&str> = entries.iter().map(|(column, _)| *column).collect();
    let placeholders = vec!["?"; columns.len()].join(", ");
    let sql = format!(
        "INSERT INTO {table} ({}) VALUES ({placeholders})",
        columns.join(", ")
    );
    let arguments: Vec<SqlValue> = entries.into_iter().map(|(_, value)| value).collect();
    conn.execute(&sql, params_from_iter(arguments.iter()))?;
    Ok(())
}
