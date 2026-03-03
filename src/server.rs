use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;

use dioxus::prelude::*;

use crate::config::{
    build_sandbox_paths, collect_absolute_files_recursively, collect_files_recursively,
    load_agent_config, load_file_locations, load_result_paths, resolve_path_from_config_location,
};
use crate::text::render_result_filename;
use crate::types::{
    AgentEventsResponse, AgentServerRequest, AgentSessionStartResponse, CodeFileResponse,
    LinksWorkspaceResponse, PdfBytesResponse, ResultWriteRequest, ResultWriteResponse,
};

#[cfg(feature = "server")]
use dioxus::server::axum;

#[cfg(feature = "server")]
use links_agent::{
    AgentContext, AgentEngine, AgentRequest as CoreAgentRequest, LandlockMode, OpenAIProvider,
    OpenRouterProvider, ShellCommand, ShellTool,
};
#[cfg(feature = "server")]
use links_agent::{ModelRouter, TaskDefinition, TaskInput};

#[cfg(feature = "server")]
#[derive(Clone, Debug)]
struct UiTaskDefinition {
    task_type: String,
    model: String,
    system_prompt: String,
    instruction: String,
    paper_text: Option<String>,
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
        self.system_prompt.clone()
    }

    fn instruction(&self, _input: &TaskInput) -> String {
        self.instruction.clone()
    }

    fn validate_output(&self, output: &serde_json::Value) -> Result<(), String> {
        if self.task_type != "sentence_extraction" {
            return Ok(());
        }

        let paper_text = self
            .paper_text
            .as_ref()
            .ok_or_else(|| "missing results/paper.txt for validation".to_string())?;

        let display_sentence = output
            .get("display_sentence")
            .and_then(|v| v.as_str())
            .map(|v| v.trim())
            .filter(|v| !v.is_empty())
            .ok_or_else(|| "display_sentence is missing or empty".to_string())?;

        let line_start = output
            .get("line_start")
            .and_then(|v| v.as_u64())
            .ok_or_else(|| "line_start must be a positive integer".to_string())? as usize;
        let col_start = output
            .get("col_start")
            .and_then(|v| v.as_u64())
            .ok_or_else(|| "col_start must be a positive integer".to_string())? as usize;
        let line_end = output
            .get("line_end")
            .and_then(|v| v.as_u64())
            .ok_or_else(|| "line_end must be a positive integer".to_string())? as usize;
        let col_end = output
            .get("col_end")
            .and_then(|v| v.as_u64())
            .ok_or_else(|| "col_end must be a positive integer".to_string())? as usize;

        if line_start == 0 || col_start == 0 || line_end == 0 || col_end == 0 {
            return Err("line/col values must be 1-based".to_string());
        }
        if line_end < line_start || (line_end == line_start && col_end < col_start) {
            return Err("line/col range is inverted".to_string());
        }

        let lines: Vec<&str> = paper_text.split('\n').collect();
        if line_start > lines.len() || line_end > lines.len() {
            return Err(format!(
                "line range out of bounds: lines={} start={} end={}",
                lines.len(),
                line_start,
                line_end
            ));
        }

        let start_line = lines[line_start - 1];
        let end_line = lines[line_end - 1];

        let start_idx = col_start.saturating_sub(1);
        let end_idx = col_end.saturating_sub(1);

        if start_idx >= start_line.len() {
            return Err(format!(
                "col_start out of bounds: col_start={} line_length={}",
                col_start,
                start_line.len()
            ));
        }
        if end_idx >= end_line.len() {
            return Err(format!(
                "col_end out of bounds: col_end={} line_length={}",
                col_end,
                end_line.len()
            ));
        }

        fn normalize_snippet(value: &str) -> String {
            let mut out = String::new();
            let mut last_space = false;
            for ch in value.chars() {
                let is_space = ch.is_whitespace();
                if is_space {
                    if !last_space {
                        out.push(' ');
                    }
                } else {
                    out.push(ch);
                }
                last_space = is_space;
            }
            out.trim().to_string()
        }

        let normalized_sentence = normalize_snippet(display_sentence);
        let start_len = 12usize;
        let end_len = 12usize;

        let start_slice = &start_line[start_idx..start_line.len().min(start_idx + start_len)];
        let end_start = end_idx.saturating_add(1).saturating_sub(end_len);
        let end_slice = &end_line[end_start..=end_idx];

        let start_norm = normalize_snippet(start_slice);
        let end_norm = normalize_snippet(end_slice);

        if !start_norm.is_empty() {
            let expected_start = normalized_sentence
                .chars()
                .take(start_norm.chars().count())
                .collect::<String>();
            if expected_start != start_norm {
                return Err(format!(
                    "range start mismatch: expected='{}' got='{}' (line_start={}, col_start={})",
                    expected_start,
                    start_norm,
                    line_start,
                    col_start
                ));
            }
        }

        if !end_norm.is_empty() {
            let sentence_chars: Vec<char> = normalized_sentence.chars().collect();
            let end_count = end_norm.chars().count();
            let expected_end = if end_count >= sentence_chars.len() {
                normalized_sentence.clone()
            } else {
                sentence_chars[sentence_chars.len() - end_count..].iter().collect()
            };
            if expected_end != end_norm {
                return Err(format!(
                    "range end mismatch: expected='{}' got='{}' (line_end={}, col_end={})",
                    expected_end,
                    end_norm,
                    line_end,
                    col_end
                ));
            }
        }

        Ok(())
    }
}

#[cfg(feature = "server")]
fn system_prompt_for_task(task_type: &str) -> String {
    match task_type {
        "sentence_extraction" => {
"You will be given some tasks, each with a task type. Handle the task according to its type.\n\
Task type: sentence_extraction
You are given a user-selected sentence from a paper.\n\
Use the sentence_extraction tool to submit the final result (do not ask the tool to fetch anything).\n\
Required fields for that tool:\n\
- display_sentence\n\
- line_start\n\
- col_start\n\
- line_end\n\
- col_end\n\n\
Context:\n\
- Read plaintext from results/paper.txt when needed.\n\
- Do not read the index file; it is internal-only: results/paper.index.json\n\n\
Rules:\n\
1. Find the correct sentence boundaries that match the user selection.\n\
2. display_sentence should be that full sentence (spacing/hyphenation may be normalized).\n\
3. line/col values must point to that sentence in the plaintext file.\n\
4. You might need to read the lines surrounding the user selection to find the correct sentence boundaries.
"
                .to_string()
        }
        "link_discovery" => {
            "You are given a user-selected sentence and nearby context from a paper.\n\
Use the link_discovery result tool to submit your final list of links.\n\
Each link must include url and reason, and may include confidence.\n\
Only include links you can justify from the provided context.\n\
Do not add extra fields."
                .to_string()
        }
        _ => "Use the appropriate result tool to submit the final answer. Do not add extra fields."
            .to_string(),
    }
}

#[cfg(feature = "server")]
static AGENT_CONTEXT: once_cell::sync::Lazy<Mutex<AgentContext>> =
    once_cell::sync::Lazy::new(|| Mutex::new(AgentContext::new(24_000)));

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
            system_prompt: system_prompt_for_task(&req.task_type),
            instruction: req.instruction.clone(),
            paper_text: std::fs::read_to_string("results/paper.txt").ok(),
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
