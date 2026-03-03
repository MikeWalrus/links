use links_agent::AgentEvent;

use crate::types::{AgentChatItem, AgentHighlightSpan};

pub fn event_to_chat_items(event: &AgentEvent, next_id: &mut u64) -> Vec<AgentChatItem> {
    let mut items = Vec::new();
    match event {
        AgentEvent::RequestStarted {
            task_type,
            model,
            system_prompt,
            instruction,
        } => {
            items.push(AgentChatItem {
                id: take_next_id(next_id),
                role: "system".to_string(),
                title: format!("Request started ({task_type})"),
                summary: format!("model={model}"),
                raw: format!("System Prompt:\n{system_prompt}\n\nInstruction:\n{instruction}"),
                payload: None,
                expanded: false,
            });
        }
        AgentEvent::ToolCall {
            name,
            call_id,
            arguments,
        } => {
            items.push(AgentChatItem {
                id: take_next_id(next_id),
                role: "tool".to_string(),
                title: format!("Tool call: {name}"),
                summary: format!("call_id={call_id}"),
                raw: arguments.clone(),
                payload: None,
                expanded: false,
            });
        }
        AgentEvent::ToolResult {
            call_id,
            status,
            stdout,
            stderr,
            payload,
        } => {
            let raw = format!("status={status}\nstdout:\n{stdout}\n\nstderr:\n{stderr}");
            items.push(AgentChatItem {
                id: take_next_id(next_id),
                role: "tool".to_string(),
                title: "Tool result".to_string(),
                summary: format!("call_id={call_id} status={status}"),
                raw,
                payload: Some(payload.clone()),
                expanded: false,
            });
        }
        AgentEvent::ModelRequest { payload } => {
            items.push(AgentChatItem {
                id: take_next_id(next_id),
                role: "system".to_string(),
                title: "Model request".to_string(),
                summary: "payload".to_string(),
                raw: payload.clone(),
                payload: Some(payload.clone()),
                expanded: false,
            });
        }
        AgentEvent::ModelResponse { payload } => {
            items.push(AgentChatItem {
                id: take_next_id(next_id),
                role: "system".to_string(),
                title: "Model response".to_string(),
                summary: "payload".to_string(),
                raw: payload.clone(),
                payload: Some(payload.clone()),
                expanded: false,
            });
        }
        AgentEvent::Response {
            output_text,
            payload,
        } => {
            items.push(AgentChatItem {
                id: take_next_id(next_id),
                role: "assistant".to_string(),
                title: "Model output".to_string(),
                summary: output_text.lines().next().unwrap_or("").to_string(),
                raw: output_text.clone(),
                payload: payload.clone(),
                expanded: false,
            });
        }
        AgentEvent::ModelOutputItem { item_type, content } => {
            items.push(AgentChatItem {
                id: take_next_id(next_id),
                role: "system".to_string(),
                title: format!("Model output item: {item_type}"),
                summary: item_type.clone(),
                raw: content.clone(),
                payload: None,
                expanded: false,
            });
        }
        AgentEvent::Error { message } => {
            items.push(AgentChatItem {
                id: take_next_id(next_id),
                role: "error".to_string(),
                title: "Agent error".to_string(),
                summary: message.clone(),
                raw: message.clone(),
                payload: None,
                expanded: true,
            });
        }
    }
    items
}

pub fn take_next_id(next_id: &mut u64) -> u64 {
    let current = *next_id;
    *next_id = next_id.saturating_add(1);
    current
}

pub fn format_spans_summary(spans: &[AgentHighlightSpan]) -> String {
    spans
        .iter()
        .map(|s| format!("p{}:{}t", s.page, s.token_indexes.len()))
        .collect::<Vec<_>>()
        .join(", ")
}
