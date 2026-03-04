#[cfg(feature = "server")]
use links_agent::schema::{schemars_parameters, ToolDefinition};

#[cfg(feature = "server")]
use crate::config::{collect_files_recursively, load_file_locations, resolve_path_from_config_location};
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
                result_tool_name: Some("submit_code_links"),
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
        "You are given a user-selected passage from a paper.\n\
\n\
Step 1 — Find the exact sentence:\n\
{SENTENCE_FINDING_RULES}\n\
\n\
Step 2 — Search the codebase for implementations:\n\
{code_context}\n\
- Use the shell to search source files for code that corresponds to this sentence.\n\
- Look for function names, variable names, algorithms, constants, or patterns mentioned or implied by the sentence.\n\
- For each candidate, read enough context to judge whether it actually matches.\n\
\n\
Step 3 — Submit with `submit_code_links`:\n\
- sentence: exact sentence bounds (same rules as above).\n\
- links: each discovered code span with:\n\
  - rel_path: path relative to the code root.\n\
  - line_start/col_start/line_end/col_end: exact bounds of the relevant block.\n\
  - display_snippet: first line or signature of the code span.\n\
  - matches: true if the code faithfully implements or reflects the sentence; false if it diverges.\n\
  - note: brief reason for the match or description of the divergence; empty string if none.\n\
\n\
Rules:\n\
- Do not include links you cannot find evidence for in the source files.\n\
- An empty links list is a valid result.\n\
- Do not add extra fields."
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

// ── shared sentence-finding rules (injected into both prompts) ────────────────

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
        name: "submit_code_links".to_string(),
        description: "Submit the sentence bounds and any discovered code links.".to_string(),
        strict: Some(true),
        parameters: schemars_parameters::<LinkDiscoveryOutput>(),
    }
}
