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
    pub async fn tell(&self, client: &Client, agent: &key::Agent, text: &str) -> Result<(), String> {
        let request = message::client::request::Frame {
            agent: reference::Agent::TemplateIndex { template: agent.template.clone(), index: agent.index },
            message: message::client::request::Message::Chat { content: vec![ContentBlock::text(text)] },
            watch: None,
            justification: Some(WHY.to_string()),
            relay: None,
        };
        let handle = self.handle(client).await?;
        match message::client::execute::execute(&handle, &request).await {
            Ok(message::server::response::Frame::Delivered) => Ok(()),
            Ok(other) => Err(format!("the message was not delivered: {}", serde_json::to_string(&other).unwrap_or_default())),
            Err(error) => {
                *self.handle.lock().await = None;
                Err(format!("the civilization could not be asked: {error}"))
            }
        }
    }
}
