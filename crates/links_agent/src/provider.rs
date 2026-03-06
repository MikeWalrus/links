use crate::schema::{tool_definition_value, ToolDefinition};
use serde::Serialize;
use serde_json::Value;
use std::collections::HashMap;
use std::fmt::{Display, Formatter};
use std::sync::Arc;
use std::time::Duration;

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

fn message_item_value(role: MessageRole, content: MessageContent) -> Value {
    serde_json::to_value(MessageItem {
        item_type: "message",
        role,
        content: vec![content],
    })
    .unwrap_or(Value::Null)
}

#[derive(Clone, Debug, Serialize)]
struct RequestBody {
    model: String,
    input: Vec<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tools: Option<Vec<Value>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tool_choice: Option<Value>,
}

fn build_request_body(
    model: String,
    input: Vec<Value>,
    tools: Option<Vec<Value>>,
    tool_choice: Option<Value>,
) -> Value {
    serde_json::to_value(RequestBody {
        model,
        input,
        tools,
        tool_choice,
    })
    .unwrap_or(Value::Null)
}

#[cfg(not(target_arch = "wasm32"))]
const RATE_LIMIT_MAX_ATTEMPTS: usize = 5;

#[cfg(not(target_arch = "wasm32"))]
fn parse_retry_after_secs(headers: &reqwest::header::HeaderMap) -> Option<f64> {
    headers
        .get(reqwest::header::RETRY_AFTER)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.trim().parse::<f64>().ok())
        .filter(|v| *v > 0.0)
}

#[cfg(not(target_arch = "wasm32"))]
fn parse_try_again_hint_secs(body_text: &str) -> Option<f64> {
    let lower = body_text.to_lowercase();
    let marker = "try again in ";
    let start = lower.find(marker)?;
    let suffix = &lower[start + marker.len()..];
    let num: String = suffix
        .chars()
        .skip_while(|c| c.is_whitespace())
        .take_while(|c| c.is_ascii_digit() || *c == '.')
        .collect();
    if num.is_empty() {
        return None;
    }
    num.parse::<f64>().ok().filter(|v| *v > 0.0)
}

#[cfg(not(target_arch = "wasm32"))]
fn retry_jitter_ms(attempt: usize) -> u64 {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.subsec_nanos() as u64)
        .unwrap_or(0);
    let base = nanos % 250;
    let scaled = (attempt as u64).saturating_mul(50).min(500);
    base.saturating_add(scaled)
}

#[cfg(not(target_arch = "wasm32"))]
fn compute_rate_limit_delay(
    retry_after_secs: Option<f64>,
    body_text: &str,
    attempt: usize,
) -> Duration {
    let hint_secs = parse_try_again_hint_secs(body_text);
    let fallback_secs = (1_u64 << (attempt.saturating_sub(1).min(5))) as f64;
    let secs = retry_after_secs
        .or(hint_secs)
        .unwrap_or(fallback_secs)
        .max(0.5);
    let capped = secs.min(60.0);
    let jitter_ms = retry_jitter_ms(attempt);
    Duration::from_secs_f64(capped).saturating_add(Duration::from_millis(jitter_ms))
}

#[cfg(not(target_arch = "wasm32"))]
fn is_retryable_rate_limit(status: reqwest::StatusCode, body_text: &str) -> bool {
    if status != reqwest::StatusCode::TOO_MANY_REQUESTS {
        return false;
    }
    let lower = body_text.to_lowercase();
    lower.contains("rate_limit_exceeded")
        || lower.contains("\"type\":\"tokens\"")
        || lower.contains("\"type\": \"tokens\"")
        || lower.contains("tokens per min")
}

#[derive(Clone, Debug)]
pub struct ModelRequest {
    pub model: String,
    pub system_prompt: String,
    pub instruction: String,
    pub input_items: Vec<Value>,
    pub tools: Vec<ToolDefinition>,
    pub tool_choice: Option<Value>,
}

pub trait ModelProvider: Send + Sync {
    fn complete(&self, request: ModelRequest) -> Result<ModelResponse, String>;
    fn build_request_payload(&self, request: &ModelRequest) -> Result<Value, String>;
}

#[derive(Clone, Debug)]
pub struct ToolCall {
    pub id: String,
    pub call_id: String,
    pub name: String,
    pub arguments: String,
    pub tool_type: String,
}

