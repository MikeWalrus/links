use crate::provider::{ModelRequest, ModelRouter, ModelRouterError, ToolCall};
use crate::task::{TaskDefinition, TaskInput};
use crate::tools::shell::{
    build_shell_call_commands, build_shell_call_output, build_shell_tool_output,
    parse_shell_call_args, parse_shell_tool_args, truncate_shell_output, LandlockMode,
    ShellCommand, ShellError, ShellOutput, ShellTool,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::fmt::{Display, Formatter};
use std::path::PathBuf;

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "snake_case")]
enum MessageRole {
    System,
    User,
}

#[derive(Clone, Debug, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum MessageContent {
    InputText { text: String },
}

#[derive(Clone, Debug, Serialize)]
struct MessageItem {
    #[serde(rename = "type")]
    item_type: &'static str,
    role: MessageRole,
    content: Vec<MessageContent>,
}

#[derive(Clone, Debug, Serialize)]
struct FunctionCallOutputItem {
    #[serde(rename = "type")]
    item_type: &'static str,
    id: String,
    call_id: String,
    output: String,
}

#[derive(Clone, Debug, Serialize)]
struct ToolErrorPayload {
    #[serde(rename = "type")]
    item_type: &'static str,
    call_id: String,
    error: String,
}

fn to_json_value<T: Serialize>(value: T) -> Value {
    serde_json::to_value(value).unwrap_or_else(|_| Value::Null)
}

fn to_json_text<T: Serialize>(value: T) -> String {
    serde_json::to_string_pretty(&value).unwrap_or_else(|_| "{}".to_string())
}

fn message_item(role: MessageRole, content: MessageContent) -> Value {
    to_json_value(MessageItem {
        item_type: "message",
        role,
        content: vec![content],
    })
}

const RETRYABLE_VALIDATION_PREFIX: &str = "retryable_validation: ";
const MAX_CONTEXT_WINDOW_TOKENS: usize = 200_000;
const RESERVED_OUTPUT_TOKENS: usize = 20_000;
const SAFETY_MARGIN_TOKENS: usize = 5_000;
const CONTEXT_INPUT_BUDGET_TOKENS: usize =
    MAX_CONTEXT_WINDOW_TOKENS - RESERVED_OUTPUT_TOKENS - SAFETY_MARGIN_TOKENS;
const COMPACT_TARGET_TOKENS: usize = 130_000;

#[derive(Clone, Debug)]
pub struct AgentContext {
    max_chars: usize,
    items: Vec<Value>,
    total_chars: usize,
    chars_per_token_estimate: f64,
    last_usage_input_tokens: Option<usize>,
    last_usage_cached_tokens: Option<usize>,
}

