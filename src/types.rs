use links_agent::AgentEvent;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TokenInfo {
    pub id: String,
    pub text: String,
    pub source_index: usize,
    pub token_index: usize,
    pub char_start: usize,
    pub char_end: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TokenIndexEntry {
    pub page: u32,
    pub token_index: usize,
    pub token_id: String,
    pub char_start: usize,
    pub char_end: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ClickPayload {
    pub page: u32,
    pub clicked_token_index: usize,
    pub tokens: Vec<TokenInfo>,
}

#[derive(Clone, Debug)]
pub struct SentenceRange {
    pub start: usize,
    pub end: usize,
}

#[derive(Clone, Debug)]
pub struct PageSentenceModel {
    pub token_signature: u64,
    pub token_count: usize,
    pub ranges: Vec<SentenceRange>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AgentRequestStatus {
    Pending,
    Done,
    Failed,
}

#[derive(Clone, Debug)]
pub struct AgentRequest {
    pub id: u64,
    pub status: AgentRequestStatus,
    pub task_type: String,
    pub created_ms: u64,
    pub completed_ms: Option<u64>,
    pub selection_text: String,
    pub line_start: usize,
    pub col_start: usize,
    pub line_end: usize,
    pub col_end: usize,
    pub instruction: String,
    pub system_prompt: String,
    pub model: String,
    pub response: String,
    pub context_snapshot: String,
    pub shell_outputs: Vec<ShellOutputSummary>,
    pub error: Option<String>,
    pub resolved_spans: Vec<AgentHighlightSpan>,
    pub links_count: usize,
    pub expanded: bool,
}

#[derive(Clone, Debug)]
pub struct AgentLogEntry {
    pub id: u64,
    pub created_ms: u64,
    pub title: String,
    pub body: String,
}

#[derive(Clone, Debug)]
pub struct AgentChatItem {
    pub id: u64,
    pub role: String,
    pub title: String,
    pub summary: String,
    pub raw: String,
    pub payload: Option<String>,
    pub expanded: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ResultWriteRequest {
    pub text: String,
    pub index: Vec<TokenIndexEntry>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ResultWriteResponse {
    pub text_path: String,
    pub index_path: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AgentServerRequest {
    pub request_id: u64,
    pub task_type: String,
    pub model: String,
    pub instruction: String,
    pub selected_text: String,
    pub line_start: usize,
    pub col_start: usize,
    pub line_end: usize,
    pub col_end: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AgentSessionStartResponse {
    pub session_id: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AgentEventsResponse {
    pub session_id: String,
    pub events: Vec<AgentEvent>,
    pub next_index: usize,
    pub done: bool,
    pub error: Option<String>,
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub status_detail: Option<String>,
    #[serde(default)]
    pub waiting: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ShellOutputSummary {
    pub status: i32,
    pub stdout: String,
    pub stderr: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LinksWorkspaceResponse {
    pub paper_path: String,
    pub code_dir: String,
    pub code_files: Vec<String>,
    pub documentation_files: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PdfBytesResponse {
    pub pdf_path: String,
    pub pdf_bytes: Vec<u8>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CodeFileResponse {
    pub rel_path: String,
    pub full_path: String,
    pub content: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SelectionLineColumns {
    pub line_start: usize,
    pub col_start: usize,
    pub line_end: usize,
    pub col_end: usize,
    pub char_start: usize,
    pub char_end: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AgentHighlightSpan {
    pub page: u32,
    pub token_indexes: Vec<usize>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SentenceExtractionOutput {
    pub display_sentence: String,
    pub line_start: usize,
    pub col_start: usize,
    pub line_end: usize,
    pub col_end: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LinkDiscoveryOutput {
    pub links: Vec<LinkDiscoveryItem>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LinkDiscoveryItem {
    pub url: String,
    pub reason: String,
    pub confidence: Option<f64>,
}
