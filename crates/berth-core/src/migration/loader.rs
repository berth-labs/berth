use crate::agents::{AgentAdapter, CoreResult};
use crate::models::{Message, SessionSummary, SourceIssue};

#[derive(Debug, Clone, Default)]
pub struct LoadedMessages {
    pub messages: Vec<Message>,
    pub issues: Vec<SourceIssue>,
}

/// Reads every page of a session through its adapter parser.
pub struct MessageLoader;

impl MessageLoader {
    pub fn all(session: &SessionSummary, parser: &dyn AgentAdapter) -> CoreResult<LoadedMessages> {
        let mut messages = Vec::new();
        let mut issues = Vec::new();
        let mut offset = 0usize;
        loop {
            let page = parser.page(session, offset, 500)?;
            messages.extend(page.messages);
            issues.extend(page.issues);
            match page.next_offset {
                Some(next) => {
                    if next == offset {
                        // Defensive: never loop forever on a misbehaving parser.
                        break;
                    }
                    offset = next;
                }
                None => break,
            }
        }
        Ok(LoadedMessages { messages, issues })
    }
}
