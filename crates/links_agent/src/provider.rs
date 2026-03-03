use serde_json::Value;
use std::collections::HashMap;
use std::fmt::{Display, Formatter};
use std::sync::Arc;
use std::time::Duration;

#[derive(Clone, Debug)]
pub struct ModelRequest {
    pub model: String,
    pub system_prompt: String,
    pub instruction: String,
    pub input_items: Vec<Value>,
    pub tools: Vec<Value>,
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

        let resp = client
            .post(&self.endpoint)
            .bearer_auth(&self.api_key)
            .header("Content-Type", "application/json")
            .header("Accept", "application/json")
            .json(&body)
            .send()
            .map_err(|e| format!("openai request failed: {e}"))?;

        if !resp.status().is_success() {
            let status = resp.status();
            let text = resp.text().unwrap_or_default();
            return Err(format!("openai error {status}: {text}"));
        }

        let response_json: Value = resp
            .json()
            .map_err(|e| format!("invalid openai response json: {e}"))?;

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

        let resp = client
            .post(&self.endpoint)
            .bearer_auth(&self.api_key)
            .header("Content-Type", "application/json")
            .header("Accept", "application/json")
            .json(&body)
            .send()
            .map_err(|e| format!("openrouter request failed: {e}"))?;

        if !resp.status().is_success() {
            let status = resp.status();
            let text = resp.text().unwrap_or_default();
            return Err(format!("openrouter error {status}: {text}"));
        }

        let response_json: Value = resp
            .json()
            .map_err(|e| format!("invalid openrouter response json: {e}"))?;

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
                            .unwrap_or_else(|| serde_json::json!({}));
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
            input.push(serde_json::json!({
                "type": "message",
                "role": "system",
                "content": [
                    {"type": "input_text", "text": system_prompt}
                ]
            }));
        }
        if !request.instruction.trim().is_empty() {
            input.push(serde_json::json!({
                "type": "message",
                "role": "user",
                "content": [
                    {"type": "input_text", "text": request.instruction}
                ]
            }));
        }
        if !request.input_items.is_empty() {
            input.extend(request.input_items.clone());
        }

        let mut body = serde_json::json!({
            "model": request.model,
            "input": input
        });
        if !request.tools.is_empty() {
            body["tools"] = serde_json::Value::Array(request.tools.clone());
            if let Some(choice) = request.tool_choice.clone() {
                body["tool_choice"] = choice;
            }
        }
        body
    }
}

impl OpenRouterProvider {
    fn build_request_body(&self, request: &ModelRequest) -> Value {
        let system_prompt = request.system_prompt.clone();

        let mut input = Vec::new();
        if !system_prompt.trim().is_empty() {
            input.push(serde_json::json!({
                "type": "message",
                "role": "system",
                "content": [
                    {"type": "input_text", "text": system_prompt}
                ]
            }));
        }
        if !request.instruction.trim().is_empty() {
            input.push(serde_json::json!({
                "type": "message",
                "role": "user",
                "content": [
                    {"type": "input_text", "text": request.instruction}
                ]
            }));
        }
        if !request.input_items.is_empty() {
            input.extend(request.input_items.clone());
        }

        let mut body = serde_json::json!({
            "model": request.model,
            "input": input
        });
        if !request.tools.is_empty() {
            let mut tools = Vec::new();
            for tool in request.tools.iter() {
                if tool.get("name").and_then(|v| v.as_str()) == Some("shell") {
                    tools.push(serde_json::json!({
                        "type": "shell",
                        "environment": {"type": "local"}
                    }));
                } else {
                    tools.push(tool.clone());
                }
            }
            body["tools"] = serde_json::Value::Array(tools);
            if let Some(choice) = request.tool_choice.clone() {
                body["tool_choice"] = choice;
            }
        }
        body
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
