use crate::provider::{ModelRequest, ModelResponse, ModelRouter, ModelRouterError};
use crate::task::{TaskDefinition, TaskInput};
use crate::tools::shell::{LandlockMode, ShellCommand, ShellError, ShellOutput, ShellTool};
use serde::Deserialize;
use serde::Serialize;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::fmt::{Display, Formatter};
use std::path::PathBuf;

#[derive(Clone, Debug)]
pub struct AgentContext {
    max_chars: usize,
    items: Vec<Value>,
    total_chars: usize,
}

#[derive(Clone, Debug, Deserialize)]
struct ShellToolArgs {
    program: String,
    #[serde(default)]
    args: Vec<String>,
    #[serde(default)]
    cwd: Option<String>,
    #[serde(default)]
    env: HashMap<String, String>,
}

#[derive(Clone, Debug, Deserialize)]
struct ShellCallArgs {
    #[serde(default)]
    commands: Vec<String>,
    #[serde(default)]
    timeout_ms: Option<u64>,
    #[serde(default)]
    max_output_length: Option<u64>,
}

impl AgentContext {
    pub fn new(max_chars: usize) -> Self {
        Self {
            max_chars,
            items: Vec::new(),
            total_chars: 0,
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

    fn trim_to_budget(&mut self) {
        if self.max_chars == 0 {
            return;
        }
        while self.total_chars > self.max_chars && !self.items.is_empty() {
            if let Some(item) = self.items.first() {
                self.total_chars = self.total_chars.saturating_sub(item_char_len(item));
            }
            self.items.remove(0);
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

const MAX_TOOL_OUTPUT_CHARS: usize = 4000;
const MAX_TOOL_OUTPUT_NOTICE: &str = "\n...<truncated to save tokens>";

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
        for command in req.shell_commands {
            let out = self
                .shell
                .execute(command, &req.sandbox_paths, req.landlock_mode)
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

        let tool_definitions = req.task.tool_definitions();
        let mut current_turn_items = Vec::new();
        if context.is_empty() && !system_prompt.trim().is_empty() {
            current_turn_items.push(serde_json::json!({
                "type": "message",
                "role": "system",
                "content": [
                    {"type": "input_text", "text": system_prompt}
                ]
            }));
        }
        if !instruction.trim().is_empty() {
            current_turn_items.push(serde_json::json!({
                "type": "message",
                "role": "user",
                "content": [
                    {"type": "input_text", "text": instruction}
                ]
            }));
        }
        let mut input_items: Vec<Value> = Vec::new();
        let mut final_response: Option<ModelResponse> = None;
        let mut final_output: Option<Value> = None;
        let mut used_result_tool = false;
        let mut tool_rounds = 0u32;
        let max_tool_rounds = 10u32;

        'tool_loop: while tool_rounds < max_tool_rounds {
            let tool_choice = req
                .task
                .tool_choice(req.task.provider_route())
                .unwrap_or_else(|| serde_json::json!("auto"));

            let mut model_input_items = context.items();
            model_input_items.extend(current_turn_items.clone());
            model_input_items.extend(input_items.clone());
            let model_input_items = dedupe_items_by_id(model_input_items);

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
            let request_payload_text = serde_json::to_string_pretty(&request_payload)
                .unwrap_or_else(|_| request_payload.to_string());
            on_event(AgentEvent::ModelRequest {
                payload: request_payload_text,
            });

            let response = self
                .router
                .complete(req.task.provider_route(), model_request)
                .map_err(AgentError::Router)?;
            let response_payload_text = serde_json::to_string_pretty(&response.raw)
                .unwrap_or_else(|_| response.raw.to_string());
            on_event(AgentEvent::ModelResponse {
                payload: response_payload_text.clone(),
            });

            if response.tool_calls.is_empty() {
                if let Some(text) = response.output_text.clone() {
                    on_event(AgentEvent::Response {
                        output_text: text,
                        payload: Some(response_payload_text.clone()),
                    });
                }
                final_response = Some(response);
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
                        on_event(AgentEvent::ToolCall {
                            name: call.name.clone(),
                            call_id: call.call_id.clone(),
                            arguments: call.arguments.clone(),
                        });

                        let output: Value = match serde_json::from_str(&call.arguments) {
                            Ok(value) => value,
                            Err(e) => {
                                let message =
                                    format!("invalid {} arguments: {e}", result_tool_name);
                                let payload = serde_json::json!({
                                    "type": "function_call_output",
                                    "call_id": call.call_id,
                                    "error": message,
                                });
                                let payload_text = serde_json::to_string_pretty(&payload)
                                    .unwrap_or_else(|_| payload.to_string());
                                on_event(AgentEvent::ToolResult {
                                    call_id: call.call_id.clone(),
                                    status: 1,
                                    stdout: String::new(),
                                    stderr: format!("invalid {} arguments: {e}", result_tool_name),
                                    payload: payload_text.clone(),
                                });
                                let tool_output_item = serde_json::json!({
                                    "type": "function_call_output",
                                    "id": format!("fco_{}", call.id),
                                    "call_id": call.call_id,
                                    "output": payload.to_string(),
                                });
                                new_items.push(tool_output_item);
                                input_items.extend(new_items.clone());
                                continue;
                            }
                        };

                        if let Err(err) = req.task.validate_output(&output) {
                            let payload = serde_json::json!({
                                "type": "function_call_output",
                                "call_id": call.call_id,
                                "error": err,
                            });
                            let payload_text = serde_json::to_string_pretty(&payload)
                                .unwrap_or_else(|_| payload.to_string());
                            on_event(AgentEvent::ToolResult {
                                call_id: call.call_id.clone(),
                                status: 1,
                                stdout: String::new(),
                                stderr: payload["error"]
                                    .as_str()
                                    .unwrap_or("validation failed")
                                    .to_string(),
                                payload: payload_text.clone(),
                            });
                            let tool_output_item = serde_json::json!({
                                "type": "function_call_output",
                                "id": format!("fco_{}", call.id),
                                "call_id": call.call_id,
                                "output": payload.to_string(),
                            });
                            new_items.push(tool_output_item);
                            input_items.extend(new_items.clone());
                            continue;
                        }

                        let output_text = serde_json::to_string_pretty(&output)
                            .unwrap_or_else(|_| "{}".to_string());
                        on_event(AgentEvent::Response {
                            output_text: output_text.clone(),
                            payload: None,
                        });

                        let tool_output_item = serde_json::json!({
                            "type": "function_call_output",
                            "id": format!("fco_{}", call.id),
                            "call_id": call.call_id,
                            "output": output.to_string(),
                        });
                        new_items.push(tool_output_item);
                        input_items.extend(new_items);
                        used_result_tool = true;
                        final_output = Some(output.clone());

                        final_response = Some(ModelResponse {
                            output_text: Some(output_text),
                            tool_calls: Vec::new(),
                            request_payload: serde_json::json!({
                                "type": "function_call",
                                "name": call.name,
                                "arguments": output,
                            }),
                            raw: serde_json::json!({
                                "type": "function_call",
                                "name": call.name,
                                "arguments": output
                            }),
                        });
                        break 'tool_loop;
                    }
                }

                if call.name != "shell" {
                    let message = format!("unknown tool requested: {}", call.name);
                    on_event(AgentEvent::ToolResult {
                        call_id: call.call_id.clone(),
                        status: 1,
                        stdout: String::new(),
                        stderr: message.clone(),
                        payload: serde_json::json!({
                            "type": "function_call_output",
                            "call_id": call.call_id,
                            "error": message,
                        })
                        .to_string(),
                    });
                    continue;
                }

                on_event(AgentEvent::ToolCall {
                    name: call.name.clone(),
                    call_id: call.call_id.clone(),
                    arguments: call.arguments.clone(),
                });

                if call.tool_type == "shell" {
                    let args: ShellCallArgs =
                        serde_json::from_str(&call.arguments).map_err(|e| {
                            AgentError::Validation(format!("invalid shell call arguments: {e}"))
                        })?;
                    for command in args.commands {
                        let command = ShellCommand {
                            program: "bash".to_string(),
                            args: vec!["-lc".to_string(), command],
                            cwd: None,
                            env: HashMap::new(),
                        };
                        let out = self
                            .shell
                            .execute(command, &req.sandbox_paths, req.landlock_mode)
                            .map_err(AgentError::Shell)?;
                        let out = truncate_shell_output(out);
                        shell_outputs.push(out.clone());

                        let output_payload = serde_json::json!({
                            "type": "shell_call_output",
                            "call_id": call.call_id,
                            "max_output_length": args.max_output_length,
                            "output": [
                                {
                                    "stdout": out.stdout,
                                    "stderr": out.stderr,
                                    "outcome": {
                                        "type": "exit",
                                        "exit_code": out.status
                                    }
                                }
                            ]
                        });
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
                    let args: ShellToolArgs =
                        serde_json::from_str(&call.arguments).map_err(|e| {
                            AgentError::Validation(format!("invalid shell tool arguments: {e}"))
                        })?;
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

                    let output_payload = serde_json::json!({
                        "status": out.status,
                        "stdout": out.stdout,
                        "stderr": out.stderr,
                    });
                    let payload_text = serde_json::to_string_pretty(&output_payload)
                        .unwrap_or_else(|_| output_payload.to_string());
                    on_event(AgentEvent::ToolResult {
                        call_id: call.call_id.clone(),
                        status: out.status,
                        stdout: out.stdout.clone(),
                        stderr: out.stderr.clone(),
                        payload: payload_text.clone(),
                    });
                    new_items.push(serde_json::json!({
                        "type": "function_call_output",
                        "id": format!("fco_{}", call.id),
                        "call_id": call.call_id,
                        "output": output_payload.to_string(),
                    }));
                }
            }

            input_items.extend(new_items);
            tool_rounds += 1;
        }

        if final_response.is_none() {
            let err_msg = format!(
                "model did not return a final response in {} rounds",
                max_tool_rounds
            );
            on_event(AgentEvent::Error {
                message: err_msg.clone(),
            });
            return Err(AgentError::Validation(err_msg));
        }

        let mut content: Option<String> = None;
        let output = if let Some(output) = final_output.clone() {
            output
        } else if req.task.result_tool_name().is_some() {
            return Err(AgentError::Validation(
                "model did not return a result tool call".to_string(),
            ));
        } else {
            let content_text = final_response
                .as_ref()
                .and_then(|resp| resp.output_text.clone())
                .ok_or_else(|| {
                    AgentError::Validation("model response missing output text".to_string())
                })?;
            content = Some(content_text.clone());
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
        let mut updated_items = dedupe_items_by_id(updated_items);
        if !used_result_tool {
            let content = content.ok_or_else(|| {
                AgentError::Validation("model response missing output text".to_string())
            })?;
            updated_items.push(serde_json::json!({
                "type": "message",
                "role": "assistant",
                "content": [
                    {"type": "output_text", "text": content}
                ]
            }));
        }
        context.replace_items(updated_items);

        Ok(AgentResult {
            task_type: req.task.task_type().to_string(),
            output,
            shell_outputs,
        })
    }
}

fn truncate_shell_output(out: ShellOutput) -> ShellOutput {
    ShellOutput {
        status: out.status,
        stdout: truncate_text(out.stdout, MAX_TOOL_OUTPUT_CHARS),
        stderr: truncate_text(out.stderr, MAX_TOOL_OUTPUT_CHARS),
    }
}

fn truncate_text(text: String, max_chars: usize) -> String {
    if max_chars == 0 || text.len() <= max_chars {
        return text;
    }
    let mut truncated = text[..max_chars].to_string();
    truncated.push_str(MAX_TOOL_OUTPUT_NOTICE);
    truncated
}
