//! The civilization, as the tool reaches it: one connection, kept, and
//! the one thing asked of it, a chat message to the agent Time is of.

use diverge_sdk::civilization::endpoints::agents::message;
use diverge_sdk::civilization::{key, reference};
use diverge_sdk::container_proxy::inside::Client;
use diverge_sdk::wire::client::handle::Handle;
use rmcp::model::ContentBlock;
use tokio::sync::Mutex;

/// Why Time makes its one request, as each says.
const WHY: &str = "Waking the agent with a wakeup it set for itself in Time";

/// Why a message was not delivered.
#[derive(Debug, Clone, PartialEq)]
pub enum Failure {
    /// The civilization's answer is no: Time is not let message the agent,
    /// or its image takes no such message. It is not asked again.
    Refused(String),
    /// Anything else, the authorizer giving no answer included.
    Failed(String),
}

/// Whether the message was delivered, by the civilization's answer.
fn delivered(answer: message::server::response::Frame) -> Result<(), Failure> {
    use message::server::response::Frame;
    let said = || serde_json::to_string(&answer).unwrap_or_default();
    match &answer {
        Frame::Delivered => Ok(()),
        Frame::Unauthorized => Err(Failure::Refused("not authorized to message this agent".to_string())),
        Frame::UnauthorizedWithMessage(why) => Err(Failure::Refused(format!("not authorized to message this agent: {why}"))),
        Frame::NoChat | Frame::UnsupportedModalities(_) => Err(Failure::Refused(format!("this agent takes no such message: {}", said()))),
        _ => Err(Failure::Failed(format!("the message was not delivered: {}", said()))),
    }
}

/// The connection to the civilization: dialled on first use, and again
/// when an ask finds it gone.
#[derive(Default)]
pub struct Civilization {
    handle: Mutex<Option<Handle>>,
}

impl Civilization {
    /// The connection held, or a new one dialled.
    async fn handle(&self, client: &Client) -> Result<Handle, String> {
        let mut held = self.handle.lock().await;
        if let Some(handle) = held.as_ref() {
            return Ok(handle.clone());
        }
        let handle = client.civilization().await.map_err(|error| format!("the civilization could not be reached: {error}"))?;
        *held = Some(handle.clone());
        Ok(handle)
    }

    /// Send `agent` `text` as a chat message, unwatched: `Ok` once the
    /// civilization says its program has it, which may be a whole start
    /// away. A connection found gone is forgotten.
    pub async fn tell(&self, client: &Client, agent: &key::Agent, text: &str) -> Result<(), Failure> {
        let request = message::client::request::Frame {
            agent: reference::Agent::TemplateIndex { template: agent.template.clone(), index: agent.index },
            message: message::client::request::Message::Chat { content: vec![ContentBlock::text(text)] },
            watch: None,
            justification: Some(WHY.to_string()),
            relay: None,
        };
        let handle = self.handle(client).await.map_err(Failure::Failed)?;
        match message::client::execute::execute(&handle, &request).await {
            Ok(answer) => delivered(answer),
            Err(error) => {
                *self.handle.lock().await = None;
                Err(Failure::Failed(format!("the civilization could not be asked: {error}")))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use message::server::response::Frame;

    use super::*;

    #[test]
    fn a_clean_refusal_is_told_from_a_failure() {
        assert_eq!(delivered(Frame::Delivered), Ok(()));
        assert!(matches!(delivered(Frame::Unauthorized), Err(Failure::Refused(_))));
        assert!(matches!(delivered(Frame::UnauthorizedWithMessage("not at night".into())), Err(Failure::Refused(why)) if why.contains("not at night")));
        assert!(matches!(delivered(Frame::NoChat), Err(Failure::Refused(_))));
        let error = || serde_json::from_value(serde_json::json!("down")).expect("an error");
        assert!(matches!(delivered(Frame::UnauthorizedWithError(error())), Err(Failure::Failed(_))));
        assert!(matches!(delivered(Frame::Error(error())), Err(Failure::Failed(_))));
    }
}
