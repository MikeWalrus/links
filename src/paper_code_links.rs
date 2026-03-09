use crate::types::{
    Anchor, ApplyLinkProposalsResponse, Link, LinkDiscoveryOutput, LinkProposalOutput,
    LoadProposalSetsResponse, QueryLinksRequest, QueryLinksResponse, SaveLinkResponse,
    SaveProposalSetRequest, StoredProposalSet,
};
use dioxus::prelude::*;

/// Server-side in-memory link store, loaded from the configured TOML file at first access.
#[cfg(feature = "server")]
static LINKS: once_cell::sync::Lazy<std::sync::Mutex<Vec<Link>>> =
    once_cell::sync::Lazy::new(|| {
        std::sync::Mutex::new(load_links_from_disk().unwrap_or_default())
    });

#[cfg(feature = "server")]
static STORED_PROPOSAL_SETS: once_cell::sync::Lazy<std::sync::Mutex<Vec<StoredProposalSet>>> =
    once_cell::sync::Lazy::new(|| {
        std::sync::Mutex::new(load_proposal_sets_from_disk().unwrap_or_default())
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

#[cfg(feature = "server")]
pub fn apply_link_proposals_core(
    output: LinkProposalOutput,
) -> Result<ApplyLinkProposalsResponse, ServerFnError> {
    let mut links = LINKS
        .lock()
        .map_err(|_| ServerFnError::new("links lock poisoned"))?;
    let mut next_id = links.iter().map(|l: &Link| l.id).max().unwrap_or(0) + 1;
    let created_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64;

    let mut added = 0usize;
    let mut updated = 0usize;
    let mut deleted = 0usize;

    for (idx, proposal) in output.proposals.iter().enumerate() {
        match proposal.action.as_str() {
            "add" => {
                let origin = proposal.origin.as_ref().ok_or_else(|| {
                    ServerFnError::new(format!("proposal {idx} add missing origin"))
                })?;
                let target = proposal.target.as_ref().ok_or_else(|| {
                    ServerFnError::new(format!("proposal {idx} add missing target"))
                })?;
                let origin_anchor = anchor_from_result(origin).ok_or_else(|| {
                    ServerFnError::new(format!("proposal {idx} add origin is invalid"))
                })?;
                let target_anchor = anchor_from_result(target).ok_or_else(|| {
                    ServerFnError::new(format!("proposal {idx} add target is invalid"))
                })?;
                links.push(Link {
                    id: next_id,
                    created_ms,
                    a: origin_anchor,
                    b: target_anchor,
                    matches: proposal.matches.unwrap_or(false),
                    note: proposal.note.clone().unwrap_or_default(),
                });
                next_id = next_id.saturating_add(1);
                added = added.saturating_add(1);
            }
            "update" => {
                let link_id = proposal.link_id.ok_or_else(|| {
                    ServerFnError::new(format!("proposal {idx} update missing link_id"))
                })?;
                let link = links.iter_mut().find(|l| l.id == link_id).ok_or_else(|| {
                    ServerFnError::new(format!("proposal {idx} link {link_id} not found"))
                })?;
                if let Some(origin) = proposal.origin.as_ref() {
                    link.a = anchor_from_result(origin).ok_or_else(|| {
                        ServerFnError::new(format!("proposal {idx} update origin is invalid"))
                    })?;
                }
                if let Some(target) = proposal.target.as_ref() {
                    link.b = anchor_from_result(target).ok_or_else(|| {
                        ServerFnError::new(format!("proposal {idx} update target is invalid"))
                    })?;
                }
                if let Some(matches) = proposal.matches {
                    link.matches = matches;
                }
                if let Some(note) = proposal.note.as_ref() {
                    link.note = note.clone();
                }
                updated = updated.saturating_add(1);
            }
            "delete" => {
                let link_id = proposal.link_id.ok_or_else(|| {
                    ServerFnError::new(format!("proposal {idx} delete missing link_id"))
                })?;
                let before = links.len();
                links.retain(|l| l.id != link_id);
                if links.len() == before {
                    return Err(ServerFnError::new(format!(
                        "proposal {idx} link {link_id} not found"
                    )));
                }
                deleted = deleted.saturating_add(1);
            }
            other => {
                return Err(ServerFnError::new(format!(
                    "proposal {idx} invalid action '{other}'"
                )));
            }
        }
    }

    save_links_to_disk(&links)?;
    Ok(ApplyLinkProposalsResponse {
        added,
        updated,
        deleted,
        total_links: links.len(),
    })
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

#[server]
pub async fn save_proposal_set(req: SaveProposalSetRequest) -> Result<(), ServerFnError> {
    let mut sets = STORED_PROPOSAL_SETS
        .lock()
        .map_err(|_| ServerFnError::new("proposal sets lock poisoned"))?;
    if req.proposals.is_empty() {
        sets.retain(|s| s.request_id != req.request_id);
        return save_proposal_sets_to_disk(&sets);
    }

    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64;
    if let Some(existing) = sets.iter_mut().find(|s| s.request_id == req.request_id) {
        existing.updated_ms = now_ms;
        existing.proposals = req.proposals;
    } else {
        sets.push(StoredProposalSet {
            request_id: req.request_id,
            updated_ms: now_ms,
            proposals: req.proposals,
        });
    }
    sets.sort_by_key(|s| std::cmp::Reverse(s.updated_ms));
    save_proposal_sets_to_disk(&sets)
}

#[server]
pub async fn load_proposal_sets() -> Result<LoadProposalSetsResponse, ServerFnError> {
    let sets = STORED_PROPOSAL_SETS
        .lock()
        .map_err(|_| ServerFnError::new("proposal sets lock poisoned"))?;
    Ok(LoadProposalSetsResponse { sets: sets.clone() })
}

/// Query links optionally filtered by PDF page and/or code file path.
#[server]
pub async fn query_links(
    page: Option<u32>,
    code_file: Option<String>,
) -> Result<QueryLinksResponse, ServerFnError> {
    query_links_with_filters(QueryLinksRequest {
        page,
        rel_path: code_file,
        ..QueryLinksRequest::default()
    })
}

#[cfg(feature = "server")]
pub fn query_links_with_filters(
    req: QueryLinksRequest,
) -> Result<QueryLinksResponse, ServerFnError> {
    let links = LINKS
        .lock()
        .map_err(|_| ServerFnError::new("links lock poisoned"))?;
    let note_contains = req.note_contains.as_ref().map(|s| s.to_lowercase());
    let mut filtered: Vec<Link> = links
        .iter()
        .filter(|l| req.id.map_or(true, |id| l.id == id))
        .filter(|l| {
            req.page.map_or(true, |p| {
                anchor_is_paper_page(&l.a, p) || anchor_is_paper_page(&l.b, p)
            })
        })
        .filter(|l| {
            req.rel_path.as_deref().map_or(true, |p| {
                anchor_has_rel_path(&l.a, p) || anchor_has_rel_path(&l.b, p)
            })
        })
        .filter(|l| req.matches.map_or(true, |m| l.matches == m))
        .filter(|l| {
            note_contains
                .as_ref()
                .map_or(true, |needle| l.note.to_lowercase().contains(needle))
        })
        .filter(|l| link_matches_anchor_filter(l, &req))
        .cloned()
        .collect();

    let limit = req.limit.unwrap_or(200).min(1000);
    if filtered.len() > limit {
        filtered.truncate(limit);
    }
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
            rel_path: r.rel_path.clone().unwrap_or_default(),
            line_start: r.line_start.max(0) as usize,
            col_start: r.col_start.max(0) as usize,
            line_end: r.line_end.max(0) as usize,
            col_end: r.col_end.max(0) as usize,
            display_text: r.display_text.clone(),
        })),
        "Code" => Some(Anchor::Code(CodeAnchor {
            rel_path: r.rel_path.clone().unwrap_or_default(),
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

fn anchor_has_rel_path(anchor: &Anchor, rel_path: &str) -> bool {
    match anchor {
        Anchor::Code(a) => a.rel_path == rel_path,
        Anchor::Doc(a) => a.rel_path == rel_path,
        Anchor::Paper(_) => false,
    }
}

fn anchor_span(anchor: &Anchor) -> (usize, usize, usize, usize) {
    match anchor {
        Anchor::Paper(a) => (
            a.plaintext_line_start,
            a.plaintext_col_start,
            a.plaintext_line_end,
            a.plaintext_col_end,
        ),
        Anchor::Code(a) => (a.line_start, a.col_start, a.line_end, a.col_end),
        Anchor::Doc(a) => (a.line_start, a.col_start, a.line_end, a.col_end),
    }
}

fn span_start_key(span: (usize, usize, usize, usize)) -> (usize, usize) {
    (span.0, span.1)
}

fn span_end_key(span: (usize, usize, usize, usize)) -> (usize, usize) {
    (span.2, span.3)
}

fn spans_overlap(a: (usize, usize, usize, usize), b: (usize, usize, usize, usize)) -> bool {
    span_start_key(a) <= span_end_key(b) && span_start_key(b) <= span_end_key(a)
}

fn anchor_matches_query(anchor: &Anchor, req: &QueryLinksRequest) -> bool {
    if let Some(kind) = req.kind.as_deref() {
        let matches_kind = match kind {
            "Paper" => matches!(anchor, Anchor::Paper(_)),
            "Code" => matches!(anchor, Anchor::Code(_)),
            "Doc" => matches!(anchor, Anchor::Doc(_)),
            _ => false,
        };
        if !matches_kind {
            return false;
        }
    }

    if let Some(page) = req.page {
        match anchor {
            Anchor::Paper(a) if a.page == page => {}
            _ => return false,
        }
    }

    if let Some(rel_path) = req.rel_path.as_deref() {
        match anchor {
            Anchor::Code(a) if a.rel_path == rel_path => {}
            Anchor::Doc(a) if a.rel_path == rel_path => {}
            _ => return false,
        }
    }

    let has_any_span_filter = req.line_start.is_some()
        || req.col_start.is_some()
        || req.line_end.is_some()
        || req.col_end.is_some();
    if has_any_span_filter {
        let span = anchor_span(anchor);
        let query_span = (
            req.line_start.unwrap_or(span.0),
            req.col_start.unwrap_or(span.1),
            req.line_end.unwrap_or(span.2),
            req.col_end.unwrap_or(span.3),
        );
        if req.overlap.unwrap_or(false) {
            if !spans_overlap(span, query_span) {
                return false;
            }
        } else if span != query_span {
            return false;
        }
    }

    true
}

fn link_matches_anchor_filter(link: &Link, req: &QueryLinksRequest) -> bool {
    let has_anchor_filter = req.kind.is_some()
        || req.page.is_some()
        || req.rel_path.is_some()
        || req.line_start.is_some()
        || req.col_start.is_some()
        || req.line_end.is_some()
        || req.col_end.is_some();
    if !has_anchor_filter {
        return true;
    }

    anchor_matches_query(&link.a, req) || anchor_matches_query(&link.b, req)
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

#[cfg(feature = "server")]
fn proposal_sets_file_path() -> Result<std::path::PathBuf, ServerFnError> {
    use crate::config::load_result_paths;
    let cfg = load_result_paths();
    let base = std::path::PathBuf::from(&cfg.base_dir);
    std::fs::create_dir_all(&base)
        .map_err(|e| ServerFnError::new(format!("create results dir failed: {e}")))?;
    Ok(base.join("link_proposals.toml"))
}

#[cfg(feature = "server")]
#[derive(serde::Serialize, serde::Deserialize)]
struct ProposalSetsFile {
    #[serde(default)]
    sets: Vec<StoredProposalSet>,
}

#[cfg(feature = "server")]
fn load_proposal_sets_from_disk() -> Result<Vec<StoredProposalSet>, ServerFnError> {
    let path = proposal_sets_file_path()?;
    if !path.exists() {
        return Ok(Vec::new());
    }
    let raw = std::fs::read_to_string(&path)
        .map_err(|e| ServerFnError::new(format!("read proposal sets file failed: {e}")))?;
    let file: ProposalSetsFile = toml::from_str(&raw)
        .map_err(|e| ServerFnError::new(format!("parse proposal sets file failed: {e}")))?;
    Ok(file.sets)
}

#[cfg(feature = "server")]
fn save_proposal_sets_to_disk(sets: &[StoredProposalSet]) -> Result<(), ServerFnError> {
    let path = proposal_sets_file_path()?;
    let file = ProposalSetsFile {
        sets: sets.to_vec(),
    };
    let toml_str = toml::to_string_pretty(&file)
        .map_err(|e| ServerFnError::new(format!("serialize proposal sets failed: {e}")))?;
    std::fs::write(&path, toml_str)
        .map_err(|e| ServerFnError::new(format!("write proposal sets file failed: {e}")))
}