impl AgentContext {
    pub fn new(max_chars: usize) -> Self {
        Self {
            max_chars,
            items: Vec::new(),
            total_chars: 0,
            chars_per_token_estimate: 4.0,
            last_usage_input_tokens: None,
            last_usage_cached_tokens: None,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn items(&self) -> Vec<Value> {
        self.items.clone()
    }

    pub fn replace_items(&mut self, items: Vec<Value>) {
        self.items = items;
        self.total_chars = self.items.iter().map(item_char_len).sum::<usize>();
        self.trim_to_budget();
    }

    pub fn estimated_input_tokens(&self) -> usize {
        ((self.total_chars as f64) / self.chars_per_token_estimate).ceil() as usize
    }

    fn item_count(&self) -> usize {
        self.items.len()
    }

    fn chars_per_token(&self) -> f64 {
        self.chars_per_token_estimate
    }

    fn observe_usage(&mut self, request_input_chars: usize, usage: &ResponseUsage) {
        if let Some(input_tokens) = usage.input_tokens {
            self.last_usage_input_tokens = Some(input_tokens);
            if input_tokens > 0 && request_input_chars > 0 {
                let observed = (request_input_chars as f64) / (input_tokens as f64);
                let observed = observed.clamp(1.5, 8.0);
                self.chars_per_token_estimate =
                    (self.chars_per_token_estimate * 0.7) + (observed * 0.3);
            }
        }
        if let Some(cached) = usage.cached_tokens {
            self.last_usage_cached_tokens = Some(cached);
        }
    }

    fn maybe_compact(&mut self) -> Option<ContextCompaction> {
        let estimated = self.estimated_input_tokens();
        let usage_trigger = self.last_usage_input_tokens.unwrap_or(0);
        if usage_trigger < CONTEXT_INPUT_BUDGET_TOKENS && estimated < CONTEXT_INPUT_BUDGET_TOKENS {
            return None;
        }

        let before_items = self.items.len();
        let before_est_tokens = estimated;
        let mut removed_count = 0usize;

        let pinned_prefix = if self
            .items
            .first()
            .map(is_system_message_item)
            .unwrap_or(false)
        {
            1usize
        } else {
            0usize
        };

        while self.estimated_input_tokens() > COMPACT_TARGET_TOKENS
            && self.items.len() > pinned_prefix + 1
        {
            let removed = self.items.remove(pinned_prefix);
            self.total_chars = self.total_chars.saturating_sub(item_char_len(&removed));
            removed_count = removed_count.saturating_add(1);
        }

        let cleaned = remove_orphan_tool_items(std::mem::take(&mut self.items));
        self.total_chars = cleaned.iter().map(item_char_len).sum::<usize>();
        self.items = cleaned;

        let after_items = self.items.len();
        let after_est_tokens = self.estimated_input_tokens();
        Some(ContextCompaction {
            before_items,
            after_items,
            dropped_items: before_items.saturating_sub(after_items).max(removed_count),
            before_estimated_tokens: before_est_tokens,
            after_estimated_tokens: after_est_tokens,
            trigger_input_tokens: self.last_usage_input_tokens,
            cached_input_tokens: self.last_usage_cached_tokens,
            reason: format!(
                "compacted to preserve input budget (window={}, reserved_output={}, margin={})",
                MAX_CONTEXT_WINDOW_TOKENS, RESERVED_OUTPUT_TOKENS, SAFETY_MARGIN_TOKENS
            ),
        })
    }

    pub fn to_json(&self) -> Value {
        serde_json::json!({ "items": self.items })
    }

    pub fn from_json(v: &Value) -> Self {
        let items: Vec<Value> = v["items"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        let total_chars = items.iter().map(item_char_len).sum();
        Self {
            max_chars: 0,
            items,
            total_chars,
            chars_per_token_estimate: 4.0,
            last_usage_input_tokens: None,
            last_usage_cached_tokens: None,
        }
    }

    fn trim_to_budget(&mut self) {
        if self.max_chars == 0 {
            return;
        }
        let pinned_prefix = if self
            .items
            .first()
            .map(is_system_message_item)
            .unwrap_or(false)
        {
            1usize
        } else {
            0usize
        };
        while self.total_chars > self.max_chars && self.items.len() > pinned_prefix {
            if let Some(item) = self.items.get(pinned_prefix) {
                self.total_chars = self.total_chars.saturating_sub(item_char_len(item));
            }
            self.items.remove(pinned_prefix);
        }
    }
}

fn item_char_len(item: &Value) -> usize {
    serde_json::to_string(item).map(|s| s.len()).unwrap_or(0)
}

fn dedupe_items_by_id(items: Vec<Value>) -> Vec<Value> {
    let mut seen = HashSet::new();
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        if let Some(id) = item.get("id").and_then(|v| v.as_str()) {
            if seen.insert(id.to_string()) {
                out.push(item);
            }
        } else {
            out.push(item);
        }
    }
    out
}

fn is_system_message_item(item: &Value) -> bool {
    item.get("type").and_then(|v| v.as_str()) == Some("message")
        && item.get("role").and_then(|v| v.as_str()) == Some("system")
}

fn ensure_system_prompt_first(context: &mut AgentContext, system_prompt: &str) {
    if system_prompt.trim().is_empty() {
        return;
    }
    let system_item = message_item(
        MessageRole::System,
        MessageContent::InputText {
            text: system_prompt.to_string(),
        },
    );
    let mut items = context.items();
    if items.is_empty() {
        items.push(system_item);
    } else if is_system_message_item(&items[0]) {
        items[0] = system_item;
    } else {
        items.insert(0, system_item);
    }
    context.replace_items(items);
}

fn item_type(item: &Value) -> Option<&str> {
    item.get("type").and_then(|v| v.as_str())
}

fn item_call_id(item: &Value) -> Option<&str> {
    item.get("call_id").and_then(|v| v.as_str())
}

fn remove_orphan_tool_items(items: Vec<Value>) -> Vec<Value> {
    let mut fn_calls = HashSet::new();
    let mut fn_outputs = HashSet::new();
    for item in &items {
        match item_type(item) {
            Some("function_call") => {
                if let Some(call_id) = item_call_id(item) {
                    fn_calls.insert(call_id.to_string());
                }
            }
            Some("function_call_output") => {
                if let Some(call_id) = item_call_id(item) {
                    fn_outputs.insert(call_id.to_string());
                }
            }
            _ => {}
        }
    }

    let keep_ids: HashSet<String> = fn_calls.intersection(&fn_outputs).cloned().collect();
    items
        .into_iter()
        .filter(|item| match item_type(item) {
            Some("function_call") | Some("function_call_output") => item_call_id(item)
                .map(|id| keep_ids.contains(id))
                .unwrap_or(false),
            _ => true,
        })
        .collect()
}

#[derive(Clone, Debug, Default)]
struct ResponseUsage {
    input_tokens: Option<usize>,
    cached_tokens: Option<usize>,
}

fn parse_response_usage(raw: &Value) -> ResponseUsage {
    let usage = raw.get("usage");
    let input_tokens = usage
        .and_then(|u| u.get("input_tokens").or_else(|| u.get("prompt_tokens")))
        .and_then(|v| v.as_u64())
        .map(|v| v as usize);
    let cached_tokens = usage
        .and_then(|u| u.get("input_tokens_details"))
        .and_then(|d| d.get("cached_tokens"))
        .and_then(|v| v.as_u64())
        .map(|v| v as usize);
    ResponseUsage {
        input_tokens,
        cached_tokens,
    }
}

#[derive(Clone, Debug)]
struct ContextCompaction {
    before_items: usize,
    after_items: usize,
    dropped_items: usize,
    before_estimated_tokens: usize,
    after_estimated_tokens: usize,
    trigger_input_tokens: Option<usize>,
    cached_input_tokens: Option<usize>,
    reason: String,
}

fn model_input_chars(items: &[Value]) -> usize {
    items.iter().map(item_char_len).sum()
}

fn estimate_tokens_from_chars(chars: usize, chars_per_token: f64) -> usize {
    ((chars as f64) / chars_per_token).ceil() as usize
}

fn to_u64(value: Option<usize>) -> Option<u64> {
    value.and_then(|v| u64::try_from(v).ok())
}

fn emit_context_compaction<F: FnMut(AgentEvent)>(on_event: &mut F, c: ContextCompaction) {
    on_event(AgentEvent::ContextCompacted {
        before_items: c.before_items as u64,
        after_items: c.after_items as u64,
        dropped_items: c.dropped_items as u64,
        before_estimated_tokens: c.before_estimated_tokens as u64,
        after_estimated_tokens: c.after_estimated_tokens as u64,
        trigger_input_tokens: to_u64(c.trigger_input_tokens),
        cached_input_tokens: to_u64(c.cached_input_tokens),
        reason: c.reason,
    });
}

#[derive(Clone, Debug)]
pub struct AgentRequest<'a, T: TaskDefinition> {
    pub task: &'a T,
    pub input: TaskInput,
    pub shell_commands: Vec<ShellCommand>,
    pub sandbox_paths: Vec<PathBuf>,
    pub landlock_mode: LandlockMode,
}

#[derive(Clone, Debug)]
pub struct AgentResult {
    pub task_type: String,
    pub output: Value,
    pub shell_outputs: Vec<ShellOutput>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum AgentEvent {
    RequestStarted {
        task_type: String,
        model: String,
        system_prompt: String,
        instruction: String,
    },
    ToolCall {
        name: String,
        call_id: String,
        arguments: String,
    },
    ToolResult {
        call_id: String,
        status: i32,
        stdout: String,
        stderr: String,
        payload: String,
    },
    ModelRequest {
        payload: String,
    },
    ModelResponse {
        payload: String,
    },
    ContextCompacted {
        before_items: u64,
        after_items: u64,
        dropped_items: u64,
        before_estimated_tokens: u64,
        after_estimated_tokens: u64,
        trigger_input_tokens: Option<u64>,
        cached_input_tokens: Option<u64>,
        reason: String,
    },
    Response {
        output_text: String,
        payload: Option<String>,
    },
    ModelOutputItem {
        item_type: String,
        content: String,
    },
    Error {
        message: String,
    },
}

#[derive(Debug)]
pub enum AgentError {
    Router(ModelRouterError),
    Shell(ShellError),
    Validation(String),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ToolAction {
    Continue,
    Break,
}

impl Display for AgentError {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Router(e) => write!(f, "{e}"),
            Self::Shell(e) => write!(f, "{e}"),
            Self::Validation(msg) => write!(f, "{msg}"),
        }
    }
}

impl std::error::Error for AgentError {}

pub struct AgentEngine {
    router: ModelRouter,
    shell: ShellTool,
}

impl AgentEngine {
    pub fn new(router: ModelRouter) -> Self {
        Self {
            router,
            shell: ShellTool::new(),
        }
    }

