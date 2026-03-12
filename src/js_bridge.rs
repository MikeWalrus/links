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

    #[wasm_bindgen(catch, js_name = setLinkPdfCharHighlights)]
    pub fn js_set_link_pdf_char_highlights(highlights_json: String) -> Result<(), JsValue>;

    #[wasm_bindgen(js_name = clearLinkHighlights)]
    pub fn js_clear_link_highlights();

    #[wasm_bindgen(catch, js_name = applyCodeLinkHighlights)]
    pub fn js_apply_code_link_highlights(highlights_json: String) -> Result<(), JsValue>;

    #[wasm_bindgen(js_name = clearCodeLinkHighlights)]
    pub fn js_clear_code_link_highlights();

    #[wasm_bindgen(js_name = getLinkAnchorRects)]
    pub fn js_get_link_anchor_rects() -> String;

    #[wasm_bindgen(js_name = setupSplineTooltip)]
    pub fn js_setup_spline_tooltip(overlay_id: String, tooltip_id: String);

    #[wasm_bindgen(catch, js_name = setAgentTaskIndicators)]
    pub fn js_set_agent_task_indicators(json: String) -> Result<(), JsValue>;

    #[wasm_bindgen(catch, js_name = getDocClickContext)]
    pub fn js_get_doc_click_context(pre_id: String) -> Result<JsValue, JsValue>;

    #[wasm_bindgen(catch, js_name = applyDocLinkHighlights)]
    pub fn js_apply_doc_link_highlights(json: String) -> Result<(), JsValue>;

    #[wasm_bindgen(js_name = clearDocLinkHighlights)]
    pub fn js_clear_doc_link_highlights();

    #[wasm_bindgen(catch, js_name = setDocTaskIndicators)]
    pub fn js_set_doc_task_indicators(json: String) -> Result<(), JsValue>;

    #[wasm_bindgen(catch, js_name = setDocAgentHighlight)]
    pub fn js_set_doc_agent_highlight(line_start: usize, line_end: usize) -> Result<(), JsValue>;
}
