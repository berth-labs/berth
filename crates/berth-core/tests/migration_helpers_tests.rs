use chrono::{TimeZone, Utc};
use serde_json::{json, Value};
use berth_core::migration::{
    destination_path, ConversationNormalizer, DeterministicID, OriginMarker,
    DestinationProcessDetector,
};
use berth_core::models::*;
use std::collections::BTreeMap;

fn user_text(session: &str, ordinal: usize, text: &str) -> Message {
    Message {
        id: format!("{session}:{ordinal}"),
        session_id: session.to_string(),
        ordinal,
        role: MessageRole::User,
        timestamp: Some(Utc.with_ymd_and_hms(2026, 1, 1, 10, 0, 0).unwrap()),
        model: None,
        content_parts: vec![ContentPart::Text { text: text.to_string() }],
        metadata: BTreeMap::new(),
    }
}

#[test]
fn migration_deterministic_ids_are_stable_and_shaped() {
    let first = DeterministicID::prefixed("ses", "session:s-1");
    let again = DeterministicID::prefixed("ses", "session:s-1");
    let other = DeterministicID::prefixed("ses", "session:s-2");
    assert_eq!(first, again);
    assert_ne!(first, other);
    assert!(first.starts_with("ses_"));
    assert_eq!(first.len(), 4 + 26);
    assert!(first[4..].chars().all(|c| c.is_ascii_alphanumeric()));
    assert_eq!(DeterministicID::prefixed_len("p", "seed", 8).len(), 2 + 8);

    let uuid = DeterministicID::uuid("seed");
    assert_eq!(uuid.len(), 36);
    let chars: Vec<char> = uuid.chars().collect();
    assert_eq!(chars[8], '-');
    assert_eq!(chars[13], '-');
    assert_eq!(chars[18], '-');
    assert_eq!(chars[23], '-');
    assert_eq!(chars[14], '4');
    assert!(matches!(chars[19], '8' | '9' | 'a' | 'b'));

    assert_eq!(
        DeterministicID::sha1_hex("abc"),
        "a9993e364706816aba3e25717850c26c9cd0d89d"
    );
    assert_eq!(
        DeterministicID::seed(AgentKind::ClaudeCode, "origin", "session"),
        "claude-code:origin:session"
    );
}