#[derive(Clone, Debug)]
pub struct ModelResponse {
    pub output_text: Option<String>,
    pub tool_calls: Vec<ToolCall>,
    pub request_payload: Value,
    pub raw: Value,
}

#[derive(Clone, Debug)]
pub struct OpenRouterProvider {
    api_key: String,
    endpoint: String,
    timeout: Duration,
}

impl OpenRouterProvider {
    pub fn new(api_key: impl Into<String>) -> Self {
        Self {
            api_key: api_key.into(),
            endpoint: "https://openrouter.ai/api/v1/responses".to_string(),
            timeout: Duration::from_secs(120),
        }
    }

    pub fn from_env() -> Result<Self, String> {
        let api_key = std::env::var("OPENROUTER_API_KEY")
            .map_err(|_| "OPENROUTER_API_KEY is not set".to_string())?;
        Ok(Self::new(api_key))
    }
}

#[derive(Clone, Debug)]
pub struct OpenAIProvider {
    api_key: String,
    endpoint: String,
    timeout: Duration,
}

impl OpenAIProvider {
    pub fn new(api_key: impl Into<String>) -> Self {
        Self {
            api_key: api_key.into(),
            endpoint: "https://api.openai.com/v1/responses".to_string(),
            timeout: Duration::from_secs(120),
        }
    }

    pub fn with_endpoint(api_key: impl Into<String>, endpoint: impl Into<String>) -> Self {
        Self {
            api_key: api_key.into(),
            endpoint: endpoint.into(),
            timeout: Duration::from_secs(120),
        }
    }

    pub fn from_env_with_base(endpoint: Option<&str>) -> Result<Self, String> {
        let api_key =
            std::env::var("OPENAI_API_KEY").map_err(|_| "OPENAI_API_KEY is not set".to_string())?;
        if let Some(base) = endpoint {
            Ok(Self::with_endpoint(api_key, base))
        } else if let Ok(base) = std::env::var("OPENAI_API_BASE") {
            Ok(Self::with_endpoint(api_key, base))
        } else {
            Ok(Self::new(api_key))
        }
    }
}

#[cfg(target_arch = "wasm32")]
impl ModelProvider for OpenRouterProvider {
    fn complete(&self, _request: ModelRequest) -> Result<ModelResponse, String> {
        Err("OpenRouterProvider is not available in wasm builds".to_string())
    }

    fn build_request_payload(&self, _request: &ModelRequest) -> Result<Value, String> {
        Err("OpenRouterProvider is not available in wasm builds".to_string())
    }
}

#[cfg(target_arch = "wasm32")]
impl ModelProvider for OpenAIProvider {
    fn complete(&self, _request: ModelRequest) -> Result<ModelResponse, String> {
        Err("OpenAIProvider is not available in wasm builds".to_string())
    }