    pub fn run_task<T: TaskDefinition>(
        &self,
        req: AgentRequest<'_, T>,
    ) -> Result<AgentResult, AgentError> {
        let mut context = AgentContext::new(0);
        self.run_task_with_context(&mut context, req)
    }

    pub fn run_task_with_context<T: TaskDefinition>(
        &self,
        context: &mut AgentContext,
        req: AgentRequest<'_, T>,
    ) -> Result<AgentResult, AgentError> {
        self.run_task_with_context_and_events(context, req, |_| {})
    }

    pub fn run_task_with_context_and_events<T: TaskDefinition, F: FnMut(AgentEvent)>(
        &self,
        context: &mut AgentContext,
        req: AgentRequest<'_, T>,
        mut on_event: F,
    ) -> Result<AgentResult, AgentError> {
        let mut shell_outputs = Vec::new();
        for command in &req.shell_commands {
            let out = self
                .shell
                .execute(command.clone(), &req.sandbox_paths, req.landlock_mode)
                .map_err(AgentError::Shell)?;
            shell_outputs.push(truncate_shell_output(out));
        }

        let mut instruction = req.task.instruction(&req.input);
        let system_prompt = req.task.system_prompt();
        if !shell_outputs.is_empty() {
            instruction.push_str("\n\nShell Tool Outputs:\n");
            for (idx, out) in shell_outputs.iter().enumerate() {
                instruction.push_str(&format!(
                    "## command {}\nstatus={}\nstdout:\n{}\nstderr:\n{}\n",
                    idx + 1,
                    out.status,
                    out.stdout,
                    out.stderr
                ));
            }
        }

        on_event(AgentEvent::RequestStarted {
            task_type: req.task.task_type().to_string(),
            model: req.task.model().to_string(),
            system_prompt: system_prompt.clone(),
            instruction: instruction.clone(),
        });
        ensure_system_prompt_first(context, &system_prompt);
        if let Some(compaction) = context.maybe_compact() {
            emit_context_compaction(&mut on_event, compaction);
        }

        let tool_definitions = req.task.tool_definitions();
        let mut current_turn_items = Vec::new();
        if !instruction.trim().is_empty() {
            current_turn_items.push(message_item(
                MessageRole::User,
                MessageContent::InputText { text: instruction },
            ));
        }
        let mut input_items: Vec<Value> = Vec::new();
        let mut final_text: Option<String> = None;
        let mut final_output: Option<Value> = None;
        let mut used_result_tool = false;
        let mut tool_rounds = 0u32;
        let max_tool_rounds = 100u32;
        let mut missing_result_tool_retries = 0u32;
        let max_missing_result_tool_retries = 3u32;
        let mut retryable_validation_failures: HashMap<String, u32> = HashMap::new();

        'tool_loop: while tool_rounds < max_tool_rounds {
            let tool_choice = req
                .task
                .tool_choice(req.task.provider_route())
                .unwrap_or_else(|| serde_json::Value::String("auto".to_string()));

            let mut model_input_items = context.items();
            model_input_items.extend(current_turn_items.clone());
            model_input_items.extend(input_items.clone());
            let model_input_items = dedupe_items_by_id(model_input_items);
            let request_input_chars = model_input_chars(&model_input_items);

            let model_request = ModelRequest {
                model: req.task.model().to_string(),
                system_prompt: String::new(),
                instruction: String::new(),
                input_items: model_input_items,
                tools: tool_definitions.clone(),
                tool_choice: Some(tool_choice),
            };

            let request_payload = self
                .router
                .build_request_payload(req.task.provider_route(), &model_request)
                .map_err(AgentError::Router)?;
            let request_context_tokens =
                estimate_tokens_from_chars(request_input_chars, context.chars_per_token());
            let request_event_payload = serde_json::json!({
                "request": request_payload,
                "context": {
                    "history_items": context.item_count(),
                    "request_input_items": model_request.input_items.len(),
                    "request_input_chars": request_input_chars,
                    "request_estimated_input_tokens": request_context_tokens,
                    "chars_per_token_estimate": context.chars_per_token(),
                    "input_budget_tokens": CONTEXT_INPUT_BUDGET_TOKENS,
                    "max_context_window_tokens": MAX_CONTEXT_WINDOW_TOKENS
                }
            });
            let request_payload_text = serde_json::to_string_pretty(&request_event_payload)
                .unwrap_or_else(|_| request_event_payload.to_string());
            on_event(AgentEvent::ModelRequest {
                payload: request_payload_text,
            });

            let response = self
                .router
                .complete(req.task.provider_route(), model_request)
                .map_err(AgentError::Router)?;
            let usage = parse_response_usage(&response.raw);
            context.observe_usage(request_input_chars, &usage);
            let response_event_payload = serde_json::json!({
                "response": response.raw,
                "usage": {
                    "input_tokens": usage.input_tokens,
                    "cached_tokens": usage.cached_tokens
                },
                "context": {
                    "history_items": context.item_count(),
                    "estimated_input_tokens": context.estimated_input_tokens(),
                    "chars_per_token_estimate": context.chars_per_token(),
                    "input_budget_tokens": CONTEXT_INPUT_BUDGET_TOKENS,
                    "max_context_window_tokens": MAX_CONTEXT_WINDOW_TOKENS,
                    "near_input_budget": usage.input_tokens.map(|t| t >= CONTEXT_INPUT_BUDGET_TOKENS)
                }
            });
            let response_payload_text = serde_json::to_string_pretty(&response_event_payload)
                .unwrap_or_else(|_| response_event_payload.to_string());
            on_event(AgentEvent::ModelResponse {
                payload: response_payload_text.clone(),
            });

            if response.tool_calls.is_empty() {
                if let Some(text) = response.output_text.clone() {
                    on_event(AgentEvent::Response {
                        output_text: text.clone(),
                        payload: Some(response_payload_text.clone()),
                    });
                    final_text = Some(text);
                }

                if let Some(result_tool_name) = req.task.result_tool_name() {
                    missing_result_tool_retries = missing_result_tool_retries.saturating_add(1);
                    let message = format!(
                        "model returned plain text but must call result tool `{result_tool_name}` (retry {missing_result_tool_retries}/{max_missing_result_tool_retries})"
                    );
                    on_event(AgentEvent::Error {
                        message: message.clone(),
                    });

                    if let Some(output_items) = response.raw.get("output").and_then(|v| v.as_array()) {
                        let mut seen_items: HashMap<String, ()> = HashMap::new();
                        for item in input_items.iter() {
                            if let Ok(key) = serde_json::to_string(item) {
                                seen_items.insert(key, ());
                            }
                        }
                        let mut new_items = Vec::new();
                        for item in output_items {
                            if let Ok(key) = serde_json::to_string(item) {
                                if !seen_items.contains_key(&key) {
                                    seen_items.insert(key, ());
                                    new_items.push(item.clone());
                                }
                            }
                        }
                        input_items.extend(new_items);
                    }

                    if missing_result_tool_retries < max_missing_result_tool_retries {
                        input_items.push(message_item(
                            MessageRole::User,
                            MessageContent::InputText {
                                text: format!(
                                    "Do not reply with plain text. Call `{result_tool_name}` now with the final JSON payload."
                                ),
                            },
                        ));
                        tool_rounds = tool_rounds.saturating_add(1);
                        continue;
                    }
                }
                break;
            }

            let mut new_items: Vec<Value> = Vec::new();
            let mut seen_items: HashMap<String, ()> = HashMap::new();
            for item in input_items.iter() {
                if let Ok(key) = serde_json::to_string(item) {
                    seen_items.insert(key, ());
                }
            }
            if let Some(output_items) = response.raw.get("output").and_then(|v| v.as_array()) {
                for item in output_items {
                    if let Ok(key) = serde_json::to_string(item) {
                        if !seen_items.contains_key(&key) {
                            seen_items.insert(key, ());
                            new_items.push(item.clone());
                        }
                    }
                }
            }
            for call in response.tool_calls {
                if let Some(result_tool_name) = req.task.result_tool_name() {
                    if call.name == result_tool_name {
                        match self.handle_result_tool_call(
                            result_tool_name,
                            req.task,
                            &call,
                            &mut on_event,
                            &mut new_items,
                            &mut input_items,
                            &mut final_output,
                            &mut final_text,
                            &mut used_result_tool,
                            &mut retryable_validation_failures,
                        )? {
                            ToolAction::Continue => continue,
                            ToolAction::Break => break 'tool_loop,
                        }
                    }
                }

                on_event(AgentEvent::ToolCall {
                    name: call.name.clone(),
                    call_id: call.call_id.clone(),
                    arguments: call.arguments.clone(),
                });

                if call.name == "shell" {
                    self.handle_shell_tool_call(
                        &req,
                        &call,
                        &mut on_event,
                        &mut new_items,
                        &mut shell_outputs,
                    )?;
                    continue;
                }

                if self.handle_task_function_tool_call(
                    &req,
                    &call,
                    &mut on_event,
                    &mut new_items,
                )? {
                    continue;
                }

                self.handle_unknown_tool_call(&call, &mut on_event);
            }

            input_items.extend(new_items);
            tool_rounds += 1;
        }

