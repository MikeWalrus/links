use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
use std::rc::Rc;

use dioxus::prelude::*;
use js_sys::Function;
use serde::Serialize;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::spawn_local;
use web_sys::{CloseEvent, Event, MessageEvent, WebSocket};

use crate::agent_chat::{event_to_chat_items, take_next_id};
use crate::code_tree::build_code_tree_entries;
use crate::js_bridge::{
    js_apply_code_link_highlights, js_clear_code_link_highlights, js_clear_link_highlights,
    js_create_pdf_object_url, js_get_link_anchor_rects, js_get_results_payload,
    js_get_selection_line_columns, js_render_highlighted_code, js_render_pdf,
    js_resolve_agent_selection_to_highlights, js_set_agent_highlighted_token_indexes,
    js_apply_doc_link_highlights, js_clear_doc_link_highlights, js_get_doc_click_context,
    js_set_agent_task_indicators, js_set_debug_mode, js_set_doc_agent_highlight,
    js_set_doc_task_indicators, js_set_highlighted_token_indexes, js_set_link_pdf_char_highlights,
    js_setup_spline_tooltip,
};
use crate::paper_code_links::{load_links, load_proposal_sets, save_proposal_set};
use crate::server::{
    apply_link_proposals, load_code_file, load_documentation_file, load_links_workspace,
    load_paper_bytes_for_path, reload_backend_state, start_agent_task, write_results_files,
};
use crate::styles::APP_CSS;
use crate::text::{
    build_selection_instruction, group_tokens_into_sentences, sentence_text_from_range,
    token_signature,
};
use crate::types::{
    AgentChatItem, AgentEventsResponse, AgentHighlightSpan, AgentLogEntry, AgentRequest,
    AgentRequestStatus, AgentServerRequest, Anchor, ApplyLinkProposalsRequest, ClickPayload, Link,
    LinkProposal, LinkProposalOutput, LoadProposalSetsResponse, PageSentenceModel,
    SaveProposalSetRequest, SelectionLineColumns, SentenceExtractionOutput,
};
use crate::util::{js_error_message, language_for_path, now_ms, short_path_label};

#[derive(Clone, Debug, serde::Deserialize)]
struct LinkAnchorRect {
    link_id: u64,
    pdf_x: f64,
    pdf_y: f64,
    code_x: f64,
    code_y: f64,
    pdf_visible: bool,
    code_visible: bool,
    #[serde(default)]
    is_tree: bool,
    #[serde(default)]
    filename: String,
    #[serde(default = "default_paper_kind")]
    origin_kind: String,
}

fn default_paper_kind() -> String { "paper".to_string() }

#[derive(Clone, Debug)]
struct SplinePath {
    pdf_x: f64,
    pdf_y: f64,
    code_x: f64,
    code_y: f64,
    color: String,
    is_tree: bool,
    filename: String,
    // (id, matches, note) for each link represented by this spline
    links_info: Vec<(u64, bool, String)>,
    origin_kind: String,
}

#[derive(Clone, Debug)]
struct QueuedAgentTask {
    req_id: u64,
    req_task: String,
    instruction: String,
    sentence_text: String,
    line_start: usize,
    col_start: usize,
    line_end: usize,
    col_end: usize,
    origin_kind: String,
    origin_rel_path: String,
}

#[derive(serde::Deserialize)]
struct DocClickContext {
    line_start: usize,
    col_start: usize,
    line_end: usize,
    col_end: usize,
    display_text: String,
}

#[derive(Clone, Debug, Serialize)]
struct AgentNetworkRequestPayload {
    request_id: u64,
    task_type: String,
    model: String,
    system_prompt: String,
    instruction: String,
    selected_text: String,
    line_start: usize,
    col_start: usize,
    line_end: usize,
    col_end: usize,
}

const LINK_COLORS: &[&str] = &[
    "#f97316", "#8b5cf6", "#06b6d4", "#10b981", "#f59e0b", "#ec4899", "#3b82f6", "#84cc16",
];

fn link_color(id: u64) -> &'static str {
    LINK_COLORS[(id as usize) % LINK_COLORS.len()]
}