#[test]
fn migration_origin_marker_round_trips_and_reads_legacy() {
    let metadata = OriginMarker::metadata(
        AgentKind::ClaudeCode,
        "origin-1",
        Some("parent-origin"),
        true,
    );
    assert!(metadata.contains_key(OriginMarker::METADATA_KEY));
    assert_eq!(
        metadata
            .get(OriginMarker::LEGACY_CLAUDE_KEY)
            .and_then(Value::as_str),
        Some("origin-1")
    );
    assert_eq!(
        metadata
            .get(OriginMarker::LEGACY_CLAUDE_PARENT_KEY)
            .and_then(Value::as_str),
        Some("parent-origin")
    );
    let parsed = OriginMarker::parse(&metadata).expect("parsed modern origin");
    assert_eq!(parsed.agent, Some(AgentKind::ClaudeCode));
    assert_eq!(parsed.id, "origin-1");
    assert_eq!(parsed.parent_id.as_deref(), Some("parent-origin"));

    let mut legacy = BTreeMap::new();
    legacy.insert(
        OriginMarker::LEGACY_CLAUDE_KEY.to_string(),
        Value::String("old-origin".to_string()),
    );
    legacy.insert(
        OriginMarker::LEGACY_CLAUDE_PARENT_KEY.to_string(),
        Value::String("old-parent".to_string()),
    );
    let parsed = OriginMarker::parse(&legacy).expect("legacy claude origin");
    assert_eq!(parsed.agent, Some(AgentKind::ClaudeCode));
    assert_eq!(parsed.id, "old-origin");
    assert_eq!(parsed.parent_id.as_deref(), Some("old-parent"));

    let parsed = OriginMarker::parse_json(Some(r#"{"berth_origin":"plain"}"#))
        .expect("plain string origin");
    assert_eq!(parsed.agent, None);
    assert_eq!(parsed.id, "plain");
    assert_eq!(parsed.parent_id, None);

    let parsed = OriginMarker::parse_json(Some(
        r#"{"berth_origin":{"agent":"opencode","id":"o-1","parent":"p-1"}}"#,
    ))
    .expect("object origin");
    assert_eq!(parsed.agent, Some(AgentKind::OpenCode));
    assert_eq!(parsed.id, "o-1");
    assert_eq!(parsed.parent_id.as_deref(), Some("p-1"));
    assert!(OriginMarker::parse_json(Some("not json")).is_none());
}

#[test]
fn migration_conversation_normalizer_folds_tool_results() {
    let session = "claude-code:s1";
    let thought = Utc.with_ymd_and_hms(2026, 1, 1, 10, 0, 2).unwrap();
    let messages = vec![
        user_text(session, 0, "Fix it"),
        Message {
            id: format!("{session}:1"),
            session_id: session.to_string(),
            ordinal: 1,
            role: MessageRole::Assistant,
            timestamp: Some(thought),
            model: Some("claude-opus-test".to_string()),
            content_parts: vec![
                ContentPart::Reasoning { text: "plan".to_string() },
                ContentPart::Text { text: "Listing files.".to_string() },
                ContentPart::ToolCall {
                    call: ToolCall {
                        id: Some("t1".to_string()),
                        name: "Bash".to_string(),
                        input: json!({"command": "ls"}),
                        status: None,
                    },
                },
            ],
            metadata: BTreeMap::new(),
        },
        Message {
            id: format!("{session}:2"),
            session_id: session.to_string(),
            ordinal: 2,
            role: MessageRole::User,
            timestamp: None,
            model: None,
            content_parts: vec![ContentPart::ToolResult {
                result: ToolResult {
                    call_id: Some("t1".to_string()),
                    output: "a.txt".to_string(),
                    is_error: true,
                    raw: None,
                },
            }],
            metadata: BTreeMap::new(),
        },
        Message {
            id: format!("{session}:3"),
            session_id: session.to_string(),
            ordinal: 3,
            role: MessageRole::System,
            timestamp: None,
            model: None,
            content_parts: vec![ContentPart::Unknown {
                kind: "attachment:file".to_string(),
                raw: Value::Null,
            }],
            metadata: BTreeMap::new(),
        },
    ];

    let normalized = ConversationNormalizer::normalize(&messages);
    assert_eq!(normalized.turns.len(), 2);
    assert_eq!(normalized.user_prompt_count, 1);
    assert_eq!(normalized.tool_call_count, 1);
    assert_eq!(normalized.turns[0].role, MessageRole::User);
    assert_eq!(normalized.turns[0].texts, vec!["Fix it".to_string()]);
    assert_eq!(normalized.turns[1].reasoning, vec!["plan".to_string()]);
    assert_eq!(normalized.turns[1].texts, vec!["Listing files.".to_string()]);
    let tool = &normalized.turns[1].tools[0];
    assert_eq!(tool.call_id, "t1");
    assert_eq!(tool.name, "Bash");
    assert_eq!(tool.output, "a.txt");
    assert!(tool.is_error);
    assert_eq!(normalized.skipped.get("system message"), Some(&1));

    assert_eq!(
        ConversationNormalizer::object_input(Value::String("text".to_string())),
        json!({"input": "text"})
    );
    assert_eq!(
        ConversationNormalizer::object_input(Value::Bool(true)),
        json!({"input": true})
    );
    assert_eq!(
        ConversationNormalizer::object_input(json!({"a": 1})),
        json!({"a": 1})
    );
}

#[test]
fn migration_process_detector_parses_ps_output() {
    let output = "\
  101 /Applications/OpenCode.app/Contents/MacOS/OpenCode --serve
  102 /usr/local/bin/opencode serve
  103 /usr/local/bin/opencode-pty
  201 /usr/local/bin/claude --resume
  301 /Applications/ZCode.app/Contents/MacOS/zcode
  401 /opt/codex/bin/codex
  501 /Applications/Antigravity.app/Contents/MacOS/Antigravity
";
    let opencode = DestinationProcessDetector::running_processes_from_output(AgentKind::OpenCode, output);
    assert_eq!(
        opencode,
        vec![
            "desktop app, pid 101".to_string(),
            "CLI or server, pid 102".to_string()
        ]
    );
    let claude = DestinationProcessDetector::running_processes_from_output(AgentKind::ClaudeCode, output);
    assert_eq!(claude, vec!["pid 201".to_string()]);
    let zcode = DestinationProcessDetector::running_processes_from_output(AgentKind::Zcode, output);
    assert_eq!(zcode, vec!["pid 301".to_string()]);
    let codex = DestinationProcessDetector::running_processes_from_output(AgentKind::Codex, output);
    assert_eq!(codex, vec!["pid 401".to_string()]);
    let antigravity =
        DestinationProcessDetector::running_processes_from_output(AgentKind::Antigravity, output);
    assert_eq!(antigravity, vec!["pid 501".to_string()]);
}

#[test]
fn migration_destination_path_helper_prefers_store_for_databases_and_root_for_claude() {
    let mut claude = AgentInstallation::new(AgentKind::ClaudeCode);
    claude.root_path = Some("/home/.claude".to_string());
    claude.store_path = Some("/home/.claude/projects".to_string());
    assert_eq!(
        destination_path(Some(&claude)).as_deref(),
        Some("/home/.claude")
    );

    let mut opencode = AgentInstallation::new(AgentKind::OpenCode);
    opencode.root_path = Some("/home/.local/share/opencode".to_string());
    opencode.store_path = Some("/home/.local/share/opencode/opencode.db".to_string());
    assert_eq!(
        destination_path(Some(&opencode)).as_deref(),
        Some("/home/.local/share/opencode/opencode.db")
    );
    assert_eq!(destination_path(None), None);

    let mut codex = AgentInstallation::new(AgentKind::Codex);
    codex.root_path = Some("/home/.codex".to_string());
    assert_eq!(
        destination_path(Some(&codex)).as_deref(),
        Some("/home/.codex")
    );
}
