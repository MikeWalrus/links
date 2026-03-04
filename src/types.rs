use links_agent::AgentEvent;
use schemars::JsonSchema;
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

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct SentenceExtractionOutput {
    pub display_sentence: String,
    pub line_start: usize,
    pub col_start: usize,
    pub line_end: usize,
    pub col_end: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct DiscoveredCodeLink {
    pub rel_path: String,
    pub line_start: usize,
    pub col_start: usize,
    pub line_end: usize,
    pub col_end: usize,
    pub display_snippet: String,
    pub matches: bool,
    pub note: String,
}

/// Output of a `link_discovery` task.
/// Embeds `SentenceExtractionOutput` so the app can reuse the same span-resolution path.
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct LinkDiscoveryOutput {
    pub sentence: SentenceExtractionOutput,
    pub links: Vec<DiscoveredCodeLink>,
}

/// Sentence location in a PDF (page + token indexes + mirrored plaintext coords).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PaperAnchor {
    pub page: u32,
    /// Token indexes on this page (matches `AgentHighlightSpan`).
    pub token_indexes: Vec<usize>,
    pub display_text: String,
    pub plaintext_line_start: usize,
    pub plaintext_col_start: usize,
    pub plaintext_line_end: usize,
    pub plaintext_col_end: usize,
}

/// Span in a plain-text documentation file (README, spec, etc.).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DocAnchor {
    /// Path relative to the project root.
    pub rel_path: String,
    pub line_start: usize,
    pub col_start: usize,
    pub line_end: usize,
    pub col_end: usize,
    pub display_text: String,
}

/// The source (non-code) side of a link — either a PDF paper or a text doc.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind")]
pub enum SourceAnchor {
    Paper(PaperAnchor),
    Doc(DocAnchor),
}

/// Identifies a span within a source code file.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CodeAnchor {
    /// Path relative to the configured code root.
    pub rel_path: String,
    pub line_start: usize,
    pub col_start: usize,
    pub line_end: usize,
    pub col_end: usize,
    pub display_snippet: String,
}

/// A stored link between a source location (paper or doc) and a code span.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SourceCodeLink {
    pub id: u64,
    pub created_ms: u64,
    pub source: SourceAnchor,
    pub code: CodeAnchor,
    /// Whether the source description and the code actually agree.
    pub matches: bool,
    pub note: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SaveLinkRequest {
    pub source: SourceAnchor,
    pub code: CodeAnchor,
    pub matches: bool,
    pub note: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SaveLinkResponse {
    pub id: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct QueryLinksResponse {
    pub links: Vec<SourceCodeLink>,
}
