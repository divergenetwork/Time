//! Time: the tool an agent tells the time with, and is woken by, once
//! or on a schedule.
//!
//! The program is an HTTP server on the container's loopback, at the
//! port [`diverge_sdk::container_proxy::inside::port()`] names, and
//! the proxy the provider puts beside it is its only caller:
//!
//! | path | what it is | where |
//! |---|---|---|
//! | `POST /register` | the registration, once | [`register`] |
//! | `/mcp` | the MCP server: the tools its agent calls | [`mcp`] |
//!
//! Beside them, for as long as the container runs, the wakeups fire:
//! [`wakeups`]. The image is eager, so it runs for as long as its agent
//! has it, and a wakeup fires on time whether the agent runs or not.
//!
//! `--schema` prints the JSON Schema of the arguments it takes, which
//! is the `schema` of the image's `.diverge/DIVERGE.md`.
//!
//! # Listening first
//!
//! The proxy sends the registration once, the moment the container
//! starts, and a program that is not listening then has failed to
//! start. So the program listens before anything else.

mod arguments;
mod civilization;
mod clock;
mod mcp;
mod paging;
mod register;
mod state;
mod store;
mod wakeups;

use std::io::Write as _;
use std::sync::Arc;

use rmcp::transport::streamable_http_server::session::local::LocalSessionManager;
use rmcp::transport::{StreamableHttpServerConfig, StreamableHttpService};

use crate::arguments::Arguments;
use crate::state::State;

/// The image's name, as its MCP server states it. The same as `name`
/// in `.diverge/DIVERGE.md`.
const NAME: &str = "time";

/// The program: the server, or on `--schema`, the schema.
fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    match arguments.as_slice() {
        [] => {}
        ["--schema"] => return schema(),
        _ => {
            let _ = writeln!(std::io::stderr(), "usage: {NAME} [--schema]");
            std::process::exit(2);
        }
    }
    let runtime = tokio::runtime::Builder::new_multi_thread().enable_all().build().expect("the runtime could not be built");
    runtime.block_on(serve());
}

/// `--schema`: the JSON Schema of [`Arguments`] on stdout.
fn schema() {
    let text = serde_json::to_string_pretty(&schemars::schema_for!(Arguments)).expect("the schema is JSON");
    if let Err(error) = writeln!(std::io::stdout(), "{text}") {
        let _ = writeln!(std::io::stderr(), "{error}");
        std::process::exit(1);
    }
}

/// The server, for the container's life, bound on the loopback, and the
/// wakeups beside it.
async fn serve() {
    let state = Arc::new(State::default());
    tokio::spawn(wakeups::run(state.clone()));
    // No MCP session ends for being idle, and none for being slow to
    // begin: the proxy keeps one session for as long as it needs it.
    let mut sessions = LocalSessionManager::default();
    sessions.session_config.keep_alive = None;
    sessions.session_config.init_timeout = None;
    let served = state.clone();
    let mcp = StreamableHttpService::new(move || Ok(mcp::Server(served.clone())), Arc::new(sessions), StreamableHttpServerConfig::default());
    let app = axum::Router::new().route("/register", axum::routing::post(register::register)).nest_service("/mcp", mcp).with_state(state);
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", diverge_sdk::container_proxy::inside::port())).await.expect("the port could not be bound");
    axum::serve(listener, app).await.expect("the server stopped unexpectedly");
}

#[cfg(test)]
mod tests {
    use diverge_sdk::shared::containers::info::Document;

    use super::*;

    /// The image's `.diverge/DIVERGE.md` is one Diverge accepts, and
    /// says what the program says: its type, its name, and the schema
    /// of its arguments; and that each agent has a Time of its own,
    /// which runs for as long as its agent has it.
    #[test]
    fn the_document_agrees_with_the_program() {
        let document = Document::parse(include_str!("../.diverge/DIVERGE.md"), false).expect("the document is valid");
        let document = serde_json::to_value(&document).expect("the document is JSON");
        assert_eq!(document["type"], "tool");
        assert_eq!(document["name"], NAME);
        assert_eq!(document["schema"], serde_json::to_value(schemars::schema_for!(Arguments)).expect("the schema is JSON"));
        assert_eq!((document["scope"].clone(), document["mode"].clone()), (serde_json::json!("instance"), serde_json::json!("eager")));
    }
}