    fn build_request_payload(&self, _request: &ModelRequest) -> Result<Value, String> {
        Err("OpenAIProvider is not available in wasm builds".to_string())
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl ModelProvider for OpenAIProvider {
    fn complete(&self, request: ModelRequest) -> Result<ModelResponse, String> {
        let body = self.build_request_body(&request);

        let client = reqwest::blocking::Client::builder()
            .timeout(self.timeout)
            .build()
            .map_err(|e| format!("failed to build http client: {e}"))?;

        let mut response_json: Option<Value> = None;
        for attempt in 1..=RATE_LIMIT_MAX_ATTEMPTS {
            let resp = client
                .post(&self.endpoint)
                .bearer_auth(&self.api_key)
                .header("Content-Type", "application/json")
                .header("Accept", "application/json")
                .json(&body)
                .send()
                .map_err(|e| format!("openai request failed: {e}"))?;

            if resp.status().is_success() {
                let parsed: Value = resp
                    .json()
                    .map_err(|e| format!("invalid openai response json: {e}"))?;
                response_json = Some(parsed);
                break;
            }

            let status = resp.status();
            let retry_after_secs = parse_retry_after_secs(resp.headers());
            let text = resp.text().unwrap_or_default();
            if is_retryable_rate_limit(status, &text) && attempt < RATE_LIMIT_MAX_ATTEMPTS {
                let delay = compute_rate_limit_delay(retry_after_secs, &text, attempt);
                std::thread::sleep(delay);
                continue;
            }
            return Err(format!("openai error {status}: {text}"));
        }
        let response_json =
            response_json.ok_or_else(|| "openai request failed after retries".to_string())?;

        let mut output_text = None;
        let mut tool_calls = Vec::new();

        if let Some(items) = response_json.get("output").and_then(|v| v.as_array()) {
            for item in items {
                if let Some(item_type) = item.get("type").and_then(|v| v.as_str()) {
                    if item_type == "message" {
                        if let Some(content) = item.get("content").and_then(|v| v.as_array()) {
                            for part in content {
                                if part.get("type").and_then(|v| v.as_str()) == Some("output_text")
                                {
                                    if let Some(text) = part.get("text").and_then(|v| v.as_str()) {
                                        output_text = Some(text.to_string());
                                    }
                                }
                            }
                        }
                    } else if item_type == "function_call" {
                        let id = item
                            .get("id")
                            .and_then(|v| v.as_str())
                            .unwrap_or_default()
                            .to_string();
                        let call_id = item
                            .get("call_id")
                            .and_then(|v| v.as_str())
                            .unwrap_or_default()
                            .to_string();
                        let name = item
                            .get("name")
                            .and_then(|v| v.as_str())
                            .unwrap_or_default()
                            .to_string();
                        let arguments = item
                            .get("arguments")
                            .and_then(|v| v.as_str())
                            .unwrap_or_default()
                            .to_string();
                        tool_calls.push(ToolCall {
                            id,
                            call_id,
                            name,
                            arguments,
                            tool_type: "function".to_string(),
                        });
                    }
                }
            }
        }

        if output_text.is_none() {
            output_text = response_json
                .get("choices")
                .and_then(|v| v.as_array())
                .and_then(|arr| arr.first())
                .and_then(|v| v.get("message"))
                .and_then(|v| v.get("content"))
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());
        }

        Ok(ModelResponse {
            output_text,
            tool_calls,
            request_payload: body,
            raw: response_json,
        })
    }

    fn build_request_payload(&self, request: &ModelRequest) -> Result<Value, String> {
        Ok(self.build_request_body(request))
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl ModelProvider for OpenRouterProvider {
    fn complete(&self, request: ModelRequest) -> Result<ModelResponse, String> {
        let body = self.build_request_body(&request);

        let client = reqwest::blocking::Client::builder()
            .timeout(self.timeout)
            .build()
            .map_err(|e| format!("failed to build http client: {e}"))?;

        let mut response_json: Option<Value> = None;
        for attempt in 1..=RATE_LIMIT_MAX_ATTEMPTS {
            let resp = client
                .post(&self.endpoint)
                .bearer_auth(&self.api_key)
                .header("Content-Type", "application/json")
                .header("Accept", "application/json")
                .json(&body)
                .send()
                .map_err(|e| format!("openrouter request failed: {e}"))?;

            if resp.status().is_success() {
                let parsed: Value = resp
                    .json()
                    .map_err(|e| format!("invalid openrouter response json: {e}"))?;
                response_json = Some(parsed);
                break;
            }

            let status = resp.status();
            let retry_after_secs = parse_retry_after_secs(resp.headers());
            let text = resp.text().unwrap_or_default();
            if is_retryable_rate_limit(status, &text) && attempt < RATE_LIMIT_MAX_ATTEMPTS {
                let delay = compute_rate_limit_delay(retry_after_secs, &text, attempt);
                std::thread::sleep(delay);
                continue;
            }
            return Err(format!("openrouter error {status}: {text}"));
        }
        let response_json =
            response_json.ok_or_else(|| "openrouter request failed after retries".to_string())?;

        let mut output_text = None;
        let mut tool_calls = Vec::new();

        if let Some(items) = response_json.get("output").and_then(|v| v.as_array()) {
            for item in items {
                if let Some(item_type) = item.get("type").and_then(|v| v.as_str()) {
                    if item_type == "message" {
                        if let Some(content) = item.get("content").and_then(|v| v.as_array()) {
                            for part in content {
                                if part.get("type").and_then(|v| v.as_str()) == Some("output_text")
                                {
                                    if let Some(text) = part.get("text").and_then(|v| v.as_str()) {
                                        output_text = Some(text.to_string());
                                    }
                                }
                            }
                        }
                    } else if item_type == "function_call" {
                        let id = item
                            .get("id")
                            .and_then(|v| v.as_str())
                            .unwrap_or_default()
                            .to_string();
                        let call_id = item
                            .get("call_id")
                            .and_then(|v| v.as_str())
                            .unwrap_or_default()
                            .to_string();
                        let name = item
                            .get("name")
                            .and_then(|v| v.as_str())
                            .unwrap_or_default()
                            .to_string();
                        let arguments = item
                            .get("arguments")
                            .and_then(|v| v.as_str())
                            .unwrap_or_default()
                            .to_string();
                        tool_calls.push(ToolCall {
                            id,
                            call_id,
                            name,
                            arguments,
                            tool_type: "function".to_string(),
                        });
                    } else if item_type == "shell_call" {
                        let id = item
                            .get("id")
                            .and_then(|v| v.as_str())
                            .unwrap_or_default()
                            .to_string();
                        let call_id = item
                            .get("call_id")
                            .and_then(|v| v.as_str())
                            .unwrap_or_default()
                            .to_string();
                        let action = item
                            .get("action")
                            .cloned()
                            .unwrap_or_else(|| serde_json::Value::Object(Default::default()));
                        let arguments = action.to_string();
                        tool_calls.push(ToolCall {
                            id,
                            call_id,
                            name: "shell".to_string(),
                            arguments,
                            tool_type: "shell".to_string(),
                        });
                    }
                }
            }
        }

        if output_text.is_none() {
            output_text = response_json
                .get("choices")
                .and_then(|v| v.as_array())
                .and_then(|arr| arr.first())
                .and_then(|v| v.get("message"))
                .and_then(|v| v.get("content"))
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());
        }

        Ok(ModelResponse {
            output_text,
            tool_calls,
            request_payload: body,
            raw: response_json,
        })
    }

    fn build_request_payload(&self, request: &ModelRequest) -> Result<Value, String> {
        Ok(self.build_request_body(request))
    }
}

impl OpenAIProvider {
    fn build_request_body(&self, request: &ModelRequest) -> Value {
        let system_prompt = request.system_prompt.clone();

        let mut input = Vec::new();
        if !system_prompt.trim().is_empty() {
            input.push(message_item_value(
                MessageRole::System,
                MessageContent::InputText {
                    text: system_prompt,
                },
            ));
        }
        if !request.instruction.trim().is_empty() {
            input.push(message_item_value(
                MessageRole::User,
                MessageContent::InputText {
                    text: request.instruction.clone(),
                },
            ));
        }
        if !request.input_items.is_empty() {
            input.extend(request.input_items.clone());
        }

        let tools = if request.tools.is_empty() {
            None
        } else {
            Some(
                request
                    .tools
                    .iter()
                    .cloned()
                    .map(tool_definition_value)
                    .collect::<Vec<_>>(),
            )
        };
        let tool_choice = if tools.is_some() {
            request.tool_choice.clone()
        } else {
            None
        };
        build_request_body(request.model.clone(), input, tools, tool_choice)
    }
}

#[derive(Clone, Debug, Serialize)]
struct ShellToolOverride {
    #[serde(rename = "type")]
    tool_type: &'static str,
    environment: ShellEnvironment,
}

#[derive(Clone, Debug, Serialize)]
struct ShellEnvironment {
    #[serde(rename = "type")]
    env_type: &'static str,
}

impl OpenRouterProvider {
    fn build_request_body(&self, request: &ModelRequest) -> Value {
        let system_prompt = request.system_prompt.clone();

        let mut input = Vec::new();
        if !system_prompt.trim().is_empty() {
            input.push(message_item_value(
                MessageRole::System,
                MessageContent::InputText {
                    text: system_prompt,
                },
            ));
        }
        if !request.instruction.trim().is_empty() {
            input.push(message_item_value(
                MessageRole::User,
                MessageContent::InputText {
                    text: request.instruction.clone(),
                },
            ));
        }
        if !request.input_items.is_empty() {
            input.extend(request.input_items.clone());
        }

        let tools = if request.tools.is_empty() {
            None
        } else {
            let mut tools = Vec::new();
            for tool in request.tools.iter() {
                if tool.name == "shell" {
                    let override_payload = ShellToolOverride {
                        tool_type: "shell",
                        environment: ShellEnvironment { env_type: "local" },
                    };
                    tools.push(serde_json::to_value(override_payload).unwrap_or(Value::Null));
                } else {
                    tools.push(tool_definition_value(tool.clone()));
                }
            }
            Some(tools)
        };
        let tool_choice = if tools.is_some() {
            request.tool_choice.clone()
        } else {
            None
        };
        build_request_body(request.model.clone(), input, tools, tool_choice)
    }
}

#[derive(Clone, Debug)]
pub struct BasicAuthProvider {
    username: String,
    password: String,
    endpoint: String,
    timeout: Duration,
}

impl BasicAuthProvider {
    pub fn new(
        username: impl Into<String>,
        password: impl Into<String>,
        endpoint: impl Into<String>,
    ) -> Self {
        Self {
            username: username.into(),
            password: password.into(),
            endpoint: endpoint.into(),
            timeout: Duration::from_secs(120),
        }
    }

    /// Reads `LM_USERNAME` and `LM_PASSWORD` from the environment.
    /// `username_override` takes precedence over `LM_USERNAME`.
    /// `endpoint` is required when using basic auth (no sensible default).
    pub fn from_env(username_override: Option<&str>, endpoint: &str) -> Result<Self, String> {
        let username = username_override
            .map(|s| s.to_string())
            .or_else(|| std::env::var("LM_USERNAME").ok())
            .unwrap_or_default();
        let password =
            std::env::var("LM_PASSWORD").map_err(|_| "LM_PASSWORD is not set".to_string())?;
        Ok(Self::new(username, password, endpoint))
    }
}

#[cfg(target_arch = "wasm32")]
impl ModelProvider for BasicAuthProvider {
    fn complete(&self, _request: ModelRequest) -> Result<ModelResponse, String> {
        Err("BasicAuthProvider is not available in wasm builds".to_string())
    }

    fn build_request_payload(&self, _request: &ModelRequest) -> Result<Value, String> {
        Err("BasicAuthProvider is not available in wasm builds".to_string())
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl ModelProvider for BasicAuthProvider {
    fn complete(&self, request: ModelRequest) -> Result<ModelResponse, String> {
        let body = self.build_openai_request_body(&request);

        let client = reqwest::blocking::Client::builder()
            .timeout(self.timeout)
            .build()
            .map_err(|e| format!("failed to build http client: {e}"))?;

        let resp = client
            .post(&self.endpoint)
            .basic_auth(&self.username, Some(&self.password))
            .header("Content-Type", "application/json")
            .header("Accept", "application/json")
            .json(&body)
            .send()
            .map_err(|e| format!("basic auth request failed: {e}"))?;

        if !resp.status().is_success() {
            let status = resp.status();
            let text = resp.text().unwrap_or_default();
            return Err(format!("basic auth api error {status}: {text}"));
        }

        let response_json: Value = resp
            .json()
            .map_err(|e| format!("invalid basic auth response json: {e}"))?;

        let mut output_text = None;
        let mut tool_calls = Vec::new();

        if let Some(items) = response_json.get("output").and_then(|v| v.as_array()) {
            for item in items {
                if let Some(item_type) = item.get("type").and_then(|v| v.as_str()) {
                    if item_type == "message" {
                        if let Some(content) = item.get("content").and_then(|v| v.as_array()) {
                            for part in content {
                                if part.get("type").and_then(|v| v.as_str()) == Some("output_text")
                                {
                                    if let Some(text) = part.get("text").and_then(|v| v.as_str()) {
                                        output_text = Some(text.to_string());
                                    }
                                }
                            }
                        }
                    } else if item_type == "function_call" {
                        let id = item
                            .get("id")
                            .and_then(|v| v.as_str())
                            .unwrap_or_default()
                            .to_string();
                        let call_id = item
                            .get("call_id")
                            .and_then(|v| v.as_str())
                            .unwrap_or_default()
                            .to_string();
                        let name = item
                            .get("name")
                            .and_then(|v| v.as_str())
                            .unwrap_or_default()
                            .to_string();
                        let arguments = item
                            .get("arguments")
                            .and_then(|v| v.as_str())
                            .unwrap_or_default()
                            .to_string();
                        tool_calls.push(ToolCall {
                            id,
                            call_id,
                            name,
                            arguments,
                            tool_type: "function".to_string(),
                        });
                    }
                }
            }
        }

        if output_text.is_none() {
            output_text = response_json
                .get("choices")
                .and_then(|v| v.as_array())
                .and_then(|arr| arr.first())
                .and_then(|v| v.get("message"))
                .and_then(|v| v.get("content"))
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());
        }

        Ok(ModelResponse {
            output_text,
            tool_calls,
            request_payload: body,
            raw: response_json,
        })
    }

    fn build_request_payload(&self, request: &ModelRequest) -> Result<Value, String> {
        Ok(self.build_openai_request_body(request))
    }
}

impl BasicAuthProvider {
    fn build_openai_request_body(&self, request: &ModelRequest) -> Value {
        let system_prompt = request.system_prompt.clone();

        let mut input = Vec::new();
        if !system_prompt.trim().is_empty() {
            input.push(message_item_value(
                MessageRole::System,
                MessageContent::InputText {
                    text: system_prompt,
                },
            ));
        }
        if !request.instruction.trim().is_empty() {
            input.push(message_item_value(
                MessageRole::User,
                MessageContent::InputText {
                    text: request.instruction.clone(),
                },
            ));
        }
        if !request.input_items.is_empty() {
            input.extend(request.input_items.clone());
        }

        let tools = if request.tools.is_empty() {
            None
        } else {
            Some(
                request
                    .tools
                    .iter()
                    .cloned()
                    .map(tool_definition_value)
                    .collect::<Vec<_>>(),
            )
        };
        let tool_choice = if tools.is_some() {
            request.tool_choice.clone()
        } else {
            None
        };
        build_request_body(request.model.clone(), input, tools, tool_choice)
    }
}

#[derive(Clone, Default)]
pub struct ModelRouter {
    routes: HashMap<String, Arc<dyn ModelProvider>>,
    default_route: Option<String>,
}

#[derive(Debug)]
pub enum ModelRouterError {
    MissingRoute(String),
    NoDefaultRoute,
    Provider(String),
}

impl Display for ModelRouterError {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::MissingRoute(route) => write!(f, "missing provider route '{route}'"),
            Self::NoDefaultRoute => write!(f, "no default provider route configured"),
            Self::Provider(msg) => write!(f, "{msg}"),
        }
    }
}

impl std::error::Error for ModelRouterError {}

impl ModelRouter {
    pub fn with_default(default_route: impl Into<String>) -> Self {
        Self {
            routes: HashMap::new(),
            default_route: Some(default_route.into()),
        }
    }