        if final_output.is_none() && final_text.is_none() {
            let err_msg = format!(
                "model did not return a final response in {} rounds",
                max_tool_rounds
            );
            on_event(AgentEvent::Error {
                message: err_msg.clone(),
            });
            return Err(AgentError::Validation(err_msg));
        }

        let output = if let Some(output) = final_output.clone() {
            output
        } else if req.task.result_tool_name().is_some() {
            return Err(AgentError::Validation(
                "model did not return a result tool call".to_string(),
            ));
        } else {
            let content_text = final_text.clone().ok_or_else(|| {
                AgentError::Validation("model response missing output text".to_string())
            })?;
            let output: Value = serde_json::from_str(&content_text).map_err(|e| {
                let max_len = 2000usize;
                let mut snippet = content_text.clone();
                if snippet.len() > max_len {
                    snippet.truncate(max_len);
                    snippet.push_str("…");
                }
                AgentError::Validation(format!(
                    "model did not return valid JSON: {e} (raw={snippet})"
                ))
            })?;
            req.task
                .validate_output(&output)
                .map_err(AgentError::Validation)?;
            output
        };

        let mut updated_items = context.items();
        updated_items.extend(current_turn_items);
        updated_items.extend(input_items);
        let updated_items = dedupe_items_by_id(updated_items);
        context.replace_items(updated_items);
        if let Some(compaction) = context.maybe_compact() {
            emit_context_compaction(&mut on_event, compaction);
        }

