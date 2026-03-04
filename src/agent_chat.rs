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
                title: format!("{task_type}"),
                summary: model.clone(),
                raw: format!("System Prompt:\n{system_prompt}\n\nInstruction:\n{instruction}"),
                payload: None,
                expanded: false,
            });
        }
        AgentEvent::ToolCall {
            name,
            call_id: _,
            arguments,
        } => {
            let summary = if name == "shell" {
                serde_json::from_str::<serde_json::Value>(arguments)
                    .ok()
                    .and_then(|v| v["command"].as_str().map(|s| format!("$ {s}")))
                    .unwrap_or_else(|| compact_json(arguments, 120))
            } else {
                compact_json(arguments, 120)
            };
            items.push(AgentChatItem {
                id: take_next_id(next_id),
                role: "tool-call".to_string(),
                title: name.clone(),
                summary,
                raw: arguments.clone(),
                payload: None,
                expanded: false,
            });
        }
        AgentEvent::ToolResult {
            call_id: _,
            status,
            stdout,
            stderr,
            payload,
        } => {
            let title = if *status == 0 {
                format!("✓ {status}")
            } else {
                format!("✗ {status}")
            };
            let summary = if !stdout.is_empty() {
                first_line_with_count(stdout)
            } else if !stderr.is_empty() {
                first_line_with_count(stderr)
            } else {
                String::new()
            };
            let raw = match (stdout.is_empty(), stderr.is_empty()) {
                (false, false) => format!("{stdout}\nstderr:\n{stderr}"),
                (true, false) => format!("stderr:\n{stderr}"),
                _ => stdout.clone(),
            };
            items.push(AgentChatItem {
                id: take_next_id(next_id),
                role: "tool-result".to_string(),
                title,
                summary,
                raw,
                payload: if payload.is_empty() {
                    None
                } else {
                    Some(payload.clone())
                },
                expanded: false,
            });
        }
        AgentEvent::ModelRequest { payload } => {
            items.push(AgentChatItem {
                id: take_next_id(next_id),
                role: "network".to_string(),
                title: "→".to_string(),
                summary: payload_summary(payload),
                raw: payload.clone(),
                payload: Some(payload.clone()),
                expanded: false,
            });
        }
        AgentEvent::ModelResponse { payload } => {
            items.push(AgentChatItem {
                id: take_next_id(next_id),
                role: "network".to_string(),
                title: "←".to_string(),
                summary: payload_summary(payload),
                raw: payload.clone(),
                payload: Some(payload.clone()),
                expanded: false,
            });
        }
        // ModelOutputItem is per-streaming-chunk noise — omit
        AgentEvent::ModelOutputItem { .. } => {}
        AgentEvent::Response {
            output_text,
            payload,
        } => {
            items.push(AgentChatItem {
                id: take_next_id(next_id),
                role: "assistant".to_string(),
                title: "Response".to_string(),
                summary: output_text.lines().next().unwrap_or("").to_string(),
                raw: output_text.clone(),
                payload: payload.clone(),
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

// ── helpers ───────────────────────────────────────────────────────────────────

fn payload_summary(payload: &str) -> String {
    if let Ok(v) = serde_json::from_str::<serde_json::Value>(payload) {
        // Response: extract token usage
        if let Some(usage) = v.get("usage") {
            let inp = usage
                .get("input_tokens")
                .or_else(|| usage.get("prompt_tokens"))
                .and_then(|v| v.as_u64());
            let out = usage
                .get("output_tokens")
                .or_else(|| usage.get("completion_tokens"))
                .and_then(|v| v.as_u64());
            if let (Some(i), Some(o)) = (inp, out) {
                return format!("{i} in · {o} out tokens");
            }
        }
        // Request: count messages
        if let Some(msgs) = v.get("messages").and_then(|m| m.as_array()) {
            return format!("{} messages", msgs.len());
        }
    }
    format!("{} bytes", payload.len())
}

fn first_line_with_count(text: &str) -> String {
    let mut lines = text.lines();
    let first = lines.next().unwrap_or("").trim();
    let rest = lines.count();
    if rest > 0 {
        format!("{first}  (+{rest})")
    } else {
        first.to_string()
    }
}

/// Flatten and truncate JSON to a single line for inline display.
fn compact_json(json: &str, max_chars: usize) -> String {
    let flat: String = json
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if flat.chars().count() > max_chars {
        let truncated: String = flat.chars().take(max_chars).collect();
        format!("{truncated}…")
    } else {
        flat
    }
}
