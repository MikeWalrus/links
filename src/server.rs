use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;

use crate::config::{
    build_sandbox_paths, collect_absolute_files_recursively, collect_files_recursively,
    load_agent_config, load_file_locations, load_result_paths, resolve_path_from_config_location,
};
#[cfg(feature = "server")]
use crate::paper_code_links::apply_link_proposals_core;
#[cfg(feature = "server")]
use crate::paper_code_links::query_links_with_filters;
use crate::paper_code_links::reload_links_cache;
#[cfg(feature = "server")]
use crate::task_specs::TaskSpec;
use crate::text::render_result_filename;
use crate::types::{
    AgentEventsResponse, AgentServerRequest, AgentSessionStartResponse, ApplyLinkProposalsRequest,
    ApplyLinkProposalsResponse, CodeFileResponse, LinkProposalOutput, LinksWorkspaceResponse,
    PdfBytesResponse, QueryLinksRequest, ResultWriteRequest, ResultWriteResponse,
};
use dioxus::prelude::*;

#[cfg(feature = "server")]
use dioxus::server::axum;
#[cfg(feature = "server")]
use serde_json::Value;

#[cfg(feature = "server")]
use links_agent::{
    shell_tool_definition, AgentContext, AgentEngine, AgentRequest as CoreAgentRequest,
    BasicAuthProvider, LandlockMode, OpenAIProvider, OpenRouterProvider, ShellCommand, ShellTool,
    ToolDefinition,
};
#[cfg(feature = "server")]
use links_agent::{ModelRouter, TaskDefinition, TaskInput};

#[cfg(feature = "server")]
const RETRYABLE_VALIDATION_PREFIX: &str = "retryable_validation: ";

#[cfg(feature = "server")]
#[derive(Clone, Debug)]
struct UiTaskDefinition {
    task_type: String,
    model: String,
    instruction: String,
    task_spec: TaskSpec,
}

#[cfg(feature = "server")]
impl TaskDefinition for UiTaskDefinition {
    fn task_type(&self) -> &str {
        &self.task_type
    }

    fn model(&self) -> &str {
        &self.model
    }

    fn system_prompt(&self) -> String {
        self.task_spec.system_prompt.clone()
    }

    fn instruction(&self, _input: &TaskInput) -> String {
        self.instruction.clone()
    }

    fn validate_output(&self, output: &serde_json::Value) -> Result<(), String> {
        match self.task_type.as_str() {
            "link_discovery" => validate_link_discovery_output(output),
            _ => Ok(()),
        }
    }

    fn tool_definitions(&self) -> Vec<ToolDefinition> {
        let mut tools = vec![shell_tool_definition()];
        tools.extend(self.task_spec.tools.clone());
        tools
    }

    fn tool_choice(&self, _provider_route: Option<&str>) -> Option<Value> {
        None
    }

    fn result_tool_name(&self) -> Option<&str> {
        self.task_spec.result_tool_name
    }

    fn execute_function_tool(
        &self,
        name: &str,
        arguments: &Value,
        _input: &TaskInput,
    ) -> Result<Option<Value>, String> {
        if name != "query_links" {
            return Ok(None);
        }
        let request: QueryLinksRequest = serde_json::from_value(arguments.clone())
            .map_err(|e| format!("invalid query_links arguments: {e}"))?;
        let response = query_links_with_filters(request.clone())
            .map_err(|e| format!("query_links failed: {e}"))?;
        Ok(Some(serde_json::json!({
            "links": response.links,
            "count": response.links.len(),
            "filters": request
        })))
    }
}

