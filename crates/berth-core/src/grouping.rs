use crate::models::*;
use chrono::{DateTime, Datelike, TimeZone, Utc};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionGroupNode {
    pub session: SessionSummary,
    pub children: Vec<SessionSummary>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionGroup {
    pub id: String,
    pub name: String,
    pub path: String,
    pub path_is_inferred: bool,
    pub nodes: Vec<SessionGroupNode>,
    pub session_count: usize,
    pub latest_activity_at: Option<DateTime<Utc>>,
}

pub enum SessionGrouping {}

impl SessionGrouping {
    pub fn by_project(sessions: &[SessionSummary], projects: &[ProjectSummary], show_subagents: bool) -> Vec<SessionGroup> {
        let projects_by_id: HashMap<&str, &ProjectSummary> = projects.iter().map(|p| (p.id.as_str(), p)).collect();
        let main_ids: std::collections::HashSet<&str> =
            sessions.iter().filter(|s| !s.is_subagent).map(|s| s.id.as_str()).collect();

        let mut children_by_parent: HashMap<&str, Vec<SessionSummary>> = HashMap::new();
        if show_subagents {
            for s in sessions.iter().filter(|s| s.is_subagent) {
                if let Some(parent) = s.parent_session_id.as_deref() {
                    if main_ids.contains(parent) {
                        children_by_parent.entry(parent).or_default().push(s.clone());
                    }
                }
            }
        }

        let mut nodes_by_project: HashMap<String, Vec<SessionGroupNode>> = HashMap::new();
        for session in sessions {
            if !session.is_subagent {
                let children = if show_subagents {
                    children_by_parent.get(session.id.as_str()).cloned().unwrap_or_default()
                } else {
                    vec![]
                };
                nodes_by_project.entry(session.project_id.clone()).or_default().push(SessionGroupNode {
                    session: session.clone(),
                    children,
                });
            } else if show_subagents {
                let missing_parent = session
                    .parent_session_id
                    .as_deref()
                    .map(|p| !main_ids.contains(p))
                    .unwrap_or(true);
                if missing_parent {
                    nodes_by_project.entry(session.project_id.clone()).or_default().push(SessionGroupNode {
                        session: session.clone(),
                        children: vec![],
                    });
                }
            }
        }

        let mut groups: Vec<SessionGroup> = nodes_by_project
            .into_iter()
            .map(|(project_id, nodes)| {
                let project = projects_by_id.get(project_id.as_str()).copied();
                let path = nodes
                    .first()
                    .map(|n| n.session.project_path.clone())
                    .or_else(|| project.map(|p| p.path.clone()))
                    .unwrap_or_default();
                let name = project
                    .map(|p| p.name.clone())
                    .unwrap_or_else(|| std::path::Path::new(&path).file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default());
                let session_count = nodes.iter().map(|n| 1 + n.children.len()).sum();
                let latest = nodes
                    .iter()
                    .flat_map(|n| std::iter::once(&n.session).chain(n.children.iter()))
                    .filter_map(|s| s.updated_at.or(s.created_at))
                    .max();
                SessionGroup {
                    id: project_id,
                    name,
                    path,
                    path_is_inferred: project.map(|p| p.path_is_inferred).unwrap_or(false),
                    nodes,
                    session_count,
                    latest_activity_at: latest,
                }
            })
            .collect();
        groups.sort_by(|a, b| {
            let da = a.latest_activity_at.unwrap_or(DateTime::<Utc>::MIN_UTC);
            let db = b.latest_activity_at.unwrap_or(DateTime::<Utc>::MIN_UTC);
            db.cmp(&da).then_with(|| a.name.cmp(&b.name)).then_with(|| a.id.cmp(&b.id))
        });
        groups
    }

    pub fn by_time(sessions: &[SessionSummary], show_subagents: bool) -> Vec<SessionGroup> {
        let visible: Vec<&SessionSummary> = sessions.iter().filter(|s| show_subagents || !s.is_subagent).collect();
        let mut by_day: HashMap<(i32, u32, u32), Vec<SessionGroupNode>> = HashMap::new();
        let mut unknown: Vec<SessionGroupNode> = Vec::new();
        for session in visible {
            match session.updated_at.or(session.created_at) {
                Some(activity) => {
                    let date = activity.date_naive();
                    by_day.entry((date.year(), date.month(), date.day())).or_default().push(SessionGroupNode {
                        session: session.clone(),
                        children: vec![],
                    });
                }
                None => unknown.push(SessionGroupNode { session: session.clone(), children: vec![] }),
            }
        }
        let mut keys: Vec<(i32, u32, u32)> = by_day.keys().copied().collect();
        keys.sort_by(|a, b| b.cmp(a));
        let mut groups: Vec<SessionGroup> = keys
            .into_iter()
            .map(|key| {
                let nodes = by_day.remove(&key).unwrap_or_default();
                let date = Utc.with_ymd_and_hms(key.0, key.1, key.2, 0, 0, 0).single().unwrap_or_else(Utc::now);
                let name = date.format("%b %-d, %Y").to_string();
                SessionGroup {
                    id: format!("day-{:04}-{:02}-{:02}", key.0, key.1, key.2),
                    name,
                    path: String::new(),
                    path_is_inferred: false,
                    session_count: nodes.len(),
                    nodes,
                    latest_activity_at: Some(date),
                }
            })
            .collect();
        if !unknown.is_empty() {
            groups.push(SessionGroup {
                id: "unknown".into(),
                name: "Unknown date".into(),
                path: String::new(),
                path_is_inferred: false,
                session_count: unknown.len(),
                nodes: unknown,
                latest_activity_at: None,
            });
        }
        groups
    }
}
