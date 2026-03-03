use wasm_bindgen::JsValue;

pub fn js_error_message(err: &JsValue) -> String {
    if let Some(s) = err.as_string() {
        return s;
    }
    if let Ok(s) = js_sys::JSON::stringify(err) {
        if let Some(s) = s.as_string() {
            return s;
        }
    }
    format!("{err:?}")
}

pub fn language_for_path(path: &str) -> &'static str {
    let ext = std::path::Path::new(path)
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();

    match ext.as_str() {
        "rs" => "rust",
        "c" | "h" => "c",
        "cpp" | "cc" | "cxx" | "hpp" | "hh" | "hxx" => "cpp",
        "js" | "mjs" | "cjs" => "javascript",
        "ts" => "typescript",
        "py" => "python",
        "toml" => "toml",
        "json" => "json",
        "md" => "markdown",
        "sh" | "bash" => "bash",
        _ => "plaintext",
    }
}

pub fn short_path_label(path: &str) -> String {
    let p = std::path::Path::new(path);
    if let Some(name) = p.file_name().and_then(|s| s.to_str()) {
        name.to_string()
    } else {
        path.to_string()
    }
}

pub fn now_ms() -> u64 {
    js_sys::Date::now() as u64
}

pub fn elapsed_ms(start: u64, end: u64) -> u64 {
    end.saturating_sub(start)
}