#[cfg(feature = "server")]
fn validate_link_discovery_output(output: &serde_json::Value) -> Result<(), String> {
    let parsed: LinkProposalOutput = serde_json::from_value(output.clone())
        .map_err(|e| format!("invalid submit_link_proposals payload: {e}"))?;

    let (cfg, cfg_path) = load_file_locations();
    let code_root = resolve_path_from_config_location(&cfg_path, &cfg.code.dir)
        .map_err(|e| format!("failed to resolve code root for rel_path validation: {e}"))?;
    let mut code_files = Vec::new();
    collect_files_recursively(&code_root, &code_root, &mut code_files)
        .map_err(|e| format!("failed to enumerate code files for rel_path validation: {e}"))?;
    let code_files = code_files
        .into_iter()
        .collect::<std::collections::HashSet<_>>();
    let mut paper_text: Option<String> = None;
    let mut file_text_cache: std::collections::HashMap<String, String> =
        std::collections::HashMap::new();

    for (proposal_idx, proposal) in parsed.proposals.iter().enumerate() {
        if proposal.rationale.trim().is_empty() {
            return Err(format!(
                "proposal {proposal_idx} rationale must be non-empty"
            ));
        }
        match proposal.action.as_str() {
            "add" => {
                let origin = proposal
                    .origin
                    .as_ref()
                    .ok_or_else(|| format!("proposal {proposal_idx} action=add requires origin"))?;
                let target = proposal
                    .target
                    .as_ref()
                    .ok_or_else(|| format!("proposal {proposal_idx} action=add requires target"))?;
                if proposal.matches.is_none() {
                    return Err(format!(
                        "proposal {proposal_idx} action=add requires matches"
                    ));
                }
                if proposal
                    .note
                    .as_deref()
                    .map(|s| s.trim().is_empty())
                    .unwrap_or(true)
                {
                    return Err(format!(
                        "proposal {proposal_idx} action=add requires non-empty note"
                    ));
                }
                validate_anchor_rel_path(
                    origin,
                    &code_files,
                    &cfg,
                    &cfg_path,
                    &code_root,
                    &mut paper_text,
                    &mut file_text_cache,
                    proposal_idx,
                    true,
                )?;
                validate_anchor_rel_path(
                    target,
                    &code_files,
                    &cfg,
                    &cfg_path,
                    &code_root,
                    &mut paper_text,
                    &mut file_text_cache,
                    proposal_idx,
                    false,
                )?;
            }
            "update" => {
                let link_id = proposal.link_id.ok_or_else(|| {
                    format!("proposal {proposal_idx} action=update requires link_id")
                })?;
                if link_id == 0 {
                    return Err(format!(
                        "proposal {proposal_idx} action=update link_id must be > 0"
                    ));
                }
                if proposal.origin.is_none()
                    && proposal.target.is_none()
                    && proposal.matches.is_none()
                    && proposal.note.is_none()
                {
                    return Err(format!(
                        "proposal {proposal_idx} action=update must include at least one changed field"
                    ));
                }
                if let Some(origin) = proposal.origin.as_ref() {
                    validate_anchor_rel_path(
                        origin,
                        &code_files,
                        &cfg,
                        &cfg_path,
                        &code_root,
                        &mut paper_text,
                        &mut file_text_cache,
                        proposal_idx,
                        true,
                    )?;
                }
                if let Some(target) = proposal.target.as_ref() {
                    validate_anchor_rel_path(
                        target,
                        &code_files,
                        &cfg,
                        &cfg_path,
                        &code_root,
                        &mut paper_text,
                        &mut file_text_cache,
                        proposal_idx,
                        false,
                    )?;
                }
                if let Some(note) = proposal.note.as_ref() {
                    if note.trim().is_empty() {
                        return Err(format!(
                            "proposal {proposal_idx} action=update note must be non-empty when provided"
                        ));
                    }
                }
            }
            "delete" => {
                let link_id = proposal.link_id.ok_or_else(|| {
                    format!("proposal {proposal_idx} action=delete requires link_id")
                })?;
                if link_id == 0 {
                    return Err(format!(
                        "proposal {proposal_idx} action=delete link_id must be > 0"
                    ));
                }
                if proposal.origin.is_some()
                    || proposal.target.is_some()
                    || proposal.matches.is_some()
                    || proposal.note.is_some()
                {
                    return Err(format!(
                        "proposal {proposal_idx} action=delete must not include origin/target/matches/note"
                    ));
                }
            }
            other => {
                return Err(format!(
                    "proposal {proposal_idx} has invalid action '{other}' (expected add/update/delete)"
                ));
            }
        }
    }

    Ok(())
}

#[server]
pub async fn apply_link_proposals(
    req: ApplyLinkProposalsRequest,
) -> Result<ApplyLinkProposalsResponse, ServerFnError> {
    #[cfg(not(feature = "server"))]
    {
        let _ = req;
        return Err(ServerFnError::new("server feature not enabled"));
    }

    #[cfg(feature = "server")]
    {
        let output = LinkProposalOutput {
            proposals: req.proposals,
        };
        let value = serde_json::to_value(&output)
            .map_err(|e| ServerFnError::new(format!("serialize proposals failed: {e}")))?;
        validate_link_discovery_output(&value)
            .map_err(|e| ServerFnError::new(format!("proposal validation failed: {e}")))?;
        apply_link_proposals_core(output)
    }
}