    pub fn register(&mut self, route_name: impl Into<String>, provider: Arc<dyn ModelProvider>) {
        self.routes.insert(route_name.into(), provider);
    }

    pub fn resolve(
        &self,
        route_name: Option<&str>,
    ) -> Result<Arc<dyn ModelProvider>, ModelRouterError> {
        if let Some(route) = route_name {
            let provider = self
                .routes
                .get(route)
                .ok_or_else(|| ModelRouterError::MissingRoute(route.to_string()))?;
            return Ok(Arc::clone(provider));
        }
        let default_route = self
            .default_route
            .as_ref()
            .ok_or(ModelRouterError::NoDefaultRoute)?;
        self.routes
            .get(default_route)
            .cloned()
            .ok_or_else(|| ModelRouterError::MissingRoute(default_route.clone()))
    }

    pub fn complete(
        &self,
        route_name: Option<&str>,
        request: ModelRequest,
    ) -> Result<ModelResponse, ModelRouterError> {
        let provider = self.resolve(route_name)?;
        provider
            .complete(request)
            .map_err(ModelRouterError::Provider)
    }

    pub fn build_request_payload(
        &self,
        route_name: Option<&str>,
        request: &ModelRequest,
    ) -> Result<Value, ModelRouterError> {
        let provider = self.resolve(route_name)?;
        provider
            .build_request_payload(request)
            .map_err(ModelRouterError::Provider)
    }

    pub fn complete_json(
        &self,
        route_name: Option<&str>,
        request: ModelRequest,
    ) -> Result<Value, ModelRouterError> {
        let response = self.complete(route_name, request)?;
        if !response.tool_calls.is_empty() {
            return Err(ModelRouterError::Provider(
                "model requested tool calls but tool handling was not provided".to_string(),
            ));
        }
        let content = response.output_text.ok_or_else(|| {
            ModelRouterError::Provider("openrouter response missing output content".to_string())
        })?;
        serde_json::from_str(&content).map_err(|e| {
            let max_len = 2000usize;
            let mut snippet = content.clone();
            if snippet.len() > max_len {
                snippet.truncate(max_len);
                snippet.push_str("…");
            }
            ModelRouterError::Provider(format!(
                "model did not return valid JSON: {e} (raw={snippet})"
            ))
        })
    }
}
