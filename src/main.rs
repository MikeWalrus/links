mod agent_chat;
mod app;
mod cli;
mod code_tree;
mod config;
mod js_bridge;
mod paper_code_links;
mod server;
mod styles;
mod task_specs;
mod text;
mod types;
mod util;

#[cfg(feature = "server")]
fn main() {
    if let Some(exit_code) = crate::cli::maybe_run_sandbox_shell() {
        std::process::exit(exit_code);
    }

    dioxus::server::serve(|| async {
        use dioxus::server::{axum, DioxusRouterExt, ServeConfig};

        let app = axum::Router::new()
            .route(
                "/ws/agent/{session_id}",
                axum::routing::get(crate::server::ws_agent_events),
            )
            .serve_dioxus_application(ServeConfig::new(), crate::app::App);

        Ok(app)
    });
}

#[cfg(not(feature = "server"))]
fn main() {
    dioxus::launch(crate::app::App);
}
