#[cfg(feature = "server")]
use links_agent::schema::{schemars_parameters, ToolDefinition};

#[cfg(feature = "server")]
use crate::config::{
    collect_files_recursively, load_file_locations, resolve_path_from_config_location,
};
#[cfg(feature = "server")]
use crate::types::{LinkDiscoveryOutput, SentenceExtractionOutput};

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
                result_tool_name: Some("submit_links"),
                tools: vec![link_discovery_tool_definition()],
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
        "You are given a selected passage. The instruction tells you the origin kind (Paper, Doc, or Code).\n\
\n\
Step 1 — Find the exact location in the origin:\n\
{PAPER_ANCHOR_RULES}\n\
{CODE_ANCHOR_RULES}\n\
{DOC_ANCHOR_RULES}\n\
\n\
Step 2 — Search for corresponding locations:\n\
- For a Paper or Doc origin: search the codebase for code that implements or relates to the selected passage.\n\
- For a Code origin: search results/paper.txt for sentences that describe or relate to the selected code.\n\
- Use the shell to search source files.\n\
- For each candidate, read enough of the file (including function bodies, not just signatures) to judge whether it actually matches and to find the specific lines.\n\
{code_context}\n\
\n\
Step 3 — Submit with `submit_links`:\n\
- groups: one or more (origin → links) pairs. Use multiple groups if the selection\n\
  spans several distinct concepts that each link to different targets.\n\
  Each group has:\n\
  - origin: the exact passage in the source file that this group is about.\n\
    - kind: \"Paper\", \"Doc\", or \"Code\" (matches the instruction).\n\
    - display_text: the selected sentence (Paper/Doc) or first line of the selected code (Code).\n\
    - line_start/col_start/line_end/col_end: exact bounds of that passage.\n\
    - page: page number (0 if not Paper).\n\
    - rel_path: relative path (empty string if Paper).\n\
    - matches: set to false.\n\
    - note: can be empty.\n\
  - links: each discovered corresponding location with:\n\
    - kind: \"Paper\", \"Doc\", or \"Code\".\n\
    - display_text: first line or summary of the span.\n\
    - line_start/col_start/line_end/col_end: exact bounds.\n\
    - page: page number (0 if not Paper).\n\
    - rel_path: path relative to the code root (empty string if Paper).\n\
    - matches: true if it faithfully implements/describes the origin; false if it diverges.\n\
    - note: reason or description; never leave this empty.\n\
\n\
Rules:\n\
- Do not include links you cannot find evidence for.\n\
- An empty links list is a valid result.\n\
- All i64 fields must be non-negative integers.\n\
- For Code link targets: point to the specific lines that implement the described behaviour, not just the function signature. Read the function body before deciding on bounds.\n\
- If you submit multiple groups for the same selection, each group must link to the targets corresponding to its own origin."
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
- The line/col in the instruction already locate the selection in the documentation file.\n\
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
        name: "submit_links".to_string(),
        description: "Submit the origin anchor and any discovered corresponding links.".to_string(),
        strict: Some(true),
        parameters: schemars_parameters::<LinkDiscoveryOutput>(),
    }
}