#[cfg(feature = "server")]
fn validate_anchor_rel_path(
    anchor: &crate::types::AnchorResult,
    code_files: &std::collections::HashSet<String>,
    cfg: &crate::config::FileLocationsConfig,
    cfg_path: &std::path::Path,
    code_root: &std::path::Path,
    paper_text: &mut Option<String>,
    file_text_cache: &mut std::collections::HashMap<String, String>,
    group_idx: usize,
    is_origin: bool,
) -> Result<(), String> {
    let role = if is_origin { "origin" } else { "link" };
    if !is_origin && anchor.note.trim().is_empty() {
        return Err(format!("group {group_idx} {role} note must be non-empty"));
    }
    match anchor.kind.as_str() {
        "Paper" => {
            if !anchor.rel_path.is_empty() {
                return Err(format!(
                    "group {group_idx} {role} rel_path must be empty for Paper anchors"
                ));
            }
            if paper_text.is_none() {
                let result_cfg = load_result_paths();
                let base_dir = std::path::PathBuf::from(&result_cfg.base_dir);
                let text_name = render_result_filename(&result_cfg.text_filename);
                let text_path = base_dir.join(text_name);
                let raw = std::fs::read_to_string(&text_path).map_err(|e| {
                    format!(
                        "failed to read paper text for span validation '{}': {e}",
                        text_path.display()
                    )
                })?;
                *paper_text = Some(raw);
            }
            if let Some(text) = paper_text.as_ref() {
                validate_text_span(text, anchor, group_idx, role, "paper text")?;
            }
            validate_sentence_quality(anchor, group_idx, role)?;
        }
        "Code" => {
            if anchor.rel_path.is_empty() {
                return Err(format!(
                    "group {group_idx} {role} rel_path must be non-empty for Code anchors"
                ));
            }
            if std::path::Path::new(&anchor.rel_path).is_absolute() {
                return Err(format!(
                    "group {group_idx} {role} rel_path must be relative for Code anchors: '{}'",
                    anchor.rel_path
                ));
            }
            if !code_files.contains(&anchor.rel_path) {
                return Err(format!(
                    "group {group_idx} {role} rel_path '{}' is not a file under configured code.dir",
                    anchor.rel_path
                ));
            }
            let key = format!("code:{}", anchor.rel_path);
            if !file_text_cache.contains_key(&key) {
                let path = code_root.join(&anchor.rel_path);
                let raw = std::fs::read_to_string(&path).map_err(|e| {
                    format!(
                        "failed to read code file '{}' for span validation: {e}",
                        path.display()
                    )
                })?;
                file_text_cache.insert(key.clone(), raw);
            }
            if let Some(text) = file_text_cache.get(&key) {
                validate_text_span(text, anchor, group_idx, role, "code file")?;
            }
        }
        "Doc" => {
            if anchor.rel_path.is_empty() {
                return Err(format!(
                    "group {group_idx} {role} rel_path must be non-empty for Doc anchors"
                ));
            }
            let requested = std::path::PathBuf::from(&anchor.rel_path);
            let requested = if requested.is_absolute() {
                requested.canonicalize().map_err(|e| {
                    format!(
                        "group {group_idx} {role} doc rel_path '{}' could not be resolved: {e}",
                        anchor.rel_path
                    )
                })?
            } else {
                cfg_path
                    .parent()
                    .unwrap_or_else(|| std::path::Path::new("."))
                    .join(requested)
                    .canonicalize()
                    .map_err(|e| {
                        format!(
                            "group {group_idx} {role} doc rel_path '{}' could not be resolved: {e}",
                            anchor.rel_path
                        )
                    })?
            };

            let mut doc_allowed = false;
            for p in cfg.documentation.paths.iter() {
                let resolved = resolve_path_from_config_location(cfg_path, p).map_err(|e| {
                    format!(
                        "failed to resolve configured documentation path '{}': {e}",
                        p
                    )
                })?;
                if (resolved.is_dir() && requested.starts_with(&resolved))
                    || (resolved.is_file() && requested == resolved)
                {
                    doc_allowed = true;
                    break;
                }
            }
            if !doc_allowed {
                return Err(format!(
                    "group {group_idx} {role} doc rel_path '{}' is outside configured documentation paths",
                    anchor.rel_path
                ));
            }

            let key = format!("doc:{}", requested.to_string_lossy());
            if !file_text_cache.contains_key(&key) {
                let raw = std::fs::read_to_string(&requested).map_err(|e| {
                    format!(
                        "failed to read documentation file '{}' for span validation: {e}",
                        requested.display()
                    )
                })?;
                file_text_cache.insert(key.clone(), raw);
            }
            if let Some(text) = file_text_cache.get(&key) {
                validate_text_span(text, anchor, group_idx, role, "documentation file")?;
            }
        }
        other => {
            return Err(format!(
                "group {group_idx} {role} has invalid kind '{other}'"
            ));
        }
    }

    Ok(())
}

