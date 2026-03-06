use crate::types::{Anchor, Link, LinkDiscoveryOutput, QueryLinksResponse, SaveLinkResponse};
use dioxus::prelude::*;

/// Server-side in-memory link store, loaded from the configured TOML file at first access.
#[cfg(feature = "server")]
static LINKS: once_cell::sync::Lazy<std::sync::Mutex<Vec<Link>>> =
    once_cell::sync::Lazy::new(|| {
        std::sync::Mutex::new(load_links_from_disk().unwrap_or_default())
    });

/// Return all stored links (used on startup to populate the client).
#[server]
pub async fn load_links() -> Result<QueryLinksResponse, ServerFnError> {
    let links = LINKS
        .lock()
        .map_err(|_| ServerFnError::new("links lock poisoned"))?;
    Ok(QueryLinksResponse {
        links: links.clone(),
    })
}

/// Reload the in-memory links cache from disk.
#[server]
pub async fn reload_links_cache() -> Result<(), ServerFnError> {
    let fresh = load_links_from_disk()?;
    let mut links = LINKS
        .lock()
        .map_err(|_| ServerFnError::new("links lock poisoned"))?;
    *links = fresh;
    Ok(())
}

/// Save links discovered by a `link_discovery` task. Auto-called after agent response.
#[server]
pub async fn save_link(output: LinkDiscoveryOutput) -> Result<SaveLinkResponse, ServerFnError> {
    let mut links = LINKS
        .lock()
        .map_err(|_| ServerFnError::new("links lock poisoned"))?;
    let mut next_id = links.iter().map(|l: &Link| l.id).max().unwrap_or(0) + 1;
    let created_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64;
    let first_id = next_id;
    for group in &output.groups {
        let Some(origin_anchor) = anchor_from_result(&group.origin) else {
            continue;
        };
        for link_result in &group.links {
            if let Some(link_anchor) = anchor_from_result(link_result) {
                links.push(Link {
                    id: next_id,
                    created_ms,
                    a: origin_anchor.clone(),
                    b: link_anchor,
                    matches: link_result.matches,
                    note: link_result.note.clone(),
                });
                next_id = next_id.saturating_add(1);
            }
        }
    }
    save_links_to_disk(&links)?;
    Ok(SaveLinkResponse { id: first_id })
}

/// Delete a link by id.
#[server]
pub async fn delete_link(id: u64) -> Result<(), ServerFnError> {
    let mut links = LINKS
        .lock()
        .map_err(|_| ServerFnError::new("links lock poisoned"))?;
    let before = links.len();
    links.retain(|l| l.id != id);
    if links.len() == before {
        return Err(ServerFnError::new(format!("link {id} not found")));
    }
    save_links_to_disk(&links)
}

/// Query links optionally filtered by PDF page and/or code file path.
#[server]
pub async fn query_links(
    page: Option<u32>,
    code_file: Option<String>,
) -> Result<QueryLinksResponse, ServerFnError> {
    let links = LINKS
        .lock()
        .map_err(|_| ServerFnError::new("links lock poisoned"))?;
    let filtered = links
        .iter()
        .filter(|l| {
            page.map_or(true, |p| {
                anchor_is_paper_page(&l.a, p) || anchor_is_paper_page(&l.b, p)
            })
        })
        .filter(|l| {
            code_file.as_deref().map_or(true, |f| {
                anchor_has_code_file(&l.a, f) || anchor_has_code_file(&l.b, f)
            })
        })
        .cloned()
        .collect();
    Ok(QueryLinksResponse { links: filtered })
}

// ── server-side helpers ───────────────────────────────────────────────────────

#[cfg(feature = "server")]
fn anchor_from_result(r: &crate::types::AnchorResult) -> Option<Anchor> {
    use crate::types::{CodeAnchor, DocAnchor, PaperAnchor};
    match r.kind.as_str() {
        "Paper" => Some(Anchor::Paper(PaperAnchor {
            page: r.page.max(0) as u32,
            token_indexes: Vec::new(),
            display_text: r.display_text.clone(),
            plaintext_line_start: r.line_start.max(0) as usize,
            plaintext_col_start: r.col_start.max(0) as usize,
            plaintext_line_end: r.line_end.max(0) as usize,
            plaintext_col_end: r.col_end.max(0) as usize,
        })),
        "Doc" => Some(Anchor::Doc(DocAnchor {
            rel_path: r.rel_path.clone(),
            line_start: r.line_start.max(0) as usize,
            col_start: r.col_start.max(0) as usize,
            line_end: r.line_end.max(0) as usize,
            col_end: r.col_end.max(0) as usize,
            display_text: r.display_text.clone(),
        })),
        "Code" => Some(Anchor::Code(CodeAnchor {
            rel_path: r.rel_path.clone(),
            line_start: r.line_start.max(0) as usize,
            col_start: r.col_start.max(0) as usize,
            line_end: r.line_end.max(0) as usize,
            col_end: r.col_end.max(0) as usize,
            display_snippet: r.display_text.clone(),
        })),
        _ => None,
    }
}

fn anchor_is_paper_page(anchor: &Anchor, page: u32) -> bool {
    matches!(anchor, Anchor::Paper(a) if a.page == page)
}

fn anchor_has_code_file(anchor: &Anchor, file: &str) -> bool {
    matches!(anchor, Anchor::Code(a) if a.rel_path == file)
}

#[cfg(feature = "server")]
fn links_file_path() -> Result<std::path::PathBuf, ServerFnError> {
    use crate::config::load_result_paths;
    let cfg = load_result_paths();
    let base = std::path::PathBuf::from(&cfg.base_dir);
    std::fs::create_dir_all(&base)
        .map_err(|e| ServerFnError::new(format!("create results dir failed: {e}")))?;
    Ok(base.join(&cfg.links_filename))
}

#[cfg(feature = "server")]
#[derive(serde::Serialize, serde::Deserialize)]
struct LinksFile {
    #[serde(default)]
    links: Vec<Link>,
}

#[cfg(feature = "server")]
fn load_links_from_disk() -> Result<Vec<Link>, ServerFnError> {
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
fn save_links_to_disk(links: &[Link]) -> Result<(), ServerFnError> {
    let path = links_file_path()?;
    let file = LinksFile {
        links: links.to_vec(),
    };
    let toml_str = toml::to_string_pretty(&file)
        .map_err(|e| ServerFnError::new(format!("serialize links failed: {e}")))?;
    std::fs::write(&path, &toml_str)
        .map_err(|e| ServerFnError::new(format!("write links file failed: {e}")))
}
