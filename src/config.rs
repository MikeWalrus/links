use std::collections::HashSet;
use std::path::PathBuf;

use dioxus::prelude::ServerFnError;
use serde::Deserialize;

#[derive(Clone, Debug, Deserialize)]
pub struct FileLocationsConfig {
    #[serde(default)]
    pub results: ResultPathsSection,
    #[serde(default)]
    pub paper: PaperSection,
    #[serde(default)]
    pub documentation: DocumentationSection,
    #[serde(default)]
    pub code: CodeSection,
    #[serde(default)]
    pub agent: AgentSection,
}

#[derive(Clone, Debug, Deserialize, Default)]
pub struct ResultPathsSection {
    #[serde(default = "default_result_base_dir")]
    pub base_dir: String,
    #[serde(default = "default_result_text_filename")]
    pub text_filename: String,
    #[serde(default = "default_result_index_filename")]
    pub index_filename: String,
    #[serde(default = "default_links_filename")]
    pub links_filename: String,
}

#[derive(Clone, Debug, Deserialize, Default)]
pub struct PaperSection {
    #[serde(default = "default_paper_path")]
    pub path: String,
}

#[derive(Clone, Debug, Deserialize, Default)]
pub struct DocumentationSection {
    #[serde(default)]
    pub paths: Vec<String>,
}

#[derive(Clone, Debug, Deserialize, Default)]
pub struct CodeSection {
    #[serde(default = "default_code_dir")]
    pub dir: String,
}

#[derive(Clone, Debug, Deserialize, Default)]
pub struct AgentSection {
    #[serde(default = "default_agent_provider")]
    pub provider: String,
    #[serde(default = "default_agent_model")]
    pub model: String,
    #[serde(default)]
    pub openai_api_base: Option<String>,
    #[serde(default)]
    pub basic_auth_username: Option<String>,
}

pub fn load_result_paths() -> ResultPathsSection {
    load_file_locations().0.results
}

pub fn load_agent_config() -> AgentSection {
    load_file_locations().0.agent
}

pub fn load_file_locations() -> (FileLocationsConfig, PathBuf) {
    let default = FileLocationsConfig {
        results: ResultPathsSection {
            base_dir: default_result_base_dir(),
            text_filename: default_result_text_filename(),
            index_filename: default_result_index_filename(),
            links_filename: default_links_filename(),
        },
        paper: PaperSection {
            path: default_paper_path(),
        },
        documentation: DocumentationSection {
            paths: vec![default_documentation_path()],
        },
        code: CodeSection {
            dir: default_code_dir(),
        },
        agent: AgentSection {
            provider: default_agent_provider(),
            model: default_agent_model(),
            openai_api_base: None,
            basic_auth_username: None,
        },
    };

    let cfg_path = PathBuf::from("links.toml");
    let raw = match std::fs::read_to_string(&cfg_path) {
        Ok(v) => v,
        Err(_) => return (default, cfg_path),
    };

    match toml::from_str::<FileLocationsConfig>(&raw) {
        Ok(cfg) => (cfg, cfg_path),
        Err(_) => (default, cfg_path),
    }
}

pub fn resolve_path_from_config_location(
    config_path: &std::path::Path,
    configured: &str,
) -> Result<PathBuf, ServerFnError> {
    let trimmed = configured.trim();
    if trimmed.is_empty() {
        return Err(ServerFnError::new("configured path is empty"));
    }

    let candidate = if let Some(stripped) = trimmed.strip_prefix("file://") {
        PathBuf::from(stripped)
    } else {
        PathBuf::from(trimmed)
    };

    let absolute = if candidate.is_absolute() {
        candidate
    } else {
        let base = config_path
            .parent()
            .unwrap_or_else(|| std::path::Path::new("."));
        base.join(candidate)
    };

    let canonical = absolute.canonicalize().map_err(|e| {
        ServerFnError::new(format!(
            "failed to resolve path '{}': {e}",
            absolute.display()
        ))
    })?;

    Ok(canonical)
}

