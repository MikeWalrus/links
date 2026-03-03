#[cfg(feature = "server")]
use links_agent::schema::{schemars_parameters, ToolDefinition};
#[cfg(feature = "server")]
use schemars::JsonSchema;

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
                system_prompt: link_discovery_prompt(),
                result_tool_name: Some("link_discovery"),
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

#[cfg(feature = "server")]
fn sentence_extraction_prompt() -> String {
    "You will be given some tasks, each with a task type. Handle the task according to its type.\n\
Task type: sentence_extraction
You are given a user-selected sentence from a paper.\n\
Use the sentence_extraction tool to submit the final result (do not ask the tool to fetch anything).\n\
The tool might give you an error if the sentence boundaries you provided do not match the selected text, so be careful to find the correct boundaries.\n\
Context:\n\
- Read plaintext from results/paper.txt when needed.\n\
- Do not read the index file; it is internal-only: results/paper.index.json\n\n\
Rules:\n\
1. Find the correct sentence boundaries that match the user selection.\n\
2. display_sentence should be that full sentence (spacing/hyphenation may be normalized).\n\
3. line/col values must point to that sentence in the plaintext file.\n\
4. You might need to read the lines surrounding the user selection to find the correct sentence boundaries.
"
        .to_string()
}

#[cfg(feature = "server")]
fn link_discovery_prompt() -> String {
    "You are given a user-selected sentence and nearby context from a paper.\n\
Use the link_discovery result tool to submit your final list of links.\n\
Each link must include url and reason, and may include confidence.\n\
Only include links you can justify from the provided context.\n\
Do not add extra fields."
        .to_string()
}

#[cfg(feature = "server")]
fn default_prompt() -> String {
    "Use the appropriate result tool to submit the final answer. Do not add extra fields."
        .to_string()
}

#[cfg(feature = "server")]
fn sentence_extraction_tool_definition() -> ToolDefinition {
    ToolDefinition {
        tool_type: "function",
        name: "extract_sentence_result".to_string(),
        description: "Return the extracted sentence selection with line/column bounds.".to_string(),
        strict: Some(true),
        parameters: schemars_parameters::<SentenceExtractionResult>(),
    }
}

#[cfg(feature = "server")]
fn link_discovery_tool_definition() -> ToolDefinition {
    ToolDefinition {
        tool_type: "function",
        name: "link_discovery".to_string(),
        description: "Return a list of links with reasons.".to_string(),
        strict: Some(true),
        parameters: schemars_parameters::<LinkDiscoveryResult>(),
    }
}

#[cfg(feature = "server")]
#[derive(Clone, Debug, JsonSchema)]
#[schemars(deny_unknown_fields)]
struct SentenceExtractionResult {
    display_sentence: String,
    line_start: i64,
    col_start: i64,
    line_end: i64,
    col_end: i64,
}

#[cfg(feature = "server")]
#[derive(Clone, Debug, JsonSchema)]
#[schemars(deny_unknown_fields)]
struct LinkDiscoveryResult {
    links: Vec<LinkItem>,
}

#[cfg(feature = "server")]
#[derive(Clone, Debug, JsonSchema)]
#[schemars(deny_unknown_fields)]
struct LinkItem {
    url: String,
    reason: String,
    confidence: Option<f64>,
}