fn bezier_d(x1: f64, y1: f64, x2: f64, y2: f64) -> String {
    let cx = (x1 + x2) / 2.0;
    format!("M {x1:.1} {y1:.1} C {cx:.1} {y1:.1} {cx:.1} {y2:.1} {x2:.1} {y2:.1}")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SplineMatchState {
    Match,
    NoMatch,
    Mixed,
}

fn spline_match_state(links_info: &[(u64, bool, String)]) -> SplineMatchState {
    let mut has_match = false;
    let mut has_no_match = false;
    for (_, matches, _) in links_info {
        if *matches {
            has_match = true;
        } else {
            has_no_match = true;
        }
    }
    match (has_match, has_no_match) {
        (true, false) => SplineMatchState::Match,
        (false, true) => SplineMatchState::NoMatch,
        _ => SplineMatchState::Mixed,
    }
}

fn muted_hex(hex: &str) -> String {
    let clean = hex.strip_prefix('#').unwrap_or(hex);
    if clean.len() != 6 {
        return hex.to_string();
    }
    let parse = |s: &str| u8::from_str_radix(s, 16).ok();
    let (Some(r), Some(g), Some(b)) = (
        parse(&clean[0..2]),
        parse(&clean[2..4]),
        parse(&clean[4..6]),
    ) else {
        return hex.to_string();
    };
    let gray = 128.0_f32;
    let mix = |c: u8| ((c as f32) * 0.6 + gray * 0.4).round().clamp(0.0, 255.0) as u8;
    format!("#{:02x}{:02x}{:02x}", mix(r), mix(g), mix(b))
}

fn build_spline_paths(rects: &[LinkAnchorRect], links: &[crate::types::Link]) -> Vec<SplinePath> {
    let mut result = Vec::new();

    // Non-tree: one spline per link
    for r in rects.iter().filter(|r| !r.is_tree && r.pdf_visible) {
        if let Some(link) = links.iter().find(|l| l.id == r.link_id) {
            result.push(SplinePath {
                pdf_x: r.pdf_x,
                pdf_y: r.pdf_y,
                code_x: r.code_x,
                code_y: r.code_y,
                color: link_color(link.id).to_string(),
                is_tree: false,
                filename: String::new(),
                links_info: vec![(link.id, link.matches, link.note.clone())],
                origin_kind: r.origin_kind.clone(),
            });
        }
    }

    // Tree: keep one spline per link id (anchored at file row), so each
    // paper anchor remains visible even when multiple links target one file.
    let tree_rects: Vec<&LinkAnchorRect> = rects
        .iter()
        .filter(|r| r.is_tree && r.pdf_visible)
        .collect();

    let mut seen: std::collections::HashSet<(u64, u64, u64)> = std::collections::HashSet::new();
    for r in &tree_rects {
        let key = (r.code_x.to_bits(), r.code_y.to_bits(), r.link_id);
        if !seen.insert(key) {
            continue;
        }
        let links_info: Vec<(u64, bool, String)> = links
            .iter()
            .find(|l| l.id == r.link_id)
            .map(|l| vec![(l.id, l.matches, l.note.clone())])
            .unwrap_or_default();
        let color = links
            .iter()
            .find(|l| l.id == r.link_id)
            .map(|l| link_color(l.id).to_string())
            .unwrap_or_else(|| "#94a3b8".to_string());
        result.push(SplinePath {
            pdf_x: r.pdf_x,
            pdf_y: r.pdf_y,
            code_x: r.code_x,
            code_y: r.code_y,
            color,
            is_tree: true,
            filename: r.filename.clone(),
            links_info,
            origin_kind: r.origin_kind.clone(),
        });
    }

    result
}

#[component]
pub fn App() -> Element {
    let pdf_url = use_signal(|| "./sample.pdf".to_string());
    let configured_pdf_path = use_signal(|| "Paper Path: loading...".to_string());
    let mut debug_enabled = use_signal(|| false);
    let source_code = use_signal(|| "Loading repository files from config...".to_string());
    let documentation_content = use_signal(|| "Select a documentation file.".to_string());
    let mut left_panel_tab = use_signal(|| "paper".to_string());
    let selected_doc_file = use_signal(String::new);
    let code_root_label = use_signal(|| "Code Dir: loading...".to_string());
    let code_tree = use_signal(Vec::<String>::new);
    let documentation_files = use_signal(Vec::<String>::new);
    let collapsed_dirs = use_signal(BTreeSet::<String>::new);
    let selected_code_file = use_signal(String::new);
    let sentence_models = use_signal(|| HashMap::<u32, PageSentenceModel>::new());
    let active_sentence = use_signal(|| HashMap::<u32, usize>::new());
    let mut status = use_signal(|| "Load a paper and click text to discover links.".to_string());
    let mut selected_sentence = use_signal(String::new);
    let mut selection_instruction = use_signal(String::new);
    let mut sentence_popup_open = use_signal(|| false);
    let mut sentence_popup_page = use_signal(|| 0_u32);
    let mut sentence_popup_line_start = use_signal(|| 1_usize);
    let mut sentence_popup_col_start = use_signal(|| 1_usize);
    let mut sentence_popup_line_end = use_signal(|| 1_usize);
    let mut sentence_popup_col_end = use_signal(|| 1_usize);
    let mut sentence_popup_origin_kind = use_signal(|| "Paper".to_string());
    let mut sentence_popup_origin_rel_path = use_signal(String::new);
    let mut active_proposal_request_id = use_signal(|| None::<u64>);
    let mut popup_action = use_signal(|| "discover".to_string());
    let mut custom_instruction = use_signal(String::new);
    let proposal_items_by_request = use_signal(HashMap::<u64, Vec<LinkProposal>>::new);
    let mut selected_proposal_indexes_by_request =
        use_signal(HashMap::<u64, BTreeSet<usize>>::new);
    let mut proposal_apply_status_by_request = use_signal(HashMap::<u64, String>::new);
    let mut selected_task = use_signal(|| "link_discovery".to_string());
    let mut agent_requests = use_signal(Vec::<AgentRequest>::new);
    let mut next_agent_request_id = use_signal(|| 1_u64);
    let mut agent_log = use_signal(Vec::<AgentLogEntry>::new);
    let mut next_log_id = use_signal(|| 1_u64);
    let mut agent_session_id = use_signal(String::new);
    let mut agent_chat_items = use_signal(Vec::<AgentChatItem>::new);
    let mut next_chat_id = use_signal(|| 1_u64);
    let mut agent_events_index = use_signal(|| 0usize);
    let mut agent_done = use_signal(|| false);
    let mut active_request_id = use_signal(|| None::<u64>);
    let mut active_queued_task = use_signal(|| None::<QueuedAgentTask>);
    let agent_status = use_signal(String::new);
    let agent_detail_title = use_signal(String::new);
    let agent_detail_content = use_signal(String::new);
    let chat_filter = use_signal(|| "all".to_string());
    let mut pending_tasks = use_signal(Vec::<QueuedAgentTask>::new);
    let last_rendered_pdf_url = use_signal(String::new);
    let active_pdf_render_job = use_signal(|| 0_u64);
    let results_status = use_signal(String::new);
    let mut links = use_signal(Vec::<Link>::new);
    let on_click_callback = use_signal(|| None::<Closure<dyn FnMut(wasm_bindgen::JsValue)>>);
    let websocket_handle = use_signal(|| None::<WebSocket>);
    let mut pdf_render_epoch = use_signal(|| 0_u64);
    let mut code_render_epoch = use_signal(|| 0_u64);
    let mut doc_render_epoch = use_signal(|| 0_u64);
    let link_spline_paths = use_signal(Vec::<SplinePath>::new);
    let scroll_listener_handle = use_signal(|| None::<Closure<dyn FnMut()>>);

    {
        let source_code = source_code;
        let selected_code_file = selected_code_file;
        let mut status = status;
        use_effect(move || {
            let current_code = source_code.read().clone();
            let language = language_for_path(&selected_code_file.read()).to_string();

            spawn_local(async move {
                match js_render_highlighted_code(
                    "source-code-block".to_string(),
                    current_code,
                    language,
                )
                .await
                {
                    Ok(_) => {
                        let next = code_render_epoch.peek().wrapping_add(1);
                        code_render_epoch.set(next);
                    }
                    Err(err) => {
                        let msg = js_error_message(&err);
                        status.set(format!("renderHighlightedCode failed: {msg}"));
                        web_sys::console::error_2(&"renderHighlightedCode failed".into(), &err);
                    }
                }
            });
        });
    }

    {
        use_effect(move || {
            spawn_local(async move {
                if let Ok(resp) = load_links().await {
                    links.set(resp.links);
                }
            });
        });
    }

    {
        let mut proposal_items_by_request = proposal_items_by_request;
        let mut selected_proposal_indexes_by_request = selected_proposal_indexes_by_request;
        let mut proposal_apply_status_by_request = proposal_apply_status_by_request;
        let mut active_proposal_request_id = active_proposal_request_id;
        use_effect(move || {
            spawn_local(async move {
                if let Ok(LoadProposalSetsResponse { sets }) = load_proposal_sets().await {
                    let non_empty_sets: Vec<_> =
                        sets.into_iter().filter(|s| !s.proposals.is_empty()).collect();
                    if non_empty_sets.is_empty() {
                        return;
                    }
                    let mut items = HashMap::<u64, Vec<LinkProposal>>::new();
                    let mut selected = HashMap::<u64, BTreeSet<usize>>::new();
                    let mut status_map = HashMap::<u64, String>::new();
                    for set in non_empty_sets.iter() {
                        items.insert(set.request_id, set.proposals.clone());
                        let mut selected_set = BTreeSet::new();
                        for i in 0..set.proposals.len() {
                            selected_set.insert(i);
                        }
                        selected.insert(set.request_id, selected_set);
                        status_map.insert(
                            set.request_id,
                            format!(
                                "Loaded {} persisted proposal(s).",
                                set.proposals.len()
                            ),
                        );
                    }
                    let latest_request_id = non_empty_sets.first().map(|s| s.request_id);
                    proposal_items_by_request.set(items);
                    selected_proposal_indexes_by_request.set(selected);
                    proposal_apply_status_by_request.set(status_map);
                    active_proposal_request_id.set(latest_request_id);
                }
            });
        });
    }

    {
        let pdf_url = pdf_url;
        let configured_pdf_path = configured_pdf_path;
        let mut source_code = source_code;
        let mut code_root_label = code_root_label;
        let mut code_tree = code_tree;
        let mut documentation_files = documentation_files;
        let mut documentation_content = documentation_content;
        let mut selected_doc_file = selected_doc_file;
        let mut collapsed_dirs = collapsed_dirs;
        let mut selected_code_file = selected_code_file;
        let mut status = status;
        use_effect(move || {
            spawn_local(async move {
                match load_links_workspace().await {
                    Ok(cfg) => {
                        code_root_label.set(format!("Code Dir: {}", cfg.code_dir));
                        code_tree.set(cfg.code_files.clone());
                        documentation_files.set(cfg.documentation_files.clone());
                        if let Some(first_doc) = cfg.documentation_files.first() {
                            selected_doc_file.set(first_doc.clone());
                            match load_documentation_file(first_doc.clone()).await {
                                Ok(doc) => documentation_content.set(doc.content),
                                Err(err) => documentation_content.set(format!(
                                    "Failed to load documentation '{}': {err}",
                                    first_doc
                                )),
                            }
                        } else {
                            selected_doc_file.set(String::new());
                            documentation_content.set("No documentation files found under configured documentation.paths.".to_string());
                        }
                        if let Some(first) = cfg.code_files.first() {
                            selected_code_file.set(first.clone());
                            match load_code_file(first.clone()).await {
                                Ok(file) => source_code.set(file.content),
                                Err(err) => source_code
                                    .set(format!("Failed to load file '{}': {err}", first)),
                            }
                        } else {
                            selected_code_file.set(String::new());
                            source_code
                                .set("No files found under configured code.dir.".to_string());
                        }
                        status.set(format!("Loading paper from {}", cfg.paper_path));
                        let mut pdf_url = pdf_url;
                        let mut configured_pdf_path = configured_pdf_path;
                        let mut results_status = results_status;
                        let mut status = status;
                        spawn_local(async move {
                            match load_paper_bytes_for_path(cfg.paper_path).await {
                                Ok(pdf) => {
                                    let bytes = js_sys::Uint8Array::from(pdf.pdf_bytes.as_slice());
                                    let blob_url = js_create_pdf_object_url(bytes);
                                    pdf_url.set(blob_url);
                                    configured_pdf_path.set(pdf.pdf_path.clone());
                                    status.set(format!("Loaded paper from {}", pdf.pdf_path));
                                }
                                Err(err) => {
                                    status.set(format!("paper load failed: {err}"));
                                }
                            }
                        });
                    }
                    Err(err) => {
                        status.set(format!("links config load failed: {err}"));
                        code_root_label.set("Code Dir: load failed".to_string());
                        source_code.set(format!(
                            "Failed to load repository files from config:\n{err}"
                        ));
                    }
                }
            });
        });
    }

    let start_task: Rc<RefCell<dyn FnMut(QueuedAgentTask)>> = {
        let mut agent_events_index = agent_events_index;
        let mut agent_done = agent_done;
        let mut active_request_id = active_request_id;
        let mut agent_status = agent_status;
        let mut agent_session_id = agent_session_id;
        let mut agent_chat_items = agent_chat_items;
        let mut next_chat_id = next_chat_id;
        let mut agent_log = agent_log;
        let mut next_log_id = next_log_id;
        let mut agent_requests = agent_requests;
        let mut active_proposal_request_id = active_proposal_request_id;
        let mut active_queued_task = active_queued_task;
        let status = status;

        Rc::new(RefCell::new(move |task: QueuedAgentTask| {
            let log_id = *next_log_id.read();
            next_log_id.set(log_id.saturating_add(1));
            let body = format!(
                "task_type={}\nmodel={}\nselection=\"{}\"\nline_start={} col_start={}\nline_end={} col_end={}\n\nInstruction:\n{}",
                task.req_task,
                model_for_task(&task.req_task),
                task.sentence_text,
                task.line_start,
                task.col_start,
                task.line_end,
                task.col_end,
                task.instruction
            );
            agent_log.write().push(crate::types::AgentLogEntry {
                id: log_id,
                created_ms: now_ms(),
                title: format!("Request #{} started", task.req_id),
                body,
            });

            let mut items = agent_chat_items.read().clone();
            let mut next_id = *next_chat_id.read();
            let separator_id = take_next_id(&mut next_id);
            next_chat_id.set(next_id);
            items.push(AgentChatItem {
                id: separator_id,
                role: "separator".to_string(),
                title: format!("Task #{} · {}", task.req_id, task.req_task),
                summary: String::new(),
                raw: String::new(),
                payload: None,
                expanded: false,
            });
            agent_chat_items.set(items);

            agent_events_index.set(0);
            agent_done.set(false);
            agent_status.set("Starting agent...".to_string());
            active_request_id.set(Some(task.req_id));
            active_queued_task.set(Some(task.clone()));
            agent_session_id.set(String::new());

            let mut status_for_task = status;
            let mut agent_requests_for_task = agent_requests;
            let req_task = task.req_task.clone();
            let sentence_text_for_task = task.sentence_text.clone();
            spawn_local(async move {
                let model = model_for_task(&req_task);
                let server_req = AgentServerRequest {
                    request_id: task.req_id,
                    task_type: req_task.clone(),
                    model: model.clone(),
                    instruction: task.instruction.clone(),
                    selected_text: sentence_text_for_task.clone(),
                    line_start: task.line_start,
                    col_start: task.col_start,
                    line_end: task.line_end,
                    col_end: task.col_end,
                };

                match start_agent_task(server_req).await {
                    Ok(resp) => {
                        agent_session_id.set(resp.session_id);
                        status_for_task.set(format!("Agent started request #{}", task.req_id));
                    }
                    Err(err) => {
                        let model_for_log = model.clone();
                        let mut reqs = agent_requests_for_task.write();
                        if let Some(req) = reqs.iter_mut().find(|r| r.id == task.req_id) {
                            req.status = AgentRequestStatus::Failed;
                            req.completed_ms = Some(now_ms());
                            req.response = format!("Agent start failed: {err}");
                            req.context_snapshot = String::new();
                            req.shell_outputs = Vec::new();
                            req.error = Some(err.to_string());
                            req.model = model;
                        }
                        let log_id = *next_log_id.read();
                        next_log_id.set(log_id.saturating_add(1));
                        let body = format!(
                            "task_type={}\nmodel={}\nstatus=failed\nerror={err}",
                            req_task, model_for_log
                        );
                        agent_log.write().push(crate::types::AgentLogEntry {
                            id: log_id,
                            created_ms: now_ms(),
                            title: format!("Request #{} failed", task.req_id),
                            body,
                        });
                        status_for_task
                            .set(format!("Agent failed to start request #{}", task.req_id));
                    }
                }
            });
        }))
    };

    let start_task_for_ws = start_task.clone();

    {
        let active_queued_task = active_queued_task;
        let pending_tasks = pending_tasks;
        let doc_render_epoch = doc_render_epoch;
        use_effect(move || {
            let active = active_queued_task.read().clone();
            let queue = pending_tasks.read().clone();
            let _doc_epoch = *doc_render_epoch.read();
            let mut paper_indicators = Vec::<serde_json::Value>::new();
            let mut doc_indicators = Vec::<serde_json::Value>::new();
            let mut paper_pos = 1u64;
            let mut doc_pos = 1u64;
            if let Some(ref t) = active {
                if t.origin_kind == "Paper" {
                    paper_indicators.push(serde_json::json!({
                        "req_id": t.req_id,
                        "line_start": t.line_start, "col_start": t.col_start,
                        "line_end": t.line_end, "col_end": t.col_end,
                        "status": "active", "queue_pos": paper_pos
                    }));
                    paper_pos += 1;
                } else if t.origin_kind == "Doc" {
                    doc_indicators.push(serde_json::json!({
                        "req_id": t.req_id,
                        "line_start": t.line_start, "col_start": t.col_start,
                        "line_end": t.line_end, "col_end": t.col_end,
                        "status": "active", "queue_pos": doc_pos
                    }));
                    doc_pos += 1;
                }
            }
            for t in queue.iter() {
                if t.origin_kind == "Paper" {
                    paper_indicators.push(serde_json::json!({
                        "req_id": t.req_id,
                        "line_start": t.line_start, "col_start": t.col_start,
                        "line_end": t.line_end, "col_end": t.col_end,
                        "status": "queued", "queue_pos": paper_pos
                    }));
                    paper_pos += 1;
                } else if t.origin_kind == "Doc" {
                    doc_indicators.push(serde_json::json!({
                        "req_id": t.req_id,
                        "line_start": t.line_start, "col_start": t.col_start,
                        "line_end": t.line_end, "col_end": t.col_end,
                        "status": "queued", "queue_pos": doc_pos
                    }));
                    doc_pos += 1;
                }
            }
            if let Ok(json) = serde_json::to_string(&paper_indicators) {
                let _ = js_set_agent_task_indicators(json);
            }
            if let Ok(json) = serde_json::to_string(&doc_indicators) {
                let _ = js_set_doc_task_indicators(json);
            }
        });
    }

    {
        let agent_session_id = agent_session_id;
        let mut agent_events_index = agent_events_index;
        let mut agent_chat_items = agent_chat_items;
        let mut next_chat_id = next_chat_id;
        let mut agent_done = agent_done;
        let mut agent_requests = agent_requests;
        let mut proposal_items_by_request = proposal_items_by_request;
        let mut selected_proposal_indexes_by_request = selected_proposal_indexes_by_request;
        let mut sentence_popup_open = sentence_popup_open;
        let mut proposal_apply_status_by_request = proposal_apply_status_by_request;
        let mut active_proposal_request_id = active_proposal_request_id;
        let active_request_id = active_request_id;
        let mut agent_status = agent_status;
        let mut websocket_handle = websocket_handle;
        let mut pending_tasks = pending_tasks;
        let mut active_queued_task = active_queued_task;
        let start_task = start_task_for_ws.clone();
        use_effect(move || {
            let session_id = agent_session_id.read().clone();
            if let Some(ws) = websocket_handle.write().take() {
                let _ = ws.close();
            }
            if session_id.is_empty() {
                return;
            }

            agent_done.set(false);
            agent_status.set("Connecting to agent...".to_string());

            let ws_url = build_ws_url(&session_id);
            let ws = match WebSocket::new(&ws_url) {
                Ok(ws) => ws,
                Err(err) => {
                    let mut items = agent_chat_items.read().clone();
                    let mut next_id = *next_chat_id.read();
                    items.push(AgentChatItem {
                        id: take_next_id(&mut next_id),
                        role: "error".to_string(),
                        title: "WebSocket error".to_string(),
                        summary: format!("Failed to connect: {err:?}"),
                        raw: format!("Failed to connect: {err:?}"),
                        payload: None,
                        expanded: true,
                    });
                    next_chat_id.set(next_id);
                    agent_chat_items.set(items);
                    agent_done.set(true);
                    return;
                }
            };

            let start_task = start_task.clone();
            let onmessage = Closure::<dyn FnMut(MessageEvent)>::new(move |event: MessageEvent| {
                let Some(text) = event.data().as_string() else {
                    return;
                };

                let parsed = serde_json::from_str::<AgentEventsResponse>(&text);
                let resp = match parsed {
                    Ok(resp) => resp,
                    Err(err) => {
                        let mut items = agent_chat_items.read().clone();
                        let mut next_id = *next_chat_id.read();
                        items.push(AgentChatItem {
                            id: take_next_id(&mut next_id),
                            role: "error".to_string(),
                            title: "WebSocket parse error".to_string(),
                            summary: err.to_string(),
                            raw: text,
                            payload: None,
                            expanded: true,
                        });
                        next_chat_id.set(next_id);
                        agent_chat_items.set(items);
                        agent_done.set(true);
                        return;
                    }
                };

                if let Some(status) = resp.status.as_deref() {
                    let message = match status {
                        "waiting" => resp
                            .status_detail
                            .clone()
                            .unwrap_or_else(|| "Waiting for agent events...".to_string()),
                        "running" => "Receiving agent events...".to_string(),
                        "done" => "Agent completed.".to_string(),
                        "error" => resp
                            .status_detail
                            .clone()
                            .unwrap_or_else(|| "Agent error.".to_string()),
                        _ => format!("Agent status: {status}"),
                    };
                    agent_status.set(message);
                }

                if !resp.events.is_empty() {
                    let mut items = agent_chat_items.read().clone();
                    let mut next_id = *next_chat_id.read();
                    for event in resp.events.iter() {
                        if let (
                            links_agent::AgentEvent::RequestStarted {
                                system_prompt,
                                model,
                                ..
                            },
                            Some(req_id),
                        ) = (event, *active_request_id.read())
                        {
                            let mut requests = agent_requests.read().clone();
                            if let Some(req) = requests.iter_mut().find(|r| r.id == req_id) {
                                req.system_prompt = system_prompt.clone();
                                req.model = model.clone();
                            }
                            agent_requests.set(requests);
                        }

                        if let (
                            links_agent::AgentEvent::Response { output_text, .. },
                            Some(req_id),
                        ) = (event, *active_request_id.read())
                        {
                            let mut requests = agent_requests.read().clone();
                            if let Some(req) = requests.iter_mut().find(|r| r.id == req_id) {
                                let mut resolved_spans: Vec<AgentHighlightSpan> = Vec::new();
                                let mut links_count = 0usize;
                                if req.task_type == "sentence_extraction" {
                                    if let Ok(out) = serde_json::from_str::<SentenceExtractionOutput>(
                                        output_text,
                                    ) {
                                        resolved_spans = js_resolve_agent_selection_to_highlights(
                                            out.line_start,
                                            out.col_start,
                                            out.line_end,
                                            out.col_end,
                                            out.display_sentence.clone(),
                                        )
                                        .ok()
                                        .and_then(|v| {
                                            serde_wasm_bindgen::from_value::<
                                                    Vec<AgentHighlightSpan>,
                                                >(v)
                                                .ok()
                                        })
                                        .unwrap_or_default();
                                        for span in &resolved_spans {
                                            let js_indexes =
                                                serde_wasm_bindgen::to_value(&span.token_indexes)
                                                    .unwrap_or(wasm_bindgen::JsValue::NULL);
                                            js_set_agent_highlighted_token_indexes(
                                                span.page, js_indexes,
                                            );
                                            let empty_indexes =
                                                serde_wasm_bindgen::to_value(&Vec::<usize>::new())
                                                    .unwrap_or(wasm_bindgen::JsValue::NULL);
                                            js_set_highlighted_token_indexes(
                                                span.page,
                                                empty_indexes,
                                            );
                                        }
                                    }
                                } else if req.task_type == "link_discovery" {
                                    if let Ok(out) =
                                        serde_json::from_str::<LinkProposalOutput>(output_text)
                                    {
                                        let req_id_for_set = req_id;
                                        let proposals = out.proposals.clone();
                                        let mut by_request =
                                            proposal_items_by_request.read().clone();
                                        by_request.insert(req_id_for_set, proposals.clone());
                                        proposal_items_by_request.set(by_request);
                                        let mut selected = BTreeSet::new();
                                        for i in 0..proposals.len() {
                                            selected.insert(i);
                                        }
                                        let mut selected_map =
                                            selected_proposal_indexes_by_request.read().clone();
                                        selected_map.insert(req_id_for_set, selected);
                                        selected_proposal_indexes_by_request.set(selected_map);
                                        if !*sentence_popup_open.read() {
                                            sentence_popup_open.set(true);
                                            active_proposal_request_id.set(Some(req_id_for_set));
                                        }
                                        let mut status_map =
                                            proposal_apply_status_by_request.read().clone();
                                        status_map.insert(req_id_for_set, format!(
                                            "Received {} proposal(s) from agent.",
                                            proposals.len()
                                        ));
                                        proposal_apply_status_by_request.set(status_map);
                                        spawn_local(async move {
                                            let _ = save_proposal_set(SaveProposalSetRequest {
                                                request_id: req_id_for_set,
                                                proposals,
                                            })
                                            .await;
                                        });
                                        links_count = out.proposals.len();
                                        for proposal in &out.proposals {
                                            let Some(origin) = proposal.origin.as_ref() else {
                                                continue;
                                            };
                                            if origin.kind == "Doc" {
                                                let _ = js_set_doc_agent_highlight(
                                                    origin.line_start.max(1) as usize,
                                                    origin.line_end.max(1) as usize,
                                                );
                                                continue;
                                            }
                                            if origin.kind != "Paper" {
                                                continue;
                                            }
                                            let spans = js_resolve_agent_selection_to_highlights(
                                                origin.line_start.max(0) as usize,
                                                origin.col_start.max(0) as usize,
                                                origin.line_end.max(0) as usize,
                                                origin.col_end.max(0) as usize,
                                                origin.display_text.clone(),
                                            )
                                            .ok()
                                            .and_then(|v| {
                                                serde_wasm_bindgen::from_value::<
                                                    Vec<AgentHighlightSpan>,
                                                >(v)
                                                .ok()
                                            })
                                            .unwrap_or_default();
                                            for span in &spans {
                                                let js_indexes = serde_wasm_bindgen::to_value(
                                                    &span.token_indexes,
                                                )
                                                .unwrap_or(wasm_bindgen::JsValue::NULL);
                                                js_set_agent_highlighted_token_indexes(
                                                    span.page, js_indexes,
                                                );
                                                let empty_indexes = serde_wasm_bindgen::to_value(
                                                    &Vec::<usize>::new(),
                                                )
                                                .unwrap_or(wasm_bindgen::JsValue::NULL);
                                                js_set_highlighted_token_indexes(
                                                    span.page,
                                                    empty_indexes,
                                                );
                                            }
                                            resolved_spans.extend(spans);
                                        }
                                    }
                                }
                                req.response = output_text.to_string();
                                req.resolved_spans = resolved_spans;
                                req.links_count = links_count;
                            }
                            agent_requests.set(requests);
                        }

                        let mut new_items = event_to_chat_items(event, &mut next_id);
                        items.append(&mut new_items);
                    }
                    next_chat_id.set(next_id);
                    agent_chat_items.set(items);
                }

                agent_events_index.set(resp.next_index);
                if let Some(err) = resp.error.clone() {
                    if !*agent_done.read() {
                        let mut items = agent_chat_items.read().clone();
                        let mut next_id = *next_chat_id.read();
                        items.push(AgentChatItem {
                            id: take_next_id(&mut next_id),
                            role: "error".to_string(),
                            title: "Agent error".to_string(),
                            summary: err.clone(),
                            raw: err,
                            payload: None,
                            expanded: true,
                        });
                        next_chat_id.set(next_id);
                        agent_chat_items.set(items);
                        agent_done.set(true);
                    }
                }
                if resp.done {
                    agent_done.set(true);
                    if let Some(req_id) = *active_request_id.read() {
                        let mut requests = agent_requests.read().clone();
                        if let Some(req) = requests.iter_mut().find(|r| r.id == req_id) {
                            req.status = if resp.error.is_some() {
                                AgentRequestStatus::Failed
                            } else {
                                AgentRequestStatus::Done
                            };
                            req.completed_ms = Some(now_ms());
                        }
                        agent_requests.set(requests);
                    }

                    if let Some(next_task) = {
                        let mut queue = pending_tasks.write();
                        if queue.is_empty() {
                            None
                        } else {
                            Some(queue.remove(0))
                        }
                    } {
                        start_task.borrow_mut()(next_task);
                    } else {
                        active_queued_task.set(None);
                    }
                }
            });

            ws.set_onmessage(Some(onmessage.as_ref().unchecked_ref()));
            onmessage.forget();

            let onerror = Closure::<dyn FnMut(Event)>::new(move |event: Event| {
                let mut items = agent_chat_items.read().clone();
                let mut next_id = *next_chat_id.read();
                items.push(AgentChatItem {
                    id: take_next_id(&mut next_id),
                    role: "error".to_string(),
                    title: "WebSocket error".to_string(),
                    summary: "WebSocket encountered an error.".to_string(),
                    raw: format!("Event: {:?}", event.type_()),
                    payload: None,
                    expanded: true,
                });
                next_chat_id.set(next_id);
                agent_chat_items.set(items);
                agent_status.set("WebSocket error.".to_string());
                agent_done.set(true);
            });
            ws.set_onerror(Some(onerror.as_ref().unchecked_ref()));
            onerror.forget();

            let onclose = Closure::<dyn FnMut(CloseEvent)>::new(move |event: CloseEvent| {
                let mut items = agent_chat_items.read().clone();
                let mut next_id = *next_chat_id.read();
                let summary = format!(
                    "Closed (code={}, clean={})",
                    event.code(),
                    event.was_clean()
                );
                let raw = format!("reason={}", event.reason());
                items.push(AgentChatItem {
                    id: take_next_id(&mut next_id),
                    role: "system".to_string(),
                    title: "WebSocket closed".to_string(),
                    summary,
                    raw,
                    payload: None,
                    expanded: true,
                });
                next_chat_id.set(next_id);
                agent_chat_items.set(items);
                agent_status.set("WebSocket closed.".to_string());
                agent_done.set(true);
            });
            ws.set_onclose(Some(onclose.as_ref().unchecked_ref()));
            onclose.forget();

            websocket_handle.set(Some(ws));
        });
    }

    let make_on_click_payload: Rc<
        RefCell<dyn FnMut() -> Closure<dyn FnMut(wasm_bindgen::JsValue)>>,
    > = {
        let mut sentence_models = sentence_models;
        let mut active_sentence = active_sentence;
        let mut status = status;
        let mut selected_sentence = selected_sentence;
        let mut selection_instruction = selection_instruction;
        let mut sentence_popup_open = sentence_popup_open;
        let mut sentence_popup_page = sentence_popup_page;
        let mut sentence_popup_line_start = sentence_popup_line_start;
        let mut sentence_popup_col_start = sentence_popup_col_start;
        let mut sentence_popup_line_end = sentence_popup_line_end;
        let mut sentence_popup_col_end = sentence_popup_col_end;
        let mut sentence_popup_origin_kind = sentence_popup_origin_kind;
        let mut sentence_popup_origin_rel_path = sentence_popup_origin_rel_path;
        let mut custom_instruction = custom_instruction;
        let mut popup_action = popup_action;

        Rc::new(RefCell::new(move || {
            Closure::<dyn FnMut(wasm_bindgen::JsValue)>::new(move |value: wasm_bindgen::JsValue| {
                let payload: ClickPayload = match serde_wasm_bindgen::from_value(value) {
                    Ok(v) => v,
                    Err(_) => {
                        status.set("Failed to decode click payload".to_string());
                        return;
                    }
                };

                let signature = token_signature(&payload.tokens);
                let mut model_map = sentence_models.write();
                let model = model_map
                    .entry(payload.page)
                    .or_insert_with(|| PageSentenceModel {
                        token_signature: signature,
                        token_count: payload.tokens.len(),
                        ranges: group_tokens_into_sentences(&payload.tokens),
                    });

                if model.token_signature != signature || model.token_count != payload.tokens.len() {
                    *model = PageSentenceModel {
                        token_signature: signature,
                        token_count: payload.tokens.len(),
                        ranges: group_tokens_into_sentences(&payload.tokens),
                    };
                }

                if let Some((idx, sentence)) = model.ranges.iter().enumerate().find(|(_, s)| {
                    payload.clicked_token_index >= s.start && payload.clicked_token_index < s.end
                }) {
                    active_sentence.write().insert(payload.page, idx);
                    let sentence_text = sentence_text_from_range(&payload.tokens, sentence);
                    selected_sentence.set(sentence_text.clone());
                    let selection_coords = match js_get_selection_line_columns(
                        payload.page,
                        sentence.start,
                        sentence.end,
                    ) {
                        Ok(value) => {
                            serde_wasm_bindgen::from_value::<SelectionLineColumns>(value).ok()
                        }
                        Err(_) => None,
                    };
                    let (line_start, col_start, line_end, col_end) =
                        if let Some(ref coords) = selection_coords {
                            (
                                coords.line_start,
                                coords.col_start,
                                coords.line_end,
                                coords.col_end,
                            )
                        } else {
                            (1, 1, 1, 1)
                        };
                    let origin_ref = format!("Page: {}", payload.page);
                    let instruction = build_selection_instruction(
                        "link_discovery",
                        "Paper",
                        &origin_ref,
                        selection_coords.as_ref(),
                        &sentence_text,
                    );
                    selection_instruction.set(instruction.clone());
                    sentence_popup_page.set(payload.page);
                    sentence_popup_line_start.set(line_start);
                    sentence_popup_col_start.set(col_start);
                    sentence_popup_line_end.set(line_end);
                    sentence_popup_col_end.set(col_end);
                    sentence_popup_origin_kind.set("Paper".to_string());
                    sentence_popup_origin_rel_path.set(String::new());
                    popup_action.set("discover".to_string());
                    custom_instruction.set(String::new());
                    sentence_popup_open.set(true);
                    status.set(format!(
                        "Highlighted sentence {} on page {}. Choose an action in the popup.",
                        idx + 1,
                        payload.page
                    ));
                } else {
                    status.set(format!(
                        "No sentence range found for token {} on page {}",
                        payload.clicked_token_index, payload.page
                    ));
                }
            })
        }))
    };

    {
        let pdf_url = pdf_url;
        let mut on_click_callback = on_click_callback;
        let mut status = status;
        let mut sentence_models = sentence_models;
        let mut active_sentence = active_sentence;
        let mut last_rendered_pdf_url = last_rendered_pdf_url;
        let mut active_pdf_render_job = active_pdf_render_job;
        let make_on_click_payload = make_on_click_payload.clone();

        use_effect(move || {
            let pdf_url = pdf_url.read().clone();
            if *last_rendered_pdf_url.read() == pdf_url {
                return;
            }
            last_rendered_pdf_url.set(pdf_url.clone());
            let job_id = active_pdf_render_job.read().saturating_add(1);
            active_pdf_render_job.set(job_id);

            status.set(format!("Loading {pdf_url}"));
            sentence_models.set(HashMap::new());
            active_sentence.set(HashMap::new());

            if on_click_callback.peek().is_none() {
                on_click_callback.set(Some(make_on_click_payload.borrow_mut()()));
            }

            let on_click_ref: Function = on_click_callback
                .peek()
                .as_ref()
                .expect("on_click callback must be initialized")
                .as_ref()
                .unchecked_ref::<Function>()
                .clone();

            let mut status_for_task = status;
            let active_pdf_render_job_for_task = active_pdf_render_job;
            spawn_local(async move {
                match js_render_pdf(pdf_url, "pdf-root".to_string(), on_click_ref).await {
                    Ok(()) => {
                        if *active_pdf_render_job_for_task.read() == job_id {
                            status_for_task
                                .set("Paper loaded. Click text to discover links.".to_string());
                            let next_epoch = pdf_render_epoch.read().wrapping_add(1);
                            pdf_render_epoch.set(next_epoch);
                        }
                    }
                    Err(err) => {
                        let msg = js_error_message(&err);
                        if *active_pdf_render_job_for_task.read() == job_id {
                            status_for_task.set(format!("renderPdf failed: {msg}"));
                        }
                        web_sys::console::error_2(&"renderPdf failed".into(), &err);
                    }
                }
            });
        });
    }

    {
        let links = links;
        let selected_code_file = selected_code_file;
        let selected_doc_file = selected_doc_file;
        let pdf_render_epoch = pdf_render_epoch;
        let code_render_epoch = code_render_epoch;
        let doc_render_epoch = doc_render_epoch;
        let collapsed_dirs = collapsed_dirs;
        let mut link_spline_paths = link_spline_paths;
        use_effect(move || {
            let links_snap = links.read().clone();
            let code_file = selected_code_file.read().clone();
            let doc_file = selected_doc_file.read().clone();
            let _epoch = *pdf_render_epoch.read();
            let _code_epoch = *code_render_epoch.read();
            let _doc_epoch = *doc_render_epoch.read();
            let _collapsed = collapsed_dirs.read();

            js_clear_link_highlights();
            js_clear_code_link_highlights();
            js_clear_doc_link_highlights();

            // PDF highlights: pass line/col/text per link to JS for char-based rendering
            let pdf_highlights: Vec<serde_json::Value> = links_snap
                .iter()
                .flat_map(|link| {
                    let color = link_color(link.id);
                    let id = link.id;
                    [&link.a, &link.b].into_iter().filter_map(move |anchor| {
                        if let Anchor::Paper(a) = anchor {
                            Some(serde_json::json!({
                                "line_start": a.plaintext_line_start,
                                "col_start": a.plaintext_col_start,
                                "line_end": a.plaintext_line_end,
                                "col_end": a.plaintext_col_end,
                                "display_text": a.display_text,
                                "color": color,
                                "link_id": id,
                            }))
                        } else {
                            None
                        }
                    })
                })
                .collect();
            if let Ok(json) = serde_json::to_string(&pdf_highlights) {
                let _ = js_set_link_pdf_char_highlights(json);
            }

            // Code highlights for current file
            let code_highlights: Vec<serde_json::Value> = links_snap
                .iter()
                .flat_map(|l| {
                    let color = link_color(l.id);
                    let id = l.id;
                    let code_file_clone = code_file.clone();
                    [&l.a, &l.b].into_iter().filter_map(move |a| {
                        if let Anchor::Code(c) = a {
                            if c.rel_path == code_file_clone {
                                return Some(serde_json::json!({
                                    "line_start": c.line_start,
                                    "line_end": c.line_end,
                                    "color": color,
                                    "link_id": id,
                                }));
                            }
                        }
                        None
                    })
                })
                .collect();
            if !code_highlights.is_empty() {
                if let Ok(json) = serde_json::to_string(&code_highlights) {
                    let _ = js_apply_code_link_highlights(json);
                }
            }

            // Doc highlights for current doc file
            if !doc_file.is_empty() {
                let doc_highlights: Vec<serde_json::Value> = links_snap
                    .iter()
                    .flat_map(|l| {
                        let color = link_color(l.id);
                        let id = l.id;
                        let doc_file_clone = doc_file.clone();
                        [&l.a, &l.b].into_iter().filter_map(move |a| {
                            if let Anchor::Doc(d) = a {
                                if d.rel_path == doc_file_clone {
                                    return Some(serde_json::json!({
                                        "line_start": d.line_start,
                                        "line_end": d.line_end,
                                        "color": color,
                                        "link_id": id,
                                    }));
                                }
                            }
                            None
                        })
                    })
                    .collect();
                if !doc_highlights.is_empty() {
                    if let Ok(json) = serde_json::to_string(&doc_highlights) {
                        let _ = js_apply_doc_link_highlights(json);
                    }
                }
            }

            // Update spline paths
            let rects_json = js_get_link_anchor_rects();
            if let Ok(rects) = serde_json::from_str::<Vec<LinkAnchorRect>>(&rects_json) {
                link_spline_paths.set(build_spline_paths(&rects, &links_snap));
            }
        });
    }

    {
        let links = links;
        let mut link_spline_paths = link_spline_paths;
        let mut scroll_listener_handle = scroll_listener_handle;
        use_effect(move || {
            let closure = Closure::<dyn FnMut()>::new(move || {
                let links_snap = links.read().clone();
                let rects_json = js_get_link_anchor_rects();
                if let Ok(rects) = serde_json::from_str::<Vec<LinkAnchorRect>>(&rects_json) {
                    link_spline_paths.set(build_spline_paths(&rects, &links_snap));
                }
            });
            if let Some(doc) = web_sys::window().and_then(|w| w.document()) {
                let cb = closure.as_ref().unchecked_ref();
                for id in ["pdf-root", "code-view", "doc-view-pre"] {
                    if let Some(el) = doc.get_element_by_id(id) {
                        let _ = el.add_event_listener_with_callback("scroll", cb);
                    }
                }
            }
            scroll_listener_handle.set(Some(closure));
        });
    }

    {
        use_effect(move || {
            js_setup_spline_tooltip("spline-overlay".to_string(), "link-tooltip".to_string());
        });
    }

    let chat_items = agent_chat_items.read().clone();
    let filter_value = chat_filter.read().clone();
    let filtered_chat_items: Vec<AgentChatItem> = chat_items
        .iter()
        .filter(|item| {
            let role = item.role.as_str();
            role == "separator"
                || filter_value == "all"
                || role == filter_value
                || (filter_value == "tool" && (role == "tool-call" || role == "tool-result"))
                || (filter_value == "network" && role == "network")
        })
        .cloned()
        .collect();
    let active_req = *active_request_id.read();
    let is_done = *agent_done.read();
    let agent_status_text = agent_status.read().clone();
    let active_req_snapshot = active_req.and_then(|req_id| {
        agent_requests
            .read()
            .iter()
            .find(|req| req.id == req_id)
            .cloned()
    });
    let detail_title = agent_detail_title.read().clone();
    let detail_content = agent_detail_content.read().clone();
    let popup_open = *sentence_popup_open.read();
    let popup_request_id = *active_proposal_request_id.read();
    let popup_proposals = popup_request_id
        .and_then(|rid| proposal_items_by_request.read().get(&rid).cloned())
        .unwrap_or_default();
    let popup_selected_indexes = popup_request_id
        .and_then(|rid| selected_proposal_indexes_by_request.read().get(&rid).cloned())
        .unwrap_or_default();
    let popup_apply_status = popup_request_id
        .and_then(|rid| proposal_apply_status_by_request.read().get(&rid).cloned())
        .unwrap_or_default();
    let mut popup_request_ids: Vec<u64> = proposal_items_by_request
        .read()
        .iter()
        .filter_map(|(rid, proposals)| if proposals.is_empty() { None } else { Some(*rid) })
        .collect();
    popup_request_ids.sort_unstable();
    let total_sets = popup_request_ids.len();
    let current_pos = popup_request_ids.iter().position(|&r| Some(r) == popup_request_id).unwrap_or(0);

    let file_link_map: std::collections::HashMap<String, Vec<u64>> = {
        let mut map: std::collections::HashMap<String, Vec<u64>> = std::collections::HashMap::new();
        for link in links.read().iter() {
            for anchor in [&link.a, &link.b] {
                if let Anchor::Code(c) = anchor {
                    map.entry(c.rel_path.clone()).or_default().push(link.id);
                }
            }
        }
        map
    };

    let svg_content = {
        let paths = link_spline_paths.read();
        let current_kind = if *left_panel_tab.read() == "docs" { "doc" } else { "paper" };
        let path_els: String = paths
            .iter()
            .filter(|p| p.origin_kind == current_kind)
            .map(|p| {
                let d = bezier_d(p.pdf_x, p.pdf_y, p.code_x, p.code_y);
                let (vis_w, hit_w) = if p.is_tree { (3.0_f32, 18_u32) } else { (2.0_f32, 14_u32) };
                let match_state = spline_match_state(&p.links_info);
                let stroke_color = if match_state == SplineMatchState::NoMatch {
                    muted_hex(&p.color)
                } else {
                    p.color.clone()
                };
                let (dash, opacity) = match match_state {
                    SplineMatchState::Match => ("", "0.85"),
                    SplineMatchState::NoMatch => ("8 6", "0.58"),
                    SplineMatchState::Mixed => ("10 4 2 4", "0.76"),
                };
                let match_state_str = match match_state {
                    SplineMatchState::Match => "match",
                    SplineMatchState::NoMatch => "no_match",
                    SplineMatchState::Mixed => "mixed",
                };
                let is_tree_str = if p.is_tree { "true" } else { "false" };
                let filename_safe = p.filename
                    .replace('&', "&amp;").replace('"', "&quot;");
                // encode links_info as JSON for the tooltip
                let links_json: String = {
                    let items: Vec<String> = p.links_info.iter().map(|(id, m, n)| {
                        let n_safe = n.replace('\\', "\\\\").replace('"', "\\\"");
                        format!(r#"{{"id":{},"matches":{},"note":"{}"}}"#, id, m, n_safe)
                    }).collect();
                    format!("[{}]", items.join(","))
                };
                let links_json_safe = links_json
                    .replace('&', "&amp;").replace('"', "&quot;");
                let marker = match match_state {
                    SplineMatchState::Match => format!(
                        r#"<circle cx="{:.1}" cy="{:.1}" r="3.2" fill="{}" stroke="white" stroke-width="1.2" pointer-events="none"/>"#,
                        p.code_x, p.code_y, stroke_color
                    ),
                    SplineMatchState::NoMatch => format!(
                        r#"<path d="M {:.1} {:.1} L {:.1} {:.1} M {:.1} {:.1} L {:.1} {:.1}" stroke="{}" stroke-width="2.0" stroke-linecap="round" pointer-events="none"/>"#,
                        p.code_x - 4.0,
                        p.code_y - 4.0,
                        p.code_x + 4.0,
                        p.code_y + 4.0,
                        p.code_x - 4.0,
                        p.code_y + 4.0,
                        p.code_x + 4.0,
                        p.code_y - 4.0,
                        stroke_color
                    ),
                    SplineMatchState::Mixed => format!(
                        r#"<circle cx="{:.1}" cy="{:.1}" r="4.0" fill="none" stroke="{}" stroke-width="2.0" pointer-events="none"/>"#,
                        p.code_x, p.code_y, stroke_color
                    ),
                };
                let dash_attr = if dash.is_empty() {
                    String::new()
                } else {
                    format!(r#" stroke-dasharray="{dash}""#)
                };
                let origin_kind_safe = p.origin_kind.as_str();
                format!(
                    r#"<g data-is-tree="{is_tree_str}" data-match-state="{match_state_str}" data-pdf-y="{:.1}" data-filename="{filename_safe}" data-links-json="{links_json_safe}" data-origin-kind="{origin_kind_safe}"><path d="{d}" stroke="{stroke_color}" stroke-width="{vis_w}" fill="none" opacity="{opacity}"{dash_attr} pointer-events="none"/>{marker}<path d="{d}" stroke="transparent" stroke-width="{hit_w}" fill="none" pointer-events="stroke" style="cursor:help"/></g>"#,
                    p.pdf_y
                )
            })
            .collect();
        format!(
            r#"<svg style="position:absolute;inset:0;width:100%;height:100%;pointer-events:none;overflow:visible;z-index:20">{path_els}</svg>"#
        )
    };

    rsx! {
        style { "{APP_CSS}" }
        div { class: "viewer",
            h2 { "Links Explorer: Paper, Docs, and Code" }
            div { class: "toolbar",
                input {
                    value: "{configured_pdf_path}",
                    readonly: true,
                }
                select {
                    class: "task-select",
                    value: "{selected_task}",
                    onchange: move |evt| {
                        let next = evt.value().to_string();
                        selected_task.set(next.clone());
                    },
                    option { value: "link_discovery", "link_discovery" }
                    option { value: "sentence_extraction", "sentence_extraction" }
                }
                button {
                    onclick: move |_| {
                        let pdf_url = pdf_url;
                        let configured_pdf_path = configured_pdf_path;
                        let mut source_code = source_code;
                        let mut code_root_label = code_root_label;
                        let mut code_tree = code_tree;
                        let mut documentation_files = documentation_files;
                        let mut documentation_content = documentation_content;
                        let mut selected_doc_file = selected_doc_file;
                        let mut collapsed_dirs = collapsed_dirs;
                        let mut selected_code_file = selected_code_file;
                        let mut links = links;
                        let results_status = results_status;
                        let mut status = status;
                        spawn_local(async move {
                            if let Err(err) = reload_backend_state().await {
                                status.set(format!("backend state reload failed: {err}"));
                                return;
                            }
                            match load_links_workspace().await {
                                Ok(cfg) => {
                                    code_root_label.set(format!("Code Dir: {}", cfg.code_dir));
                                    code_tree.set(cfg.code_files.clone());
                                    documentation_files.set(cfg.documentation_files.clone());
                                    if let Some(first_doc) = cfg.documentation_files.first() {
                                        selected_doc_file.set(first_doc.clone());
                                        match load_documentation_file(first_doc.clone()).await {
                                            Ok(doc) => documentation_content.set(doc.content),
                                            Err(err) => documentation_content.set(format!("Failed to load documentation '{}': {err}", first_doc)),
                                        }
                                    } else {
                                        selected_doc_file.set(String::new());
                                        documentation_content.set("No documentation files found under configured documentation.paths.".to_string());
                                    }
                                    if let Some(first) = cfg.code_files.first() {
                                        selected_code_file.set(first.clone());
                                        match load_code_file(first.clone()).await {
                                            Ok(file) => source_code.set(file.content),
                                            Err(err) => source_code.set(format!("Failed to load file '{}': {err}", first)),
                                        }
                                    } else {
                                        selected_code_file.set(String::new());
                                        source_code.set("No files found under configured code.dir.".to_string());
                                    }
                                    status.set(format!("Reloaded links config; loading paper from {}", cfg.paper_path));
                                    if let Ok(resp) = load_links().await {
                                        links.set(resp.links);
                                    }
                                    let mut pdf_url = pdf_url;
                                    let mut configured_pdf_path = configured_pdf_path;
                                    let mut status = status;
                                    spawn_local(async move {
                                        match load_paper_bytes_for_path(cfg.paper_path).await {
                                            Ok(pdf) => {
                                                let bytes = js_sys::Uint8Array::from(pdf.pdf_bytes.as_slice());
                                                let blob_url = js_create_pdf_object_url(bytes);
                                                pdf_url.set(blob_url);
                                                configured_pdf_path.set(pdf.pdf_path.clone());
                                                status.set(format!("Reloaded links config (paper: {})", pdf.pdf_path));
                                            }
                                            Err(err) => {
                                                status.set(format!("paper reload failed: {err}"));
                                            }
                                        }
                                    });
                                }
                                Err(err) => {
                                    status.set(format!("links config reload failed: {err}"));
                                    code_root_label.set("Code Dir: reload failed".to_string());
                                    source_code.set(format!("Failed to reload repository files from config:\n{err}"));
                                }
                            }
                        });
                    },
                    "Reload links.toml"
                }
                button {
                    onclick: move |_| {
                        let mut results_status = results_status;
                        spawn_local(async move {
                            let results_value = match js_get_results_payload() {
                                Ok(v) => v,
                                Err(err) => {
                                    let msg = js_error_message(&err);
                                    results_status.set(format!("Results capture failed: {msg}"));
                                    return;
                                }
                            };

                            let req: crate::types::ResultWriteRequest =
                                match serde_wasm_bindgen::from_value(results_value) {
                                    Ok(v) => v,
                                    Err(err) => {
                                        results_status.set(format!("Results decode failed: {err}"));
                                        return;
                                    }
                                };

                            match write_results_files(req).await {
                                Ok(resp) => results_status.set(format!(
                                    "Results written: {}, {}",
                                    resp.text_path, resp.index_path
                                )),
                                Err(err) => results_status.set(format!("Results write failed: {err}")),
                            }
                        });
                    },
                    "Write Results Files"
                }
                button {
                    onclick: move |_| {
                        let next = !*debug_enabled.read();
                        debug_enabled.set(next);
                        js_set_debug_mode(next);
                    },
                    if *debug_enabled.read() { "Debug: On" } else { "Debug: Off" }
                }
            }
            p { "{status}" }
            p { "{results_status}" }
            if popup_open {
                div { class: "proposal-popup-backdrop",
                    div { class: "proposal-popup",
                        div { class: "proposal-popup-head",
                            h3 { "Sentence Actions" }
                            button {
                                class: "agent-btn ghost",
                                onclick: move |_| sentence_popup_open.set(false),
                                "Close"
                            }
                        }
                        p { class: "proposal-meta",
                            if *sentence_popup_origin_kind.read() == "Paper" {
                                "Page {sentence_popup_page.read()}, lines {sentence_popup_line_start.read()}:{sentence_popup_col_start.read()}-{sentence_popup_line_end.read()}:{sentence_popup_col_end.read()}"
                            } else {
                                "{sentence_popup_origin_rel_path.read()}, lines {sentence_popup_line_start.read()}:{sentence_popup_col_start.read()}-{sentence_popup_line_end.read()}:{sentence_popup_col_end.read()}"
                            }
                        }
                        if total_sets > 0 {
                            div { class: "proposal-actions",
                                button {
                                    class: "agent-chip",
                                    disabled: current_pos == 0,
                                    onclick: {
                                        let prev_id = if current_pos > 0 { popup_request_ids.get(current_pos - 1).copied() } else { None };
                                        move |_| { if let Some(id) = prev_id { active_proposal_request_id.set(Some(id)); } }
                                    },
                                    "\u{2190}"
                                }
                                span { class: "agent-badge",
                                    "Set {current_pos + 1} / {total_sets}"
                                }
                                button {
                                    class: "agent-chip",
                                    disabled: current_pos + 1 >= total_sets,
                                    onclick: {
                                        let next_id = popup_request_ids.get(current_pos + 1).copied();
                                        move |_| { if let Some(id) = next_id { active_proposal_request_id.set(Some(id)); } }
                                    },
                                    "\u{2192}"
                                }
                            }
                        }
                        pre { class: "prompt-view", "{selected_sentence.read()}" }
                        div { class: "proposal-actions",
                            button {
                                class: if *popup_action.read() == "discover" { "agent-chip active" } else { "agent-chip" },
                                onclick: move |_| {
                                    popup_action.set("discover".to_string());
                                    custom_instruction.set("Find related implementation links for this sentence.".to_string());
                                },
                                "Discover"
                            }
                            button {
                                class: if *popup_action.read() == "update" { "agent-chip active" } else { "agent-chip" },
                                onclick: move |_| {
                                    popup_action.set("update".to_string());
                                    custom_instruction.set("Review existing links for this sentence and propose updates.".to_string());
                                },
                                "Update"
                            }
                            button {
                                class: if *popup_action.read() == "delete" { "agent-chip active" } else { "agent-chip" },
                                onclick: move |_| {
                                    popup_action.set("delete".to_string());
                                    custom_instruction.set("Identify incorrect links for this sentence and propose deletions.".to_string());
                                },
                                "Delete"
                            }
                        }
                        textarea {
                            class: "proposal-custom",
                            rows: "4",
                            value: "{custom_instruction}",
                            placeholder: "Custom instruction for the agent...",
                            oninput: move |evt| custom_instruction.set(evt.value().to_string()),
                        }
                        div { class: "proposal-buttons",
                            button {
                                class: "agent-btn",
                                onclick: move |_| {
                                    let sentence_text = selected_sentence.read().clone();
                                    if sentence_text.trim().is_empty() {
                                        status.set("No selected sentence.".to_string());
                                        return;
                                    }
                                    let mut instruction = selection_instruction.read().clone();
                                    let action_hint = match popup_action.read().as_str() {
                                        "update" => "Focus on updating existing links when possible.",
                                        "delete" => "Focus on finding incorrect links and proposing deletions.",
                                        _ => "Focus on proposing useful new links.",
                                    };
                                    if !action_hint.is_empty() {
                                        instruction.push_str("\n\nAction focus:\n");
                                        instruction.push_str(action_hint);
                                    }
                                    let custom = custom_instruction.read().trim().to_string();
                                    if !custom.is_empty() {
                                        instruction.push_str("\n\nUser instruction:\n");
                                        instruction.push_str(&custom);
                                    }

                                    let req_task = "link_discovery".to_string();
                                    let line_start = *sentence_popup_line_start.read();
                                    let col_start = *sentence_popup_col_start.read();
                                    let line_end = *sentence_popup_line_end.read();
                                    let col_end = *sentence_popup_col_end.read();

                                    let req_id = *next_agent_request_id.read();
                                    let created_ms = now_ms();
                                    next_agent_request_id.set(req_id.saturating_add(1));
                                    {
                                        let mut reqs = agent_requests.write();
                                        for req in reqs.iter_mut() {
                                            req.expanded = false;
                                        }
                                        reqs.insert(
                                            0,
                                            AgentRequest {
                                                id: req_id,
                                                status: AgentRequestStatus::Pending,
                                                task_type: req_task.clone(),
                                                created_ms,
                                                completed_ms: None,
                                                selection_text: sentence_text.clone(),
                                                line_start,
                                                col_start,
                                                line_end,
                                                col_end,
                                                instruction: instruction.clone(),
                                                system_prompt: String::new(),
                                                model: model_for_task(&req_task),
                                                response: "Waiting for agent response...".to_string(),
                                                context_snapshot: String::new(),
                                                shell_outputs: Vec::new(),
                                                error: None,
                                                resolved_spans: Vec::new(),
                                                links_count: 0,
                                                expanded: true,
                                            },
                                        );
                                    }

                                    let task = QueuedAgentTask {
                                        req_id,
                                        req_task: req_task.clone(),
                                        instruction: instruction.clone(),
                                        sentence_text: sentence_text.clone(),
                                        line_start,
                                        col_start,
                                        line_end,
                                        col_end,
                                        origin_kind: sentence_popup_origin_kind.read().clone(),
                                        origin_rel_path: sentence_popup_origin_rel_path.read().clone(),
                                    };

                                    sentence_popup_open.set(false);
                                    if active_request_id.read().is_some() && !*agent_done.read() {
                                        let mut queue = pending_tasks.write();
                                        queue.push(task.clone());
                                        let queued_count = queue.len();
                                        let log_id = *next_log_id.read();
                                        next_log_id.set(log_id.saturating_add(1));
                                        let body = format!(
                                        "task_type={req_task}\nmodel={}\nselection=\"{}\"\nline_start={line_start} col_start={col_start}\nline_end={line_end} col_end={col_end}\n\nInstruction:\n{instruction}",
                                        model_for_task(&req_task),
                                        sentence_text
                                    );
                                        agent_log.write().push(crate::types::AgentLogEntry {
                                            id: log_id,
                                            created_ms: now_ms(),
                                            title: format!("Request #{req_id} queued"),
                                            body,
                                        });
                                        status.set(format!(
                                            "Queued request #{req_id} ({} pending)",
                                            queued_count
                                        ));
                                    } else {
                                        start_task.borrow_mut()(task);
                                    }
                                },
                                "Ask Agent"
                            }
                            button {
                                class: "agent-btn",
                                onclick: move |_| {
                                    let Some(req_id) = *active_proposal_request_id.read() else {
                                        status.set("No proposal request selected.".to_string());
                                        return;
                                    };
                                    let proposals = proposal_items_by_request
                                        .read()
                                        .get(&req_id)
                                        .cloned()
                                        .unwrap_or_default();
                                    let selected = selected_proposal_indexes_by_request
                                        .read()
                                        .get(&req_id)
                                        .cloned()
                                        .unwrap_or_default();
                                    let mut chosen: Vec<LinkProposal> = Vec::new();
                                    let mut remaining: Vec<LinkProposal> = Vec::new();
                                    for (idx, proposal) in proposals.iter().cloned().enumerate() {
                                        if selected.contains(&idx) {
                                            chosen.push(proposal);
                                        } else {
                                            remaining.push(proposal);
                                        }
                                    }
                                    if chosen.is_empty() {
                                        let mut status_map = proposal_apply_status_by_request.read().clone();
                                        status_map.insert(req_id, "No proposals selected.".to_string());
                                        proposal_apply_status_by_request.set(status_map);
                                        return;
                                    }
                                    let mut proposal_apply_status_by_request = proposal_apply_status_by_request;
                                    let mut proposal_items_by_request = proposal_items_by_request;
                                    let mut selected_proposal_indexes_by_request = selected_proposal_indexes_by_request;
                                    let mut active_proposal_request_id = active_proposal_request_id;
                                    let mut links = links;
                                    spawn_local(async move {
                                        match apply_link_proposals(ApplyLinkProposalsRequest { proposals: chosen }).await {
                                            Ok(resp) => {
                                                let mut status_map = proposal_apply_status_by_request.read().clone();
                                                if remaining.is_empty() {
                                                    status_map.remove(&req_id);
                                                } else {
                                                    status_map.insert(req_id, format!(
                                                        "Applied: +{} ~{} -{} (total links: {})",
                                                        resp.added, resp.updated, resp.deleted, resp.total_links
                                                    ));
                                                }
                                                proposal_apply_status_by_request.set(status_map);

                                                let mut items_map = proposal_items_by_request.read().clone();
                                                if remaining.is_empty() {
                                                    items_map.remove(&req_id);
                                                } else {
                                                    items_map.insert(req_id, remaining.clone());
                                                }
                                                proposal_items_by_request.set(items_map.clone());

                                                let mut selected_map =
                                                    selected_proposal_indexes_by_request.read().clone();
                                                if remaining.is_empty() {
                                                    selected_map.remove(&req_id);
                                                } else {
                                                    let mut set = BTreeSet::new();
                                                    for i in 0..remaining.len() {
                                                        set.insert(i);
                                                    }
                                                    selected_map.insert(req_id, set);
                                                }
                                                selected_proposal_indexes_by_request.set(selected_map);

                                                if remaining.is_empty() {
                                                    let mut request_ids: Vec<u64> = items_map
                                                        .iter()
                                                        .filter_map(|(rid, ps)| if ps.is_empty() { None } else { Some(*rid) })
                                                        .collect();
                                                    request_ids.sort_unstable();
                                                    request_ids.reverse();
                                                    active_proposal_request_id.set(request_ids.first().copied());
                                                }

                                                let _ = save_proposal_set(SaveProposalSetRequest {
                                                    request_id: req_id,
                                                    proposals: remaining,
                                                })
                                                .await;

                                                if let Ok(all) = load_links().await {
                                                    links.set(all.links);
                                                }
                                            }
                                            Err(err) => {
                                                let mut status_map = proposal_apply_status_by_request.read().clone();
                                                status_map.insert(req_id, format!("Apply failed: {err}"));
                                                proposal_apply_status_by_request.set(status_map);
                                            }
                                        }
                                    });
                                },
                                "Apply Selected"
                            }
                        }
                        if !popup_apply_status.is_empty() {
                            p { class: "proposal-apply-status", "{popup_apply_status}" }
                        }
                        div { class: "proposal-list",
                            for (idx, proposal) in popup_proposals.iter().enumerate() {
                                div { class: "proposal-row",
                                    input {
                                        r#type: "checkbox",
                                        checked: popup_selected_indexes.contains(&idx),
                                        onclick: {
                                            let idx = idx;
                                            move |_| {
                                                if let Some(req_id) = *active_proposal_request_id.read() {
                                                    let mut map = selected_proposal_indexes_by_request.read().clone();
                                                    let mut set = map.get(&req_id).cloned().unwrap_or_default();
                                                    if set.contains(&idx) {
                                                        set.remove(&idx);
                                                    } else {
                                                        set.insert(idx);
                                                    }
                                                    map.insert(req_id, set);
                                                    selected_proposal_indexes_by_request.set(map);
                                                }
                                            }
                                        }
                                    }
                                    div { class: "proposal-body",
                                        p { class: "proposal-title", "{proposal_title(proposal)}" }
                                        p { class: "proposal-summary", "{proposal.rationale}" }
                                    }
                                }
                            }
                        }
                    }
                }
            }
            div { id: "workspace", class: "workspace",
                div { class: "panel panel-pdf",
                    h3 { "Paper & Documentation" }
                    div { class: "tab-bar",
                        button {
                            class: if *left_panel_tab.read() == "paper" { "tab-btn active" } else { "tab-btn" },
                            onclick: move |_| left_panel_tab.set("paper".to_string()),
                            "Paper"
                        }
                        button {
                            class: if *left_panel_tab.read() == "docs" { "tab-btn active" } else { "tab-btn" },
                            onclick: move |_| left_panel_tab.set("docs".to_string()),
                            "Documentation"
                        }
                    }
                    div {
                        id: "pdf-root",
                        class: if *left_panel_tab.read() == "paper" { "" } else { "hidden-pane" }
                    }
                    div {
                        class: if *left_panel_tab.read() == "docs" { "doc-layout" } else { "doc-layout hidden-pane" },
                        div { class: "file-tree",
                            for doc in documentation_files.read().iter() {
                                button {
                                    class: if *selected_doc_file.read() == *doc { "file-entry active" } else { "file-entry" },
                                    style: "padding-left: 12px;",
                                    onclick: {
                                        let doc_path = doc.clone();
                                        move |_| {
                                            let mut documentation_content = documentation_content;
                                            let mut selected_doc_file = selected_doc_file;
                                            let mut status = status;
                                            selected_doc_file.set(doc_path.clone());
                                            documentation_content.set(format!("Loading {doc_path}..."));
                                            status.set(format!("Loading documentation file {}", short_path_label(&doc_path)));
                                            let path_for_task = doc_path.clone();
                                            spawn_local(async move {
                                                match load_documentation_file(path_for_task.clone()).await {
                                                    Ok(resp) => {
                                                        let len = resp.content.len();
                                                        documentation_content.set(resp.content);
                                                        let next = doc_render_epoch.peek().wrapping_add(1);
                                                        doc_render_epoch.set(next);
                                                        status.set(format!("Loaded documentation {} ({} bytes)", short_path_label(&path_for_task), len));
                                                    }
                                                    Err(err) => {
                                                        documentation_content.set(format!("Failed to load documentation file '{}': {err}", path_for_task));
                                                        status.set(format!("Documentation load failed for {}: {err}", short_path_label(&path_for_task)));
                                                    }
                                                }
                                            });
                                        }
                                    },
                                    "{short_path_label(doc)}"
                                }
                            }
                        }
                        pre {
                            class: "doc-view",
                            id: "doc-view-pre",
                            onclick: move |_| {
                                let file = selected_doc_file.read().clone();
                                if file.is_empty() { return; }
                                match js_get_doc_click_context("doc-view-pre".to_string()) {
                                    Ok(val) => {
                                        let ctx: DocClickContext = match serde_wasm_bindgen::from_value(val) {
                                            Ok(v) => v,
                                            Err(_) => return,
                                        };
                                        if ctx.display_text.trim().is_empty() { return; }
                                        let display_label = short_path_label(&file);
                                        let origin_ref = format!("File: {}", file);
                                        let selection_coords = SelectionLineColumns {
                                            line_start: ctx.line_start,
                                            col_start: ctx.col_start,
                                            line_end: ctx.line_end,
                                            col_end: ctx.col_end,
                                            char_start: 0,
                                            char_end: 0,
                                        };
                                        let instruction = build_selection_instruction(
                                            "link_discovery",
                                            "Doc",
                                            &origin_ref,
                                            Some(&selection_coords),
                                            &ctx.display_text,
                                        );
                                        selected_sentence.set(ctx.display_text.clone());
                                        selection_instruction.set(instruction);
                                        sentence_popup_page.set(0);
                                        sentence_popup_line_start.set(ctx.line_start);
                                        sentence_popup_col_start.set(ctx.col_start);
                                        sentence_popup_line_end.set(ctx.line_end);
                                        sentence_popup_col_end.set(ctx.col_end);
                                        sentence_popup_origin_kind.set("Doc".to_string());
                                        sentence_popup_origin_rel_path.set(file.clone());
                                        popup_action.set("discover".to_string());
                                        custom_instruction.set(String::new());
                                        sentence_popup_open.set(true);
                                        status.set(format!(
                                            "Selected doc paragraph from {}. Choose an action in the popup.",
                                            display_label
                                        ));
                                    }
                                    Err(_) => {}
                                }
                            },
                            "{documentation_content.read()}"
                        }
                    }
                }
                div { class: "panel panel-code",
                    h3 { "Repository Files" }
                    p { "{code_root_label}" }
                    div { class: "code-layout",
                        div { class: "file-tree",
                            for entry in build_code_tree_entries(&code_tree.read().clone(), &collapsed_dirs.read()) {
                                if entry.is_dir {
                                    button {
                                        class: "dir-entry",
                                        style: format!("padding-left: {}px;", entry.depth * 14),
                                        onclick: {
                                            let dir = entry.dir_path.clone().unwrap_or_default();
                                            move |_| {
                                                let mut collapsed_dirs = collapsed_dirs;
                                                let mut current = collapsed_dirs.read().clone();
                                                if current.contains(&dir) {
                                                    current.remove(&dir);
                                                } else {
                                                    current.insert(dir.clone());
                                                }
                                                collapsed_dirs.set(current);
                                            }
                                        },
                                        if collapsed_dirs
                                            .read()
                                            .contains(&entry.dir_path.clone().unwrap_or_default())
                                        {
                                            "▸ {entry.label}"
                                        } else {
                                            "▾ {entry.label}"
                                        }
                                    }
                                } else {
                                    button {
                                        class: if *selected_code_file.read() == entry.rel_path.clone().unwrap_or_default() { "file-entry active" } else { "file-entry" },
                                        style: format!("padding-left: {}px;", entry.depth * 14 + 8),
                                        "data-rel-path": entry.rel_path.clone().unwrap_or_default(),
                                        "data-link-ids": {
                                            let rel = entry.rel_path.clone().unwrap_or_default();
                                            let ids = file_link_map.get(&rel).cloned().unwrap_or_default();
                                            serde_json::to_string(&ids).unwrap_or_default()
                                        },
                                        onclick: {
                                            let file = entry.rel_path.clone().unwrap_or_default();
                                            move |_| {
                                                let mut source_code = source_code;
                                                let mut selected_code_file = selected_code_file;
                                                let mut status = status;
                                                selected_code_file.set(file.clone());
                                                source_code.set(format!("Loading {file}..."));
                                                status.set(format!("Loading file {file}"));
                                                let file_for_task = file.clone();
                                                spawn_local(async move {
                                                    match load_code_file(file_for_task.clone()).await {
                                                        Ok(resp) => {
                                                            let len = resp.content.len();
                                                            source_code.set(resp.content);
                                                            status.set(format!("Loaded file {} ({} bytes)", file_for_task, len));
                                                        }
                                                        Err(err) => {
                                                            source_code.set(format!("Failed to load file '{}': {err}", file_for_task));
                                                            status.set(format!("File load failed for {}: {err}", file_for_task));
                                                        }
                                                    }
                                                });
                                            }
                                        },
                                        "{entry.label}"
                                        if let Some(ids) = file_link_map.get(&entry.rel_path.clone().unwrap_or_default()) {
                                            span { class: "link-dots",
                                                for lid in ids.iter().take(5) {
                                                    span {
                                                        class: "link-dot",
                                                        style: format!("background:{}", link_color(*lid)),
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        pre { class: "code-view", id: "code-view",
                            code {
                                id: "source-code-block",
                            }
                        }
                    }
                }
                div { class: "panel panel-prompt",
                    div { class: "agent-chat",
                        div { class: "agent-header",
                            div { class: "agent-title",
                                h3 { "Agent Chat" }
                                p { "Live agent events, tool calls, and model output." }
                            }
                            div { class: "agent-status",
                                if let Some(req_id) = active_req {
                                    span { class: "agent-badge", "Request #{req_id}" }
                                    span { class: if is_done { "agent-badge badge-done" } else { "agent-badge badge-running" },
                                        if is_done { "done" } else { "running" }
                                    }
                                    if !agent_status_text.is_empty() {
                                        span { class: "agent-status-text", "{agent_status_text}" }
                                    }
                                } else {
                                    span { class: "agent-status-text", "No active request" }
                                }
                            }
                        }
                        div { class: "agent-toolbar",
                            div { class: "agent-filters",
                                button {
                                    class: if *chat_filter.read() == "all" { "agent-chip active" } else { "agent-chip" },
                                    onclick: {
                                        let mut chat_filter = chat_filter;
                                        move |_| chat_filter.set("all".to_string())
                                    },
                                    "All"
                                }
                                button {
                                    class: if *chat_filter.read() == "assistant" { "agent-chip active" } else { "agent-chip" },
                                    onclick: {
                                        let mut chat_filter = chat_filter;
                                        move |_| chat_filter.set("assistant".to_string())
                                    },
                                    "Assistant"
                                }
                                button {
                                    class: if *chat_filter.read() == "tool" { "agent-chip active" } else { "agent-chip" },
                                    onclick: {
                                        let mut chat_filter = chat_filter;
                                        move |_| chat_filter.set("tool".to_string())
                                    },
                                    "Tool"
                                }
                                button {
                                    class: if *chat_filter.read() == "system" { "agent-chip active" } else { "agent-chip" },
                                    onclick: {
                                        let mut chat_filter = chat_filter;
                                        move |_| chat_filter.set("system".to_string())
                                    },
                                    "System"
                                }
                                button {
                                    class: if *chat_filter.read() == "network" { "agent-chip active" } else { "agent-chip" },
                                    onclick: {
                                        let mut chat_filter = chat_filter;
                                        move |_| chat_filter.set("network".to_string())
                                    },
                                    "Network"
                                }
                                button {
                                    class: if *chat_filter.read() == "error" { "agent-chip active" } else { "agent-chip" },
                                    onclick: {
                                        let mut chat_filter = chat_filter;
                                        move |_| chat_filter.set("error".to_string())
                                    },
                                    "Errors"
                                }
                            }
                            if let Some(req) = active_req_snapshot.clone() {
                                div { class: "agent-actions",
                                    button {
                                        class: "agent-btn",
                                        onclick: {
                                            let mut agent_detail_title = agent_detail_title;
                                            let mut agent_detail_content = agent_detail_content;
                                            let content = req.system_prompt.clone();
                                            move |_| {
                                                agent_detail_title.set("System prompt".to_string());
                                                agent_detail_content.set(content.clone());
                                            }
                                        },
                                        "System prompt"
                                    }
                                    button {
                                        class: "agent-btn",
                                        onclick: {
                                            let mut agent_detail_title = agent_detail_title;
                                            let mut agent_detail_content = agent_detail_content;
                                            let content = req.instruction.clone();
                                            move |_| {
                                                agent_detail_title.set("Instruction".to_string());
                                                agent_detail_content.set(content.clone());
                                            }
                                        },
                                        "Instruction"
                                    }
                                    button {
                                        class: "agent-btn",
                                        onclick: {
                                            let mut agent_detail_title = agent_detail_title;
                                            let mut agent_detail_content = agent_detail_content;
                                            let content = req.response.clone();
                                            move |_| {
                                                agent_detail_title.set("Model response".to_string());
                                                agent_detail_content.set(content.clone());
                                            }
                                        },
                                        "Model response"
                                    }
                                    button {
                                        class: "agent-btn",
                                        onclick: {
                                            let mut agent_detail_title = agent_detail_title;
                                            let mut agent_detail_content = agent_detail_content;
                                            let req_snapshot = req.clone();
                                            move |_| {
                                                let payload = AgentNetworkRequestPayload {
                                                    request_id: req_snapshot.id,
                                                    task_type: req_snapshot.task_type.clone(),
                                                    model: req_snapshot.model.clone(),
                                                    system_prompt: req_snapshot.system_prompt.clone(),
                                                    instruction: req_snapshot.instruction.clone(),
                                                    selected_text: req_snapshot.selection_text.clone(),
                                                    line_start: req_snapshot.line_start,
                                                    col_start: req_snapshot.col_start,
                                                    line_end: req_snapshot.line_end,
                                                    col_end: req_snapshot.col_end,
                                                };
                                                let content = serde_json::to_string_pretty(&payload)
                                                    .unwrap_or_else(|_| "{}".to_string());
                                                agent_detail_title.set("Network request".to_string());
                                                agent_detail_content.set(content);
                                            }
                                        },
                                        "Network request"
                                    }
                                    button {
                                        class: "agent-btn ghost",
                                        onclick: {
                                            let mut agent_detail_title = agent_detail_title;
                                            let mut agent_detail_content = agent_detail_content;
                                            move |_| {
                                                agent_detail_title.set(String::new());
                                                agent_detail_content.set(String::new());
                                            }
                                        },
                                        "Clear"
                                    }
                                }
                            }
                        }
                        div { class: "agent-content",
                            div { class: "agent-list",
                                if filtered_chat_items.is_empty() {
                                    div { class: "agent-empty",
                                        p { "No events to display for this filter." }
                                    }
                                }
                                for item in filtered_chat_items.iter() {
                                    if item.role == "separator" {
                                        div { class: "agent-separator",
                                            span { "{item.title}" }
                                        }
                                    } else if item.role == "tool-call"
                        || item.role == "tool-result"
                        || item.role == "network"
                    {
                                        div {
                                            class: format!("tool-row tool-row-{}", item.role),
                                            onclick: {
                                                let mut agent_detail_title = agent_detail_title;
                                                let mut agent_detail_content = agent_detail_content;
                                                let title = item.title.clone();
                                                let raw = item.raw.clone();
                                                let payload = item.payload.clone();
                                                move |_| {
                                                    let content = match payload.clone() {
                                                        Some(p) if !p.is_empty() => {
                                                            format!("{raw}\n\npayload:\n{p}")
                                                        }
                                                        _ => raw.clone(),
                                                    };
                                                    agent_detail_title.set(title.clone());
                                                    agent_detail_content.set(content);
                                                }
                                            },
                                            if item.role == "tool-call" {
                                                span { class: "tool-name", "{item.title}" }
                                                if !item.summary.is_empty() {
                                                    span { class: "tool-cmd", "{item.summary}" }
                                                }
                                            } else if item.role == "tool-result" {
                                                span {
                                                    class: if item.title.starts_with('✓') {
                                                        "tool-status tool-ok"
                                                    } else {
                                                        "tool-status tool-err"
                                                    },
                                                    "{item.title}"
                                                }
                                                if !item.summary.is_empty() {
                                                    span { class: "tool-output", "{item.summary}" }
                                                }
                                            } else {
                                                span { class: "network-arrow", "{item.title}" }
                                                if !item.summary.is_empty() {
                                                    span { class: "tool-output", "{item.summary}" }
                                                }
                                            }
                                        }
                                    } else {
                                        div { class: format!("agent-card agent-card-{}", item.role),
                                            div { class: "agent-card-header",
                                                span { class: "agent-role", "{item.role}" }
                                                span { class: "agent-card-title", "{item.title}" }
                                                if !item.summary.is_empty() {
                                                    span { class: "agent-card-summary", "{item.summary}" }
                                                }
                                            }
                                            div { class: "agent-card-actions",
                                                button {
                                                    class: "agent-btn",
                                                    onclick: {
                                                        let mut agent_detail_title = agent_detail_title;
                                                        let mut agent_detail_content = agent_detail_content;
                                                        let title = item.title.clone();
                                                        let raw = item.raw.clone();
                                                        let payload = item.payload.clone();
                                                        move |_| {
                                                            let content = if let Some(payload) = payload.clone() {
                                                                format!("Raw:\n{}\n\nPayload:\n{}", raw, payload)
                                                            } else {
                                                                raw.clone()
                                                            };
                                                            agent_detail_title.set(title.clone());
                                                            agent_detail_content.set(content);
                                                        }
                                                    },
                                                    "Inspect"
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                            div { class: "agent-detail",
                                if detail_content.is_empty() {
                                    div { class: "agent-empty",
                                        h4 { "Detail drawer" }
                                        p { "Select an event or quick action to inspect payloads." }
                                    }
                                } else {
                                    div { class: "agent-detail-header",
                                        span { class: "agent-detail-title", "{detail_title}" }
                                    }
                                    pre { class: "agent-detail-body", "{detail_content}" }
                                }
                            }
                        }
                    }
                }
                div {
                    class: "spline-overlay",
                    id: "spline-overlay",
                    dangerous_inner_html: "{svg_content}",
                }
                div { id: "link-tooltip", class: "link-tooltip" }
            }
        }
    }
}

fn model_for_task(_task_type: &str) -> String {
    "google/gemini-3-flash-preview".to_string()
}

fn build_ws_url(session_id: &str) -> String {
    let window = web_sys::window().expect("window must be available");
    let location = window.location();
    let protocol = location.protocol().unwrap_or_else(|_| "http:".to_string());
    let host = location.host().unwrap_or_else(|_| "localhost".to_string());
    let ws_protocol = if protocol == "https:" { "wss" } else { "ws" };
    format!("{ws_protocol}://{host}/ws/agent/{session_id}")
}

fn proposal_title(proposal: &LinkProposal) -> String {
    match proposal.link_id {
        Some(id) => format!("{} #{}", proposal.action, id),
        None => proposal.action.clone(),
    }
}