#[cfg(feature = "server")]
fn validate_text_span(
    text: &str,
    anchor: &crate::types::AnchorResult,
    group_idx: usize,
    role: &str,
    source_label: &str,
) -> Result<(), String> {
    let line_start = anchor.line_start;
    let col_start = anchor.col_start;
    let line_end = anchor.line_end;
    let col_end = anchor.col_end;

    if line_start < 1 || col_start < 1 || line_end < 1 || col_end < 1 {
        return Err(format!(
            "group {group_idx} {role} has invalid span; line/col must be >= 1 (got line_start={line_start}, col_start={col_start}, line_end={line_end}, col_end={col_end})"
        ));
    }
    if (line_end, col_end) < (line_start, col_start) {
        return Err(format!(
            "group {group_idx} {role} has invalid span ordering; end precedes start"
        ));
    }

    let lines: Vec<&str> = text.split('\n').collect();
    let line_count = lines.len() as i64;
    if line_start > line_count || line_end > line_count {
        return Err(format!(
            "group {group_idx} {role} span lines are out of range for {source_label}; max line is {line_count}"
        ));
    }

    let start_len = lines[(line_start - 1) as usize].chars().count() as i64;
    let end_len = lines[(line_end - 1) as usize].chars().count() as i64;
    if col_start > start_len + 1 {
        return Err(format!(
            "group {group_idx} {role} col_start {col_start} is out of range for line {line_start} (length {start_len})"
        ));
    }
    if col_end > end_len + 1 {
        return Err(format!(
            "group {group_idx} {role} col_end {col_end} is out of range for line {line_end} (length {end_len})"
        ));
    }

    Ok(())
}

#[cfg(feature = "server")]
fn validate_sentence_quality(
    anchor: &crate::types::AnchorResult,
    group_idx: usize,
    role: &str,
) -> Result<(), String> {
    let text = anchor.display_text.trim();
    if text.is_empty() {
        return Err(format!(
            "{RETRYABLE_VALIDATION_PREFIX}group {group_idx} {role} display_text is empty; expected one complete sentence"
        ));
    }

    let words = text
        .split_whitespace()
        .filter(|w| w.chars().any(|c| c.is_alphanumeric()))
        .count();
    if words < 3 {
        return Err(format!(
            "{RETRYABLE_VALIDATION_PREFIX}group {group_idx} {role} display_text is too short to be a complete sentence: '{}'",
            anchor.display_text
        ));
    }

    let starts_like_sentence = text
        .chars()
        .find(|c| !c.is_whitespace())
        .map(|c| c.is_uppercase() || c.is_ascii_digit() || matches!(c, '"' | '\'' | '(' | '['))
        .unwrap_or(false);
    if !starts_like_sentence {
        return Err(format!(
            "{RETRYABLE_VALIDATION_PREFIX}group {group_idx} {role} display_text does not look like a sentence start: '{}'",
            anchor.display_text
        ));
    }

    let ends_like_sentence = {
        let trimmed = text.trim_end_matches(|c: char| matches!(c, '"' | '\'' | ')' | ']'));
        trimmed.ends_with('.') || trimmed.ends_with('?') || trimmed.ends_with('!')
    };
    if !ends_like_sentence {
        return Err(format!(
            "{RETRYABLE_VALIDATION_PREFIX}group {group_idx} {role} display_text does not end like a complete sentence: '{}'",
            anchor.display_text
        ));
    }

    // Heuristic: if there are multiple sentence terminators, it's likely more than one sentence.
    let terminators = text
        .chars()
        .filter(|c| matches!(c, '.' | '?' | '!'))
        .count();
    if terminators > 1 {
        return Err(format!(
            "{RETRYABLE_VALIDATION_PREFIX}group {group_idx} {role} display_text appears to contain multiple sentences: '{}'",
            anchor.display_text
        ));
    }

    Ok(())
}

