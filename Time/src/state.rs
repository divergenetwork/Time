//! What every door of the program shares.

use std::sync::{Arc, OnceLock};

use diverge_sdk::civilization::key;
use diverge_sdk::container_proxy::inside::Client;
use tokio::sync::Notify;

use crate::civilization::Civilization;
use crate::store::Store;

/// The container's own: its client of the proxy beside it, the
/// civilization it tells its agent through, its database, and the agent
/// it is of.
#[derive(Default)]
pub struct State {
    /// The proxy, as one client: the civilization and Postgres.
    pub client: Client,
    /// The civilization.
    pub civilization: Civilization,
    /// The wakeups.
    pub store: Store,
    /// The agent this Time is of, once it is registered.
    pub agent: OnceLock<key::Agent>,
    /// Told whenever the wakeups change, so that the next to fire is
    /// looked for again.
    pub changed: Notify,
}

/// The state, shared.
pub type Shared = Arc<State>;