        Ok(AgentResult {
            task_type: req.task.task_type().to_string(),
            output,
            shell_outputs,
        })
    }

    fn handle_result_tool_call<T: TaskDefinition, F: FnMut(AgentEvent)>(
        &self,
        result_tool_name: &str,
        task: &T,
        call: &ToolCall,
        on_event: &mut F,
        new_items: &mut Vec<Value>,
        input_items: &mut Vec<Value>,
        final_output: &mut Option<Value>,
        final_text: &mut Option<String>,
        used_result_tool: &mut bool,
        retryable_validation_failures: &mut HashMap<String, u32>,
    ) -> Result<ToolAction, AgentError> {
        on_event(AgentEvent::ToolCall {
            name: call.name.clone(),
            call_id: call.call_id.clone(),
            arguments: call.arguments.clone(),
        });

        let output: Value = match serde_json::from_str(&call.arguments) {
            Ok(value) => value,
            Err(e) => {
                let message = format!("invalid {} arguments: {e}", result_tool_name);
                let payload = ToolErrorPayload {
                    item_type: "function_call_output",
                    call_id: call.call_id.clone(),
                    error: message.clone(),
                };
                let payload_text = to_json_text(&payload);
                on_event(AgentEvent::ToolResult {
                    call_id: call.call_id.clone(),
                    status: 1,
                    stdout: String::new(),
                    stderr: format!("invalid {} arguments: {e}", result_tool_name),
                    payload: payload_text.clone(),
                });
                let tool_output_item = FunctionCallOutputItem {
                    item_type: "function_call_output",
                    id: format!(
                        "fco_{}",
                        if call.id.is_empty() {
                            &call.call_id
                        } else {
                            &call.id
                        }
                    ),
                    call_id: call.call_id.clone(),
                    output: to_json_text(&payload),
                };
                new_items.push(to_json_value(tool_output_item));
                input_items.extend(new_items.clone());
                return Ok(ToolAction::Continue);
            }
        };

        if let Err(err) = task.validate_output(&output) {
            if !should_accept_retryable_validation(&err, &output, retryable_validation_failures) {
                let payload = ToolErrorPayload {
                    item_type: "function_call_output",
                    call_id: call.call_id.clone(),
                    error: err.clone(),
                };
                let payload_text = to_json_text(&payload);
                on_event(AgentEvent::ToolResult {
                    call_id: call.call_id.clone(),
                    status: 1,
                    stdout: String::new(),
                    stderr: err,
                    payload: payload_text.clone(),
                });
                let tool_output_item = FunctionCallOutputItem {
                    item_type: "function_call_output",
                    id: format!(
                        "fco_{}",
                        if call.id.is_empty() {
                            &call.call_id
                        } else {
                            &call.id
                        }
                    ),
                    call_id: call.call_id.clone(),
                    output: to_json_text(&payload),
                };
                new_items.push(to_json_value(tool_output_item));
                input_items.extend(new_items.clone());
                return Ok(ToolAction::Continue);
            }
        }

        let output_text =
            serde_json::to_string_pretty(&output).unwrap_or_else(|_| "{}".to_string());
        on_event(AgentEvent::Response {
            output_text: output_text.clone(),
            payload: None,
        });

        let tool_output_item = FunctionCallOutputItem {
            item_type: "function_call_output",
            id: format!(
                "fco_{}",
                if call.id.is_empty() {
                    &call.call_id
                } else {
                    &call.id
                }
            ),
            call_id: call.call_id.clone(),
            output: output.to_string(),
        };
        new_items.push(to_json_value(tool_output_item));
        input_items.extend(new_items.clone());
        *used_result_tool = true;
        *final_output = Some(output);
        *final_text = Some(output_text);
        Ok(ToolAction::Break)
    }