#[cfg(feature = "server")]
fn load_agent_context_from_disk() -> AgentContext {
    let cfg = load_result_paths();
    let path = std::path::PathBuf::from(&cfg.base_dir).join("agent_context.json");
    let Ok(raw) = std::fs::read_to_string(&path) else {
        return AgentContext::new(0);
    };
    let Ok(v) = serde_json::from_str::<serde_json::Value>(&raw) else {
        return AgentContext::new(0);
    };
    AgentContext::from_json(&v)
}

#[cfg(feature = "server")]
fn save_agent_context_to_disk(context: &AgentContext) {
    let cfg = load_result_paths();
    let dir = std::path::PathBuf::from(&cfg.base_dir);
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join("agent_context.json");
    if let Ok(json) = serde_json::to_vec_pretty(&context.to_json()) {
        let _ = std::fs::write(&path, json);
    }
}

#[cfg(feature = "server")]
static AGENT_CONTEXT: once_cell::sync::Lazy<Mutex<AgentContext>> =
    once_cell::sync::Lazy::new(|| Mutex::new(load_agent_context_from_disk()));

#[cfg(feature = "server")]
#[derive(Default)]
struct AgentSessionState {
    events: Vec<links_agent::AgentEvent>,
    done: bool,
    error: Option<String>,
}

#[cfg(feature = "server")]
static AGENT_SESSIONS: once_cell::sync::Lazy<Mutex<HashMap<String, AgentSessionState>>> =
    once_cell::sync::Lazy::new(|| Mutex::new(HashMap::new()));

#[cfg(feature = "server")]
pub async fn ws_agent_events(
    axum::extract::Path(session_id): axum::extract::Path<String>,
    ws: axum::extract::ws::WebSocketUpgrade,
) -> axum::response::Response {
    ws.on_upgrade(move |socket| handle_agent_ws(socket, session_id))
}

#[cfg(feature = "server")]
async fn handle_agent_ws(mut socket: axum::extract::ws::WebSocket, session_id: String) {
    use axum::extract::ws::Message;
    use tokio::time::{sleep, Duration};

    let mut from_index = 0usize;
    let mut missing_attempts = 0u32;
    let mut idle_ticks = 0u32;

    loop {
        let snapshot = {
            let sessions = AGENT_SESSIONS.lock();
            match sessions {
                Ok(guard) => {
                    if let Some(state) = guard.get(&session_id) {
                        let events = if from_index >= state.events.len() {
                            Vec::new()
                        } else {
                            state.events[from_index..].to_vec()
                        };
                        Some((true, events, state.done, state.error.clone()))
                    } else {
                        Some((false, Vec::new(), false, None))
                    }
                }
                Err(_) => None,
            }
        };

        let Some((found, events, done, error)) = snapshot else {
            let _ = socket
                .send(Message::Text(
                    "{\"error\":\"agent sessions lock poisoned\"}".into(),
                ))
                .await;
            let _ = socket.send(Message::Close(None)).await;
            break;
        };

        if !found {
            missing_attempts = missing_attempts.saturating_add(1);
            if missing_attempts > 50 {
                let _ = socket
                    .send(Message::Text(
                        "{\"error\":\"agent session not found\"}".into(),
                    ))
                    .await;
                let _ = socket.send(Message::Close(None)).await;
                break;
            }
            sleep(Duration::from_millis(200)).await;
            continue;
        }

        if events.is_empty() && !done {
            idle_ticks = idle_ticks.saturating_add(1);
            if idle_ticks >= 8 {
                let payload = AgentEventsResponse {
                    session_id: session_id.clone(),
                    events: Vec::new(),
                    next_index: from_index,
                    done: false,
                    error: None,
                    status: Some("waiting".to_string()),
                    status_detail: Some("Waiting for agent events...".to_string()),
                    waiting: true,
                };
                if let Ok(text) = serde_json::to_string(&payload) {
                    if socket.send(Message::Text(text.into())).await.is_err() {
                        break;
                    }
                }
                idle_ticks = 0;
            }
            sleep(Duration::from_millis(250)).await;
            continue;
        }

        missing_attempts = 0;
        idle_ticks = 0;

        let next_index = from_index + events.len();
        let mut status = if done { "done" } else { "running" };
        let mut status_detail = None;
        if let Some(err) = error.clone() {
            status = "error";
            status_detail = Some(err);
        }
        let payload = AgentEventsResponse {
            session_id: session_id.clone(),
            events,
            next_index,
            done,
            error,
            status: Some(status.to_string()),
            status_detail,
            waiting: false,
        };

        if let Ok(text) = serde_json::to_string(&payload) {
            if socket.send(Message::Text(text.into())).await.is_err() {
                break;
            }
        } else {
            let _ = socket
                .send(Message::Text(
                    "{\"error\":\"failed to serialize events\"}".into(),
                ))
                .await;
            let _ = socket.send(Message::Close(None)).await;
            break;
        }

        from_index = next_index;
        if done {
            let _ = socket.send(Message::Close(None)).await;
            break;
        }
    }
}

