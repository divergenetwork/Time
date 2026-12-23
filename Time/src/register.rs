//! `POST /register`: the registration, once, and what the tool asks of
//! the civilization.

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use diverge_sdk::civilization::key;
use diverge_sdk::container_proxy::inside::register::request::Request;
use diverge_sdk::container_proxy::inside::register::response::Response;
use diverge_sdk::shared::containers::request::Which;
use diverge_sdk::shared::permission::{Grant, agents};
use serde_json::{Value, json};

use crate::arguments::Arguments;
use crate::state::Shared;

/// What the tool asks of the civilization: to send a message to the agent
/// that has it, which is how a wakeup reaches it.
fn permissions() -> Vec<Grant> {
    vec![Grant::Agents(agents::Permission::Over { actions: vec![agents::Over::Message], within: agents::Within::Attached })]
}

/// The agent a registration says this Time is of. A Time is one agent's
/// own, which is what its image's scope, `instance`, makes every tool of
/// it.
fn agent(request: &Request) -> Result<key::Agent, String> {
    match &request.which {
        Which::Owner(key::Owner::Agent(agent)) => Ok(agent.clone()),
        _ => Err("Time is one agent's own, and this registration names no agent as its owner".to_string()),
    }
}

/// `POST /register`. The rules:
///
/// 1. Arguments that are not [`Arguments`] are `400`, with why.
/// 2. A tool that is not one agent's own is `400`: see [`agent`].
/// 3. A second registration is `409`, whatever it carries.
/// 4. Otherwise `200`, with [`permissions`]. A tool declares no tools.
pub async fn register(State(state): State<Shared>, Json(request): Json<Request>) -> Result<(StatusCode, Json<Response>), (StatusCode, Json<Value>)> {
    // Rule 1.
    serde_json::from_value::<Arguments>(request.arguments.clone()).map_err(|error| (StatusCode::BAD_REQUEST, Json(json!({ "kind": "arguments", "error": error.to_string() }))))?;
    // Rule 2.
    let agent = agent(&request).map_err(|why| (StatusCode::BAD_REQUEST, Json(json!({ "kind": "owner", "error": why }))))?;
    // Rule 3.
    if state.agent.set(agent).is_err() {
        return Err((StatusCode::CONFLICT, Json(json!({ "kind": "registered", "error": "already registered, and it never changes" }))));
    }
    state.changed.notify_one();
    // Rule 4.
    Ok((StatusCode::OK, Json(Response { dependencies: Vec::new(), permissions: permissions() })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tool_asks_to_tell_its_agent_and_nothing_else() {
        assert_eq!(serde_json::to_value(permissions()).expect("the grants are JSON"), json!([{ "agents": { "actions": ["message"], "within": "attached" } }]));
    }

    fn registration(which: Value) -> Request {
        let mut request = json!({ "arguments": {}, "template": "77aa", "image": { "digest": "sha256:0000000000000000000000000000000000000000000000000000000000000000", "references": [] }, "kind": "tool" });
        request.as_object_mut().expect("an object").extend(which.as_object().expect("an object").clone());
        serde_json::from_value(request).expect("a registration")
    }

    #[test]
    fn a_time_is_one_agents_own() {
        let helper = json!({ "template": "9f2c", "index": 2, "name": "helper" });
        let agent = agent(&registration(json!({ "owner": { "agent": helper } }))).expect("an agent's");
        assert_eq!((agent.template.as_str(), agent.index), ("9f2c", 2));
        assert!(super::agent(&registration(json!({ "owner": "template" }))).expect_err("no agent's").contains("names no agent"));
    }
}