    fn handle_unknown_tool_call<F: FnMut(AgentEvent)>(&self, call: &ToolCall, on_event: &mut F) {
        let message = format!("unknown tool requested: {}", call.name);
        let payload = ToolErrorPayload {
            item_type: "function_call_output",
            call_id: call.call_id.clone(),
            error: message.clone(),
        };
        on_event(AgentEvent::ToolResult {
            call_id: call.call_id.clone(),
            status: 1,
            stdout: String::new(),
            stderr: message.clone(),
            payload: to_json_text(&payload),
        });
    }

    fn handle_shell_tool_call<T: TaskDefinition, F: FnMut(AgentEvent)>(
        &self,
        req: &AgentRequest<'_, T>,
        call: &ToolCall,
        on_event: &mut F,
        new_items: &mut Vec<Value>,
        shell_outputs: &mut Vec<ShellOutput>,
    ) -> Result<(), AgentError> {
        if call.tool_type == "shell" {
            let args = match parse_shell_call_args(&call.arguments) {
                Ok(args) => args,
                Err(err) => {
                    let message = format!("invalid shell tool arguments: {err}");
                    let payload = ToolErrorPayload {
                        item_type: "function_call_output",
                        call_id: call.call_id.clone(),
                        error: message.clone(),
                    };
                    let payload_text = to_json_text(&payload);
                    on_event(AgentEvent::ToolResult {
                        call_id: call.call_id.clone(),
                        status: 1,
                        stdout: String::new(),
                        stderr: message,
                        payload: payload_text.clone(),
                    });
                    let tool_output_item = FunctionCallOutputItem {
                        item_type: "function_call_output",
                        id: format!(
                            "fco_{}",
                            if call.id.is_empty() {
                                &call.call_id
                            } else {
                                &call.id
                            }
                        ),
                        call_id: call.call_id.clone(),
                        output: to_json_text(&payload),
                    };
                    new_items.push(to_json_value(tool_output_item));
                    return Ok(());
                }
            };
            for command in build_shell_call_commands(&args) {
                let out = self
                    .shell
                    .execute(command, &req.sandbox_paths, req.landlock_mode)
                    .map_err(AgentError::Shell)?;
                let out = truncate_shell_output(out);
                shell_outputs.push(out.clone());

                let output_payload =
                    build_shell_call_output(&call.call_id, &out, args.max_output_length);
                let payload_text = serde_json::to_string_pretty(&output_payload)
                    .unwrap_or_else(|_| output_payload.to_string());
                on_event(AgentEvent::ToolResult {
                    call_id: call.call_id.clone(),
                    status: out.status,
                    stdout: out.stdout.clone(),
                    stderr: out.stderr.clone(),
                    payload: payload_text.clone(),
                });
                new_items.push(output_payload);
            }
        } else {
            let args = match parse_shell_tool_args(&call.arguments) {
                Ok(args) => args,
                Err(err) => {
                    let message = format!("invalid shell tool arguments: {err}");
                    let payload = ToolErrorPayload {
                        item_type: "function_call_output",
                        call_id: call.call_id.clone(),
                        error: message.clone(),
                    };
                    let payload_text = to_json_text(&payload);
                    on_event(AgentEvent::ToolResult {
                        call_id: call.call_id.clone(),
                        status: 1,
                        stdout: String::new(),
                        stderr: message,
                        payload: payload_text.clone(),
                    });
                    let tool_output_item = FunctionCallOutputItem {
                        item_type: "function_call_output",
                        id: format!(
                            "fco_{}",
                            if call.id.is_empty() {
                                &call.call_id
                            } else {
                                &call.id
                            }
                        ),
                        call_id: call.call_id.clone(),
                        output: to_json_text(&payload),
                    };
                    new_items.push(to_json_value(tool_output_item));
                    return Ok(());
                }
            };
            let command = ShellCommand {
                program: args.program,
                args: args.args,
                cwd: args.cwd.map(PathBuf::from),
                env: args.env,
            };
            let out = self
                .shell
                .execute(command, &req.sandbox_paths, req.landlock_mode)
                .map_err(AgentError::Shell)?;
            let out = truncate_shell_output(out);
            shell_outputs.push(out.clone());

            let output_payload = build_shell_tool_output(&out);
            let payload_text = serde_json::to_string_pretty(&output_payload)
                .unwrap_or_else(|_| output_payload.to_string());
            on_event(AgentEvent::ToolResult {
                call_id: call.call_id.clone(),
                status: out.status,
                stdout: out.stdout.clone(),
                stderr: out.stderr.clone(),
                payload: payload_text.clone(),
            });
            let tool_output_item = FunctionCallOutputItem {
                item_type: "function_call_output",
                id: format!(
                    "fco_{}",
                    if call.id.is_empty() {
                        &call.call_id
                    } else {
                        &call.id
                    }
                ),
                call_id: call.call_id.clone(),
                output: output_payload.to_string(),
            };
            new_items.push(to_json_value(tool_output_item));
        }
        Ok(())
    }