#[server]
pub async fn write_results_files(
    req: ResultWriteRequest,
) -> Result<ResultWriteResponse, ServerFnError> {
    let cfg = load_result_paths();
    let base_dir = PathBuf::from(&cfg.base_dir);
    std::fs::create_dir_all(&base_dir)
        .map_err(|e| ServerFnError::new(format!("create results dir failed: {e}")))?;

    let text_name = render_result_filename(&cfg.text_filename);
    let index_name = render_result_filename(&cfg.index_filename);
    let text_path = base_dir.join(text_name);
    let index_path = base_dir.join(index_name);

    if let Some(parent) = text_path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| ServerFnError::new(format!("create text parent dir failed: {e}")))?;
    }
    if let Some(parent) = index_path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| ServerFnError::new(format!("create index parent dir failed: {e}")))?;
    }

    std::fs::write(&text_path, req.text.as_bytes())
        .map_err(|e| ServerFnError::new(format!("write text failed: {e}")))?;

    let index_json = serde_json::to_vec_pretty(&req.index)
        .map_err(|e| ServerFnError::new(format!("serialize index failed: {e}")))?;
    std::fs::write(&index_path, index_json)
        .map_err(|e| ServerFnError::new(format!("write index failed: {e}")))?;

    Ok(ResultWriteResponse {
        text_path: text_path.to_string_lossy().to_string(),
        index_path: index_path.to_string_lossy().to_string(),
    })
}

