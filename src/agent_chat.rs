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
        AgentEvent::ContextCompacted {
            before_items,
            after_items,
            dropped_items,
            before_estimated_tokens,
            after_estimated_tokens,
            trigger_input_tokens,
            cached_input_tokens,
            reason,
        } => {
            let summary = format!(
                "{} -> {} est. tokens (dropped {} items)",
                before_estimated_tokens, after_estimated_tokens, dropped_items
            );
            let raw = format!(
                "reason: {reason}\nitems: {before_items} -> {after_items}\nestimated tokens: {before_estimated_tokens} -> {after_estimated_tokens}\ntrigger input tokens: {}\ncached input tokens: {}",
                trigger_input_tokens
                    .map(|v| v.to_string())
                    .unwrap_or_else(|| "n/a".to_string()),
                cached_input_tokens
                    .map(|v| v.to_string())
                    .unwrap_or_else(|| "n/a".to_string())
            );
            items.push(AgentChatItem {
                id: take_next_id(next_id),
                role: "network".to_string(),
                title: "↻".to_string(),
                summary,
                raw,
                payload: None,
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
        // Response: extract token usage (top-level or nested in envelope)
        if let Some(usage) = v
            .get("usage")
            .or_else(|| v.get("response").and_then(|r| r.get("usage")))
        {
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
            let cached = usage
                .get("cached_tokens")
                .or_else(|| {
                    usage
                        .get("input_tokens_details")
                        .and_then(|d| d.get("cached_tokens"))
                })
                .and_then(|v| v.as_u64());
            if let Some(i) = inp {
                if let Some(c) = cached {
                    return format!("{i} in · cached {c}");
                }
                return format!("{i} in");
            }
        }
        if let Some(ctx) = v.get("context") {
            let est = ctx
                .get("request_estimated_input_tokens")
                .or_else(|| ctx.get("estimated_input_tokens"))
                .and_then(|v| v.as_u64());
            let budget = ctx.get("input_budget_tokens").and_then(|v| v.as_u64());
            if let (Some(e), Some(b)) = (est, budget) {
                return format!("ctx {e}/{b} est tokens");
            }
        }
        // Request: count messages
        if let Some(msgs) = v.get("messages").and_then(|m| m.as_array()) {
            return format!("{} messages", msgs.len());
        }
        if let Some(req) = v.get("request") {
            if let Some(input) = req.get("input").and_then(|m| m.as_array()) {
                return format!("{} input items", input.len());
            }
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
    let flat: String = json.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() > max_chars {
        let truncated: String = flat.chars().take(max_chars).collect();
        format!("{truncated}…")
    } else {
        flat
    }
}
