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

/// LLM-facing flat anchor — used for both the origin and each discovered link.
/// All numeric fields are i64 to avoid nullable integer schemas.
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct AnchorResult {
    /// "Paper", "Doc", or "Code"
    pub kind: String,
    pub display_text: String,
    pub line_start: i64,
    pub col_start: i64,
    pub line_end: i64,
    pub col_end: i64,
    /// PDF page number; 0 for non-paper anchors.
    #[serde(default)]
    pub page: i64,
    /// Path relative to the project root. Omit or set null for Paper anchors.
    #[serde(default)]
    pub rel_path: Option<String>,
    #[serde(default)]
    pub matches: bool,
    #[serde(default)]
    pub note: String,
}

/// One (origin → links) group within a `link_discovery` result.
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct LinkGroup {
    pub origin: AnchorResult,
    pub links: Vec<AnchorResult>,
}

/// Output of a `link_discovery` task — one or more (origin → links) groups.
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct LinkDiscoveryOutput {
    pub groups: Vec<LinkGroup>,
}

/// Proposal op from the model; frontend/user decides whether to apply.
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct LinkProposal {
    /// "add", "update", or "delete"
    pub action: String,
    /// Required for update/delete.
    pub link_id: Option<u64>,
    /// Required for add; optional for update.
    pub origin: Option<AnchorResult>,
    /// Required for add; optional for update.
    pub target: Option<AnchorResult>,
    /// Required for add; optional for update.
    pub matches: Option<bool>,
    /// Required for add; optional for update.
    pub note: Option<String>,
    /// Short rationale for the proposal.
    pub rationale: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct LinkProposalOutput {
    pub proposals: Vec<LinkProposal>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ApplyLinkProposalsRequest {
    pub proposals: Vec<LinkProposal>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ApplyLinkProposalsResponse {
    pub added: usize,
    pub updated: usize,
    pub deleted: usize,
    pub total_links: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct StoredProposalSet {
    pub request_id: u64,
    pub updated_ms: u64,
    pub proposals: Vec<LinkProposal>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SaveProposalSetRequest {
    pub request_id: u64,
    pub proposals: Vec<LinkProposal>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LoadProposalSetsResponse {
    pub sets: Vec<StoredProposalSet>,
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

/// Storage-side anchor — paper, documentation file, or source code.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind")]
pub enum Anchor {
    Paper(PaperAnchor),
    Doc(DocAnchor),
    Code(CodeAnchor),
}

/// A stored link between any two anchors.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Link {
    pub id: u64,
    pub created_ms: u64,
    pub a: Anchor,
    pub b: Anchor,
    pub matches: bool,
    pub note: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SaveLinkResponse {
    pub id: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct QueryLinksResponse {
    pub links: Vec<Link>,
}

/// Flexible link-query arguments for agent-side read-only link inspection.
#[derive(Clone, Debug, Default, Serialize, Deserialize, JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct QueryLinksRequest {
    /// Exact link id.
    pub id: Option<u64>,
    /// Anchor page filter (Paper anchors only).
    pub page: Option<u32>,
    /// Anchor rel_path filter (Code/Doc anchors only).
    pub rel_path: Option<String>,
    /// Match status filter.
    pub matches: Option<bool>,
    /// Case-insensitive substring against link note.
    pub note_contains: Option<String>,
    /// Max number of links to return. Defaults to 200, capped at 1000.
    pub limit: Option<usize>,
    /// Anchor kind filter: "Paper", "Code", or "Doc".
    pub kind: Option<String>,
    /// Anchor span start line.
    pub line_start: Option<usize>,
    /// Anchor span start column.
    pub col_start: Option<usize>,
    /// Anchor span end line.
    pub line_end: Option<usize>,
    /// Anchor span end column.
    pub col_end: Option<usize>,
    /// If true, span filter uses overlap; otherwise exact span equality.
    pub overlap: Option<bool>,
}