#[server]
#[server]
pub async fn start_agent_task(
    req: AgentServerRequest,
) -> Result<AgentSessionStartResponse, ServerFnError> {
    #[cfg(not(feature = "server"))]
    {
        let _ = req;
        return Err(ServerFnError::new("server feature not enabled"));
    }

    #[cfg(feature = "server")]
    {
        let agent_cfg = load_agent_config();
        let provider_name = agent_cfg.provider.trim().to_string();
        let provider_name = if provider_name.is_empty() {
            "openrouter".to_string()
        } else {
            provider_name
        };

        let mut router = ModelRouter::with_default(provider_name.clone());
        if provider_name == "openai" {
            let provider = OpenAIProvider::from_env_with_base(agent_cfg.openai_api_base.as_deref())
                .map_err(|e| ServerFnError::new(format!("provider init failed: {e}")))?;
            router.register("openai", std::sync::Arc::new(provider));
        } else if provider_name == "basic_auth" {
            let endpoint = agent_cfg.openai_api_base.as_deref().ok_or_else(|| {
                ServerFnError::new("basic_auth provider requires openai_api_base to be set")
            })?;
            let provider =
                BasicAuthProvider::from_env(agent_cfg.basic_auth_username.as_deref(), endpoint)
                    .map_err(|e| ServerFnError::new(format!("provider init failed: {e}")))?;
            router.register("basic_auth", std::sync::Arc::new(provider));
        } else {
            let provider = OpenRouterProvider::from_env()
                .map_err(|e| ServerFnError::new(format!("provider init failed: {e}")))?;
            router.register("openrouter", std::sync::Arc::new(provider));
        }
        let engine = std::sync::Arc::new(AgentEngine::new(router));

        let session_id = req.request_id.to_string();
        {
            let mut sessions = AGENT_SESSIONS
                .lock()
                .map_err(|_| ServerFnError::new("agent sessions lock poisoned"))?;
            sessions.insert(session_id.clone(), AgentSessionState::default());
        }

        let model_override = agent_cfg.model.trim().to_string();
        let model = if model_override.is_empty() {
            req.model.clone()
        } else {
            model_override
        };

        let task = UiTaskDefinition {
            task_type: req.task_type.clone(),
            model,
            instruction: req.instruction.clone(),
            task_spec: TaskSpec::for_type(&req.task_type),
        };

        let input = TaskInput {
            selected_text: req.selected_text.clone(),
            line_start: req.line_start,
            col_start: req.col_start,
            line_end: req.line_end,
            col_end: req.col_end,
            links_root: std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")),
        };

        let shell_commands = Vec::new();
        let sandbox_paths = build_sandbox_paths()?;

        let engine = std::sync::Arc::clone(&engine);
        let session_id_for_task = session_id.clone();
        tokio::task::spawn_blocking(move || {
            let core_req = CoreAgentRequest {
                task: &task,
                input,
                shell_commands,
                sandbox_paths,
                landlock_mode: links_agent::LandlockMode::Enabled,
            };
            let mut context = AGENT_CONTEXT
                .lock()
                .map_err(|_| "agent context lock poisoned".to_string())?;

            let result = engine.run_task_with_context_and_events(&mut context, core_req, |event| {
                if let Ok(mut sessions) = AGENT_SESSIONS.lock() {
                    if let Some(state) = sessions.get_mut(&session_id_for_task) {
                        state.events.push(event);
                    }
                }
            });

            save_agent_context_to_disk(&context);
            drop(context);

            if let Ok(mut sessions) = AGENT_SESSIONS.lock() {
                if let Some(state) = sessions.get_mut(&session_id_for_task) {
                    match result {
                        Ok(_) => {
                            state.done = true;
                        }
                        Err(err) => {
                            state.done = true;
                            state.error = Some(err.to_string());
                        }
                    }
                }
            }

            Ok::<(), String>(())
        });

        return Ok(AgentSessionStartResponse { session_id });
    }
}

#[server]
pub async fn poll_agent_events(
    session_id: String,
    from_index: usize,
) -> Result<AgentEventsResponse, ServerFnError> {
    #[cfg(not(feature = "server"))]
    {
        let _ = (session_id, from_index);
        return Err(ServerFnError::new("server feature not enabled"));
    }

    #[cfg(feature = "server")]
    {
        let sessions = AGENT_SESSIONS
            .lock()
            .map_err(|_| ServerFnError::new("agent sessions lock poisoned"))?;
        let state = sessions
            .get(&session_id)
            .ok_or_else(|| ServerFnError::new("agent session not found"))?;
        let events = if from_index >= state.events.len() {
            Vec::new()
        } else {
            state.events[from_index..].to_vec()
        };
        let next_index = from_index + events.len();
        let waiting = events.is_empty() && !state.done;
        let mut status = if state.done { "done" } else { "running" };
        let mut status_detail = None;
        if let Some(err) = state.error.clone() {
            status = "error";
            status_detail = Some(err);
        } else if waiting {
            status = "waiting";
            status_detail = Some("Waiting for agent events...".to_string());
        }
        Ok(AgentEventsResponse {
            session_id,
            events,
            next_index,
            done: state.done,
            error: state.error.clone(),
            status: Some(status.to_string()),
            status_detail,
            waiting,
        })
    }
}

#[server]
pub async fn reload_backend_state() -> Result<(), ServerFnError> {
    #[cfg(not(feature = "server"))]
    {
        return Err(ServerFnError::new("server feature not enabled"));
    }

    #[cfg(feature = "server")]
    {
        {
            let mut context = AGENT_CONTEXT
                .lock()
                .map_err(|_| ServerFnError::new("agent context lock poisoned"))?;
            context.replace_items(Vec::new());
            save_agent_context_to_disk(&context);
        }
        {
            let mut sessions = AGENT_SESSIONS
                .lock()
                .map_err(|_| ServerFnError::new("agent sessions lock poisoned"))?;
            sessions.clear();
        }
        reload_links_cache().await?;
        Ok(())
    }
}

