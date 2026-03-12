#[cfg(feature = "server")]
use links_agent::schema::{schemars_parameters, ToolDefinition};

#[cfg(feature = "server")]
use crate::config::{
    collect_files_recursively, load_file_locations, resolve_path_from_config_location,
};
#[cfg(feature = "server")]
use crate::types::{LinkProposalOutput, QueryLinksRequest, SentenceExtractionOutput};

#[cfg(feature = "server")]
#[derive(Clone, Debug)]
pub struct TaskSpec {
    pub system_prompt: String,
    pub result_tool_name: Option<&'static str>,
    pub tools: Vec<ToolDefinition>,
}

#[cfg(feature = "server")]
impl TaskSpec {
    pub fn for_type(task_type: &str) -> Self {
        match task_type {
            "sentence_extraction" => Self {
                system_prompt: sentence_extraction_prompt(),
                result_tool_name: Some("extract_sentence_result"),
                tools: vec![sentence_extraction_tool_definition()],
            },
            "link_discovery" => Self {
                system_prompt: link_discovery_prompt(load_code_context()),
                result_tool_name: Some("submit_link_proposals"),
                tools: vec![
                    query_links_tool_definition(),
                    link_discovery_tool_definition(),
                ],
            },
            _ => Self {
                system_prompt: default_prompt(),
                result_tool_name: None,
                tools: Vec::new(),
            },
        }
    }
}

// ── prompts ──────────────────────────────────────────────────────────────────

#[cfg(feature = "server")]
fn sentence_extraction_prompt() -> String {
    format!(
        "You will be given some tasks, each with a task type. Handle the task according to its type.\n\
Task type: sentence_extraction\n\
{SENTENCE_FINDING_RULES}\n\
Use the `extract_sentence_result` tool to submit the final result."
    )
}

#[cfg(feature = "server")]
fn link_discovery_prompt(code_context: String) -> String {
    format!(
        "Task type: link_discovery\n\
You are preparing user-reviewable link change proposals.\n\
\n\
Contract:\n\
1. Determine exact origin anchor bounds.\n\
{PAPER_ANCHOR_RULES}\n\
{CODE_ANCHOR_RULES}\n\
{DOC_ANCHOR_RULES}\n\
2. Call `query_links` before proposing changes, then inspect code/docs with shell as needed.\n\
3. Return exactly one `submit_link_proposals` call.\n\
\n\
Proposal format:\n\
- `action=\"add\"`: include `origin`, `target`, `matches`, `note`, `rationale`.\n\
- `action=\"update\"`: include `link_id`, changed fields (`origin`/`target`/`matches`/`note`), and `rationale`.\n\
- `action=\"delete\"`: include `link_id` and `rationale`.\n\
\n\
Rules:\n\
- Propose only evidence-backed changes.\n\
- `proposals` may be empty.\n\
- All i64 fields must be non-negative integers.\n\
- For Code targets, use implementation lines (not just signatures).\n\
- If the origin and target doesn't match, e.g., the code doesn't implement the idea mentioned, then set matches to false.\n\
\n\
Workspace:\n\
{code_context}"
    )
}

#[cfg(feature = "server")]
fn load_code_context() -> String {
    let (cfg, cfg_path) = load_file_locations();
    let Ok(code_root) = resolve_path_from_config_location(&cfg_path, &cfg.code.dir) else {
        return String::new();
    };
    let mut files = Vec::new();
    let _ = collect_files_recursively(&code_root, &code_root, &mut files);
    let file_list = files
        .iter()
        .map(|f| format!("  - {f}"))
        .collect::<Vec<_>>()
        .join("\n");
    format!(
        "Code root: {}\nSource files:\n{file_list}",
        code_root.display()
    )
}

#[cfg(feature = "server")]
fn default_prompt() -> String {
    "Use the appropriate result tool to submit the final answer. Do not add extra fields."
        .to_string()
}

// ── per-origin anchor rules (injected into the link_discovery prompt) ─────────

#[cfg(feature = "server")]
const SENTENCE_FINDING_RULES: &str = "\
Context:\n\
- Read plaintext from results/paper.txt when needed.\n\
- Do not read the index file; it is internal-only: results/paper.index.json\n\
\n\
Rules:\n\
1. Find the correct sentence boundaries that match the user selection.\n\
2. display_sentence must be the full sentence (spacing/hyphenation may be normalised).\n\
3. line/col values must point to that sentence in the plaintext file.\n\
4. Read the lines surrounding the user selection if needed to find the correct boundaries.";

#[cfg(feature = "server")]
const PAPER_ANCHOR_RULES: &str = "\
If origin is Paper:\n\
- Read plaintext from results/paper.txt.\n\
- Do not read results/paper.index.json (internal-only).\n\
- Find the exact sentence boundaries matching the user selection.\n\
- If the user selected multiple sentences, each group's origin must cover exactly one sentence.\n\
- display_text must be the full sentence (spacing/hyphenation may be normalised).\n\
- line/col must point to that sentence in the plaintext file.";

#[cfg(feature = "server")]
const CODE_ANCHOR_RULES: &str = "\
If origin is Code:\n\
- The line/col in the instruction already locate the selection in the source file; use them as-is for the origin bounds.\n\
- display_text should be the first line of the selected code.";

#[cfg(feature = "server")]
const DOC_ANCHOR_RULES: &str = "\
If origin is Doc:\n\
- The instruction includes \"File: <path>\" giving the exact documentation file path.\n\
- Use that path to read the file with shell when needed.\n\
- The line/col in the instruction already locate the selection in that file; use them as-is.\n\
- Set rel_path to the exact path given after \"File: \" in the instruction.\n\
- display_text should be the full selected sentence or heading.";

// ── tool definitions ──────────────────────────────────────────────────────────

#[cfg(feature = "server")]
fn sentence_extraction_tool_definition() -> ToolDefinition {
    ToolDefinition {
        tool_type: "function",
        name: "extract_sentence_result".to_string(),
        description: "Return the extracted sentence with line/column bounds.".to_string(),
        strict: Some(true),
        parameters: schemars_parameters::<SentenceExtractionOutput>(),
    }
}

#[cfg(feature = "server")]
fn link_discovery_tool_definition() -> ToolDefinition {
    ToolDefinition {
        tool_type: "function",
        name: "submit_link_proposals".to_string(),
        description: "Submit proposed add/update/delete link operations for user review."
            .to_string(),
        strict: Some(false),
        parameters: schemars_parameters::<LinkProposalOutput>(),
    }
}

#[cfg(feature = "server")]
fn query_links_tool_definition() -> ToolDefinition {
    ToolDefinition {
        tool_type: "function",
        name: "query_links".to_string(),
        description: "Read existing links with optional filters. Supports coarse filters (id/page/rel_path/matches/note_contains/limit) and anchor span filters (kind/page/rel_path/line_start/col_start/line_end/col_end) with overlap=true for span intersection across either anchor.".to_string(),
        strict: Some(false),
        parameters: schemars_parameters::<QueryLinksRequest>(),
    }
}
