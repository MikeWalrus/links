use std::collections::BTreeSet;

#[derive(Clone, Debug)]
pub struct CodeTreeEntry {
    pub depth: usize,
    pub label: String,
    pub rel_path: Option<String>,
    pub is_dir: bool,
    pub dir_path: Option<String>,
}

pub fn build_code_tree_entries(
    files: &[String],
    collapsed_dirs: &BTreeSet<String>,
) -> Vec<CodeTreeEntry> {
    let mut entries = Vec::new();
    let mut seen_dirs = BTreeSet::new();
    let mut sorted_files = files.to_vec();
    sorted_files.sort();

    for file in &sorted_files {
        let parts: Vec<&str> = file.split('/').filter(|part| !part.is_empty()).collect();
        if parts.is_empty() {
            continue;
        }

        let mut dir_path = String::new();
        let mut parent_hidden = false;
        let mut hidden_by_collapsed_parent = false;
        for (depth, part) in parts[..parts.len() - 1].iter().enumerate() {
            if !dir_path.is_empty() {
                dir_path.push('/');
            }
            dir_path.push_str(part);

            if !parent_hidden && seen_dirs.insert(dir_path.clone()) {
                entries.push(CodeTreeEntry {
                    depth,
                    label: (*part).to_string(),
                    rel_path: None,
                    is_dir: true,
                    dir_path: Some(dir_path.clone()),
                });
            }

            if collapsed_dirs.contains(&dir_path) {
                hidden_by_collapsed_parent = true;
            }
            parent_hidden = parent_hidden || collapsed_dirs.contains(&dir_path);
        }

        if hidden_by_collapsed_parent {
            continue;
        }

        entries.push(CodeTreeEntry {
            depth: parts.len() - 1,
            label: parts[parts.len() - 1].to_string(),
            rel_path: Some(file.clone()),
            is_dir: false,
            dir_path: None,
        });
    }

    entries
}

pub fn all_dir_paths_from_files(files: &[String]) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for file in files {
        let parts: Vec<&str> = file.split('/').filter(|part| !part.is_empty()).collect();
        if parts.len() < 2 {
            continue;
        }
        let mut dir_path = String::new();
        for part in &parts[..parts.len() - 1] {
            if !dir_path.is_empty() {
                dir_path.push('/');
            }
            dir_path.push_str(part);
            out.insert(dir_path.clone());
        }
    }
    out
}