#[server]
pub async fn load_links_workspace() -> Result<LinksWorkspaceResponse, ServerFnError> {
    let (cfg, cfg_path) = load_file_locations();
    let code_root = resolve_path_from_config_location(&cfg_path, &cfg.code.dir)?;
    let mut code_files = Vec::new();
    collect_files_recursively(&code_root, &code_root, &mut code_files)?;
    code_files.sort();
    let mut documentation_files = Vec::new();
    for doc_path in cfg.documentation.paths {
        let resolved = resolve_path_from_config_location(&cfg_path, &doc_path)?;
        if resolved.is_dir() {
            collect_absolute_files_recursively(&resolved, &mut documentation_files)?;
        } else if resolved.is_file() {
            documentation_files.push(resolved.to_string_lossy().to_string());
        }
    }
    documentation_files.sort();

    Ok(LinksWorkspaceResponse {
        paper_path: cfg.paper.path,
        code_dir: code_root.to_string_lossy().to_string(),
        code_files,
        documentation_files,
    })
}

#[server]
pub async fn load_documentation_file(path: String) -> Result<CodeFileResponse, ServerFnError> {
    let (cfg, cfg_path) = load_file_locations();
    let requested = PathBuf::from(&path).canonicalize().map_err(|e| {
        ServerFnError::new(format!(
            "failed to resolve documentation file '{}': {e}",
            path
        ))
    })?;
    let mut allowed_roots = Vec::new();
    for p in cfg.documentation.paths {
        let resolved = resolve_path_from_config_location(&cfg_path, &p)?;
        if resolved.is_dir() {
            allowed_roots.push(resolved);
        } else if resolved.is_file() {
            if resolved == requested {
                let content = std::fs::read_to_string(&requested).map_err(|e| {
                    ServerFnError::new(format!(
                        "failed to read documentation file '{}': {e}",
                        requested.display()
                    ))
                })?;
                return Ok(CodeFileResponse {
                    rel_path: requested.to_string_lossy().to_string(),
                    full_path: requested.to_string_lossy().to_string(),
                    content,
                });
            }
        }
    }
    if !allowed_roots.iter().any(|root| requested.starts_with(root)) {
        return Err(ServerFnError::new(
            "requested file is outside configured documentation paths",
        ));
    }
    let content = std::fs::read_to_string(&requested).map_err(|e| {
        ServerFnError::new(format!(
            "failed to read documentation file '{}': {e}",
            requested.display()
        ))
    })?;
    Ok(CodeFileResponse {
        rel_path: requested.to_string_lossy().to_string(),
        full_path: requested.to_string_lossy().to_string(),
        content,
    })
}

#[server]
pub async fn load_code_file(rel_path: String) -> Result<CodeFileResponse, ServerFnError> {
    let (cfg, cfg_path) = load_file_locations();
    let code_root = resolve_path_from_config_location(&cfg_path, &cfg.code.dir)?;
    let candidate = code_root.join(&rel_path);
    let resolved = candidate.canonicalize().map_err(|e| {
        ServerFnError::new(format!(
            "failed to resolve code file '{}': {e}",
            candidate.display()
        ))
    })?;
    if !resolved.starts_with(&code_root) {
        return Err(ServerFnError::new(
            "requested file is outside configured code.dir",
        ));
    }
    let content = std::fs::read_to_string(&resolved).map_err(|e| {
        ServerFnError::new(format!(
            "failed to read code file '{}': {e}",
            resolved.display()
        ))
    })?;

    Ok(CodeFileResponse {
        rel_path,
        full_path: resolved.to_string_lossy().to_string(),
        content,
    })
}

#[server]
pub async fn load_paper_bytes_for_path(
    configured_pdf_path: String,
) -> Result<PdfBytesResponse, ServerFnError> {
    let (_, cfg_path) = load_file_locations();
    let resolved_pdf_path = resolve_path_from_config_location(&cfg_path, &configured_pdf_path)?;
    let pdf_bytes = std::fs::read(&resolved_pdf_path).map_err(|e| {
        ServerFnError::new(format!(
            "failed to read configured paper '{}': {e}",
            resolved_pdf_path.display()
        ))
    })?;
    Ok(PdfBytesResponse {
        pdf_path: resolved_pdf_path.to_string_lossy().to_string(),
        pdf_bytes,
    })
}

#[cfg(feature = "server")]
pub fn make_shell_command(program: String, args: Vec<String>) -> ShellCommand {
    ShellCommand {
        program,
        args,
        cwd: None,
        env: std::collections::HashMap::new(),
    }
}

#[cfg(feature = "server")]
pub fn build_shell_tool() -> ShellTool {
    ShellTool::new()
}