    fn handle_task_function_tool_call<T: TaskDefinition, F: FnMut(AgentEvent)>(
        &self,
        req: &AgentRequest<'_, T>,
        call: &ToolCall,
        on_event: &mut F,
        new_items: &mut Vec<Value>,
    ) -> Result<bool, AgentError> {
        if call.tool_type != "function" {
            return Ok(false);
        }
        let arguments: Value = match serde_json::from_str(&call.arguments) {
            Ok(value) => value,
            Err(err) => {
                let message = format!("invalid {} arguments: {err}", call.name);
                let payload = ToolErrorPayload {
                    item_type: "function_call_output",
                    call_id: call.call_id.clone(),
                    error: message.clone(),
                };
                let payload_text = to_json_text(&payload);
                on_event(AgentEvent::ToolResult {
                    call_id: call.call_id.clone(),
                    status: 1,
                    stdout: String::new(),
                    stderr: message,
                    payload: payload_text.clone(),
                });
                let tool_output_item = FunctionCallOutputItem {
                    item_type: "function_call_output",
                    id: format!(
                        "fco_{}",
                        if call.id.is_empty() {
                            &call.call_id
                        } else {
                            &call.id
                        }
                    ),
                    call_id: call.call_id.clone(),
                    output: payload_text,
                };
                new_items.push(to_json_value(tool_output_item));
                return Ok(true);
            }
        };

        match req
            .task
            .execute_function_tool(&call.name, &arguments, &req.input)
        {
            Ok(Some(output)) => {
                let output_text =
                    serde_json::to_string_pretty(&output).unwrap_or_else(|_| output.to_string());
                on_event(AgentEvent::ToolResult {
                    call_id: call.call_id.clone(),
                    status: 0,
                    stdout: output_text.clone(),
                    stderr: String::new(),
                    payload: output_text.clone(),
                });
                let tool_output_item = FunctionCallOutputItem {
                    item_type: "function_call_output",
                    id: format!(
                        "fco_{}",
                        if call.id.is_empty() {
                            &call.call_id
                        } else {
                            &call.id
                        }
                    ),
                    call_id: call.call_id.clone(),
                    output: output.to_string(),
                };
                new_items.push(to_json_value(tool_output_item));
                Ok(true)
            }
            Ok(None) => Ok(false),
            Err(err) => {
                let payload = ToolErrorPayload {
                    item_type: "function_call_output",
                    call_id: call.call_id.clone(),
                    error: err.clone(),
                };
                let payload_text = to_json_text(&payload);
                on_event(AgentEvent::ToolResult {
                    call_id: call.call_id.clone(),
                    status: 1,
                    stdout: String::new(),
                    stderr: err,
                    payload: payload_text.clone(),
                });
                let tool_output_item = FunctionCallOutputItem {
                    item_type: "function_call_output",
                    id: format!(
                        "fco_{}",
                        if call.id.is_empty() {
                            &call.call_id
                        } else {
                            &call.id
                        }
                    ),
                    call_id: call.call_id.clone(),
                    output: payload_text,
                };
                new_items.push(to_json_value(tool_output_item));
                Ok(true)
            }
        }
    }
}

fn should_accept_retryable_validation(
    err: &str,
    output: &Value,
    retryable_validation_failures: &mut HashMap<String, u32>,
) -> bool {
    let Some(message) = err.strip_prefix(RETRYABLE_VALIDATION_PREFIX) else {
        return false;
    };

    let output_fingerprint =
        serde_json::to_string(output).unwrap_or_else(|_| "<unserializable-output>".to_string());
    let key = format!("{message}\n{output_fingerprint}");
    let attempts = retryable_validation_failures.entry(key).or_insert(0);
    *attempts = attempts.saturating_add(1);

    // First 3 failures request retries; accept on the 4th identical failure.
    *attempts > 3
}
