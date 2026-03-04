use crate::types::{CodeAnchor, DocAnchor, PaperAnchor, QueryLinksResponse, SaveLinkRequest, SaveLinkResponse, SourceAnchor, SourceCodeLink};
use dioxus::prelude::*;

const LINKS_FILENAME: &str = "links.toml";

/// Save a new source↔code link. Returns the assigned id.
#[server]
pub async fn save_paper_code_link(req: SaveLinkRequest) -> Result<SaveLinkResponse, ServerFnError> {
    let mut links = load_links_file()?;
    let id = links.iter().map(|l: &SourceCodeLink| l.id).max().unwrap_or(0) + 1;
    let created_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64;
    links.push(SourceCodeLink {
        id,
        created_ms,
        source: req.source,
        code: req.code,
        matches: req.matches,
        note: req.note,
    });
    save_links_file(&links)?;
    Ok(SaveLinkResponse { id })
}

/// Delete a link by id. Errors if the id does not exist.
#[server]
pub async fn delete_paper_code_link(id: u64) -> Result<(), ServerFnError> {
    let mut links = load_links_file()?;
    let before = links.len();
    links.retain(|l| l.id != id);
    if links.len() == before {
        return Err(ServerFnError::new(format!("link {id} not found")));
    }
    save_links_file(&links)
}

/// Query links, optionally filtered by PDF page and/or code file path.
/// Pass `None` for a filter to skip it.
#[server]
pub async fn query_paper_code_links(
    page: Option<u32>,
    code_file: Option<String>,
) -> Result<QueryLinksResponse, ServerFnError> {
    let links = load_links_file()?;
    let filtered = links
        .into_iter()
        .filter(|l| {
            page.map_or(true, |p| match &l.source {
                crate::types::SourceAnchor::Paper(a) => a.page == p,
                crate::types::SourceAnchor::Doc(_) => false,
            })
        })
        .filter(|l| {
            code_file
                .as_deref()
                .map_or(true, |f| l.code.rel_path == f)
        })
        .collect();
    Ok(QueryLinksResponse { links: filtered })
}

// ── helpers (server-side only) ───────────────────────────────────────────────

#[cfg(feature = "server")]
fn links_file_path() -> Result<std::path::PathBuf, ServerFnError> {
    use crate::config::load_result_paths;
    let cfg = load_result_paths();
    let base = std::path::PathBuf::from(&cfg.base_dir);
    std::fs::create_dir_all(&base)
        .map_err(|e| ServerFnError::new(format!("create results dir failed: {e}")))?;
    Ok(base.join(LINKS_FILENAME))
}

#[cfg(feature = "server")]
#[derive(serde::Serialize, serde::Deserialize)]
struct LinksFile {
    #[serde(default)]
    links: Vec<SourceCodeLink>,
}

#[cfg(feature = "server")]
fn load_links_file() -> Result<Vec<SourceCodeLink>, ServerFnError> {
    let path = links_file_path()?;
    if !path.exists() {
        return Ok(Vec::new());
    }
    let raw = std::fs::read_to_string(&path)
        .map_err(|e| ServerFnError::new(format!("read links file failed: {e}")))?;
    let file: LinksFile = toml::from_str(&raw)
        .map_err(|e| ServerFnError::new(format!("parse links file failed: {e}")))?;
    Ok(file.links)
}

#[cfg(feature = "server")]
fn save_links_file(links: &[SourceCodeLink]) -> Result<(), ServerFnError> {
    let path = links_file_path()?;
    let file = LinksFile {
        links: links.to_vec(),
    };
    let toml_str = toml::to_string_pretty(&file)
        .map_err(|e| ServerFnError::new(format!("serialize links failed: {e}")))?;
    std::fs::write(&path, &toml_str)
        .map_err(|e| ServerFnError::new(format!("write links file failed: {e}")))
}

// ── convenience constructors ─────────────────────────────────────────────────

/// Build a `SourceAnchor::Paper` from PDF extraction output.
pub fn paper_source(
    page: u32,
    token_indexes: Vec<usize>,
    display_text: String,
    line_start: usize,
    col_start: usize,
    line_end: usize,
    col_end: usize,
) -> SourceAnchor {
    SourceAnchor::Paper(PaperAnchor {
        page,
        token_indexes,
        display_text,
        plaintext_line_start: line_start,
        plaintext_col_start: col_start,
        plaintext_line_end: line_end,
        plaintext_col_end: col_end,
    })
}

/// Build a `SourceAnchor::Doc` from a documentation file selection.
pub fn doc_source(
    rel_path: String,
    line_start: usize,
    col_start: usize,
    line_end: usize,
    col_end: usize,
    display_text: String,
) -> SourceAnchor {
    SourceAnchor::Doc(DocAnchor {
        rel_path,
        line_start,
        col_start,
        line_end,
        col_end,
        display_text,
    })
}

/// Build a `CodeAnchor` from a code selection.
pub fn code_anchor(
    rel_path: String,
    line_start: usize,
    col_start: usize,
    line_end: usize,
    col_end: usize,
    display_snippet: String,
) -> CodeAnchor {
    CodeAnchor {
        rel_path,
        line_start,
        col_start,
        line_end,
        col_end,
        display_snippet,
    }
}
