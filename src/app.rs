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
use crate::code_tree::{all_dir_paths_from_files, build_code_tree_entries};
use crate::js_bridge::{
    js_create_pdf_object_url, js_get_results_payload, js_get_selection_line_columns,
    js_render_highlighted_code, js_render_pdf, js_resolve_agent_selection_to_highlights,
    js_set_agent_highlighted_token_indexes, js_set_debug_mode, js_set_highlighted_token_indexes,
};
use crate::server::{
    load_code_file, load_documentation_file, load_links_workspace, load_paper_bytes_for_path,
    start_agent_task, write_results_files,
};
use crate::styles::APP_CSS;
use crate::text::{
    build_selection_instruction, group_tokens_into_sentences, sentence_text_from_range,
    token_signature,
};
use crate::types::{
    AgentChatItem, AgentEventsResponse, AgentHighlightSpan, AgentLogEntry, AgentRequest,
    AgentRequestStatus, AgentServerRequest, ClickPayload, LinkDiscoveryOutput,
    PageSentenceModel, SelectionLineColumns, SentenceExtractionOutput,
};
use crate::util::{js_error_message, language_for_path, now_ms, short_path_label};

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
    let status = use_signal(|| "Load a paper and click text to discover links.".to_string());
    let selected_sentence = use_signal(String::new);
    let selection_instruction = use_signal(String::new);
    let mut selected_task = use_signal(|| "link_discovery".to_string());
    let agent_requests = use_signal(Vec::<AgentRequest>::new);
    let next_agent_request_id = use_signal(|| 1_u64);
    let agent_log = use_signal(Vec::<AgentLogEntry>::new);
    let next_log_id = use_signal(|| 1_u64);
    let mut agent_session_id = use_signal(String::new);
    let mut agent_chat_items = use_signal(Vec::<AgentChatItem>::new);
    let mut next_chat_id = use_signal(|| 1_u64);
    let mut agent_events_index = use_signal(|| 0usize);
    let mut agent_done = use_signal(|| false);
    let mut active_request_id = use_signal(|| None::<u64>);
    let agent_status = use_signal(String::new);
    let agent_detail_title = use_signal(String::new);
    let agent_detail_content = use_signal(String::new);
    let chat_filter = use_signal(|| "all".to_string());
    let pending_tasks = use_signal(Vec::<QueuedAgentTask>::new);
    let last_rendered_pdf_url = use_signal(String::new);
    let active_pdf_render_job = use_signal(|| 0_u64);
    let results_status = use_signal(String::new);
    let on_click_callback = use_signal(|| None::<Closure<dyn FnMut(wasm_bindgen::JsValue)>>);
    let websocket_handle = use_signal(|| None::<WebSocket>);

    {
        let source_code = source_code;
        let selected_code_file = selected_code_file;
        let mut status = status;
        use_effect(move || {
            let current_code = source_code.read().clone();
            let language = language_for_path(&selected_code_file.read()).to_string();

            spawn_local(async move {
                if let Err(err) = js_render_highlighted_code(
                    "source-code-block".to_string(),
                    current_code,
                    language,
                )
                .await
                {
                    let msg = js_error_message(&err);
                    status.set(format!("renderHighlightedCode failed: {msg}"));
                    web_sys::console::error_2(&"renderHighlightedCode failed".into(), &err);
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
                        collapsed_dirs.set(all_dir_paths_from_files(&cfg.code_files));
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
    let start_task_for_click = start_task.clone();

    {
        let agent_session_id = agent_session_id;
        let mut agent_events_index = agent_events_index;
        let mut agent_chat_items = agent_chat_items;
        let mut next_chat_id = next_chat_id;
        let mut agent_done = agent_done;
        let mut agent_requests = agent_requests;
        let active_request_id = active_request_id;
        let mut agent_status = agent_status;
        let mut websocket_handle = websocket_handle;
        let mut pending_tasks = pending_tasks;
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
                                        resolved_spans =
                                            js_resolve_agent_selection_to_highlights(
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
                                        serde_json::from_str::<LinkDiscoveryOutput>(output_text)
                                    {
                                        links_count = out.links.len();
                                        resolved_spans =
                                            js_resolve_agent_selection_to_highlights(
                                                out.sentence.line_start,
                                                out.sentence.col_start,
                                                out.sentence.line_end,
                                                out.sentence.col_end,
                                                out.sentence.display_sentence.clone(),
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
        let selected_task = selected_task;
        let mut agent_requests = agent_requests;
        let mut next_agent_request_id = next_agent_request_id;
        let mut agent_log = agent_log;
        let mut next_log_id = next_log_id;
        let mut agent_session_id = agent_session_id;
        let mut agent_chat_items = agent_chat_items;
        let mut next_chat_id = next_chat_id;
        let mut agent_events_index = agent_events_index;
        let mut agent_done = agent_done;
        let mut active_request_id = active_request_id;
        let mut agent_status = agent_status;
        let mut pending_tasks = pending_tasks;
        let start_task = start_task_for_click.clone();
        let start_task = start_task.clone();

        Rc::new(RefCell::new(move || {
            let start_task = start_task.clone();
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
                    let token_indexes: Vec<usize> = (sentence.start..sentence.end).collect();
                    let js_token_indexes = serde_wasm_bindgen::to_value(&token_indexes)
                        .unwrap_or(wasm_bindgen::JsValue::NULL);
                    js_set_highlighted_token_indexes(payload.page, js_token_indexes);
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
                    let req_task = selected_task.read().clone();
                    let instruction =
                        build_selection_instruction(&req_task, selection_coords.as_ref(), &sentence_text);
                    selection_instruction.set(instruction.clone());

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
                    };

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
                    status.set(format!(
                        "Highlighted sentence {} on page {}",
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

    let chat_items = agent_chat_items.read().clone();
    let filter_value = chat_filter.read().clone();
    let filtered_chat_items: Vec<AgentChatItem> = chat_items
        .iter()
        .filter(|item| {
            let role = item.role.as_str();
            role == "separator"
                || filter_value == "all"
                || role == filter_value
                || (filter_value == "tool"
                    && (role == "tool-call" || role == "tool-result"))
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
                        let results_status = results_status;
                        let mut status = status;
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
                                            Err(err) => documentation_content.set(format!("Failed to load documentation '{}': {err}", first_doc)),
                                        }
                                    } else {
                                        selected_doc_file.set(String::new());
                                        documentation_content.set("No documentation files found under configured documentation.paths.".to_string());
                                    }
                                    collapsed_dirs.set(all_dir_paths_from_files(&cfg.code_files));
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
            div { class: "workspace",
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
                        pre { class: "doc-view", "{documentation_content.read()}" }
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
                                    }
                                }
                            }
                        }
                        pre { class: "code-view",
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