pub fn build_sandbox_paths() -> Result<Vec<PathBuf>, ServerFnError> {
    let (cfg, cfg_path) = load_file_locations();
    let mut paths = Vec::new();
    let mut seen = HashSet::new();

    let mut push_unique = |path: PathBuf| {
        if seen.insert(path.clone()) {
            paths.push(path);
        }
    };

    let code_root = resolve_path_from_config_location(&cfg_path, &cfg.code.dir)?;
    push_unique(code_root);

    let paper_path = resolve_path_from_config_location(&cfg_path, &cfg.paper.path)?;
    push_unique(paper_path);

    for doc_path in cfg.documentation.paths.iter() {
        let resolved = resolve_path_from_config_location(&cfg_path, doc_path)?;
        push_unique(resolved);
    }

    let results_base = resolve_or_create_base_dir(&cfg_path, &cfg.results.base_dir)?;
    push_unique(results_base.join(&cfg.results.text_filename));

    Ok(paths)
}

pub fn resolve_or_create_base_dir(
    config_path: &std::path::Path,
    configured: &str,
) -> Result<PathBuf, ServerFnError> {
    let trimmed = configured.trim();
    if trimmed.is_empty() {
        return Err(ServerFnError::new("configured path is empty"));
    }

    let candidate = if let Some(stripped) = trimmed.strip_prefix("file://") {
        PathBuf::from(stripped)
    } else {
        PathBuf::from(trimmed)
    };

    let absolute = if candidate.is_absolute() {
        candidate
    } else {
        let base = config_path
            .parent()
            .unwrap_or_else(|| std::path::Path::new("."));
        base.join(candidate)
    };

    std::fs::create_dir_all(&absolute).map_err(|e| {
        ServerFnError::new(format!(
            "failed to create path '{}': {e}",
            absolute.display()
        ))
    })?;

    absolute.canonicalize().map_err(|e| {
        ServerFnError::new(format!(
            "failed to resolve path '{}': {e}",
            absolute.display()
        ))
    })
}

pub fn collect_files_recursively(
    root: &std::path::Path,
    dir: &std::path::Path,
    out: &mut Vec<String>,
) -> Result<(), ServerFnError> {
    let entries = std::fs::read_dir(dir).map_err(|e| {
        ServerFnError::new(format!("failed to read directory '{}': {e}", dir.display()))
    })?;
    for entry in entries {
        let entry = entry.map_err(|e| {
            ServerFnError::new(format!(
                "failed to read directory entry in '{}': {e}",
                dir.display()
            ))
        })?;
        let path = entry.path();
        let name = entry.file_name();
        if name.to_string_lossy().starts_with('.') {
            continue;
        }
        if path.is_dir() {
            collect_files_recursively(root, &path, out)?;
        } else if path.is_file() {
            let rel = path.strip_prefix(root).map_err(|e| {
                ServerFnError::new(format!("failed to relativize '{}': {e}", path.display()))
            })?;
            out.push(rel.to_string_lossy().replace('\\', "/"));
        }
    }
    Ok(())
}

pub fn collect_absolute_files_recursively(
    dir: &std::path::Path,
    out: &mut Vec<String>,
) -> Result<(), ServerFnError> {
    let entries = std::fs::read_dir(dir).map_err(|e| {
        ServerFnError::new(format!("failed to read directory '{}': {e}", dir.display()))
    })?;
    for entry in entries {
        let entry = entry.map_err(|e| {
            ServerFnError::new(format!(
                "failed to read directory entry in '{}': {e}",
                dir.display()
            ))
        })?;
        let path = entry.path();
        let name = entry.file_name();
        if name.to_string_lossy().starts_with('.') {
            continue;
        }
        if path.is_dir() {
            collect_absolute_files_recursively(&path, out)?;
        } else if path.is_file() {
            out.push(path.to_string_lossy().to_string());
        }
    }
    Ok(())
}

pub fn default_links_filename() -> String {
    "links.toml".to_string()
}

pub fn default_result_base_dir() -> String {
    "results".to_string()
}

pub fn default_result_text_filename() -> String {
    "paper.txt".to_string()
}

pub fn default_result_index_filename() -> String {
    "paper.index.json".to_string()
}

pub fn default_paper_path() -> String {
    "public/sample.pdf".to_string()
}

pub fn default_documentation_path() -> String {
    "README.md".to_string()
}

pub fn default_code_dir() -> String {
    "src".to_string()
}

pub fn default_agent_provider() -> String {
    "openrouter".to_string()
}

pub fn default_agent_model() -> String {
    "openrouter/free".to_string()
}
