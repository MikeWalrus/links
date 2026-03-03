use js_sys::Function;
use wasm_bindgen::prelude::*;

#[wasm_bindgen(module = "/js/pdf_bridge.js")]
extern "C" {
    #[wasm_bindgen(catch, js_name = renderPdf)]
    pub async fn js_render_pdf(
        url: String,
        root_id: String,
        on_click: Function,
    ) -> Result<(), JsValue>;

    #[wasm_bindgen(js_name = setHighlightedTokenIndexes)]
    pub fn js_set_highlighted_token_indexes(page: u32, token_indexes: JsValue);

    #[wasm_bindgen(js_name = setAgentHighlightedTokenIndexes)]
    pub fn js_set_agent_highlighted_token_indexes(page: u32, token_indexes: JsValue);

    #[wasm_bindgen(js_name = setDebugMode)]
    pub fn js_set_debug_mode(enabled: bool);

    #[wasm_bindgen(catch, js_name = renderHighlightedCode)]
    pub async fn js_render_highlighted_code(
        code_id: String,
        code_text: String,
        language: String,
    ) -> Result<(), JsValue>;

    #[wasm_bindgen(catch, js_name = getResultsPayload)]
    pub fn js_get_results_payload() -> Result<JsValue, JsValue>;

    #[wasm_bindgen(catch, js_name = getSelectionLineColumns)]
    pub fn js_get_selection_line_columns(
        page: u32,
        token_start: usize,
        token_end: usize,
    ) -> Result<JsValue, JsValue>;

    #[wasm_bindgen(catch, js_name = resolveAgentSelectionToHighlights)]
    pub fn js_resolve_agent_selection_to_highlights(
        line_start: usize,
        col_start: usize,
        line_end: usize,
        col_end: usize,
        selected_text: String,
    ) -> Result<JsValue, JsValue>;

    #[wasm_bindgen(js_name = createPdfObjectUrl)]
    pub fn js_create_pdf_object_url(bytes: js_sys::Uint8Array) -> String;
}
