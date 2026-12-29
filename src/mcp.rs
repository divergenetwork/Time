//! The MCP server at `/mcp`: the tools an agent calls.
//!
//! To add a tool: a parameters type, an entry in [`NAMES`] and in
//! [`all`], and an arm in [`answer`].

use std::sync::Arc;

use chrono::Utc;
use rmcp::model::{CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, Implementation, JsonObject, ListToolsResult, PaginatedRequestParams, ServerCapabilities, ServerConfig, Tool};
use rmcp::service::RequestContext;
use rmcp::{ErrorData, RoleServer, ServerHandler};
use schemars::JsonSchema;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::NAME;
use crate::clock;
use crate::paging;
use crate::state::Shared;
use crate::store::{self, MOST, Wakeup};

/// Every tool's name, in the order they are listed.
pub const NAMES: [&str; 6] = ["now", "convert", "duration", "wakeup", "list_wakeups", "cancel_wakeup"];

/// The longest a note is, in characters.
pub const NOTE: usize = 1000;

/// What `now` takes.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Now {
    /// A time zone to say the time in too, as the IANA database names
    /// it: `America/Chicago`.
    #[serde(default)]
    pub zone: Option<String>,
}

/// What `convert` takes.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Convert {
    /// ISO 8601, `2026-12-24T09:00:00-06:00`, or in `from` without the
    /// offset; or a duration from now, ISO 8601 or Prometheus, `PT15M` or
    /// `15m`, `P2D` or `2d`.
    pub time: String,
    /// The zone of a `time` without an offset, as `America/Chicago`: `UTC`
    /// where absent.
    #[serde(default)]
    pub from: Option<String>,
    /// The zone to say the time in: `UTC` where absent.
    #[serde(default)]
    pub to: Option<String>,
}

/// What `duration` takes.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Between {
    /// The first time: ISO 8601, `2026-12-24T09:00:00-06:00`, or in `zone`
    /// without the offset; or a duration from now, ISO 8601 or Prometheus,
    /// `PT15M` or `15m`, `P2D` or `2d`.
    pub from: String,
    /// The second time, as `from`.
    pub to: String,
    /// The zone of times without an offset, as `America/Chicago`: `UTC`
    /// where absent.
    #[serde(default)]
    pub zone: Option<String>,
}

/// What `wakeup` takes.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Wake {
    /// ISO 8601, `2026-12-24T09:00:00-06:00`, or in `zone` without the
    /// offset; or a duration from now, ISO 8601 or Prometheus, `PT15M` or
    /// `15m`, `P2D` or `2d`. Required without `cron`, and to come; with
    /// `cron`, when it starts firing: now where absent.
    #[serde(default)]
    pub at: Option<String>,
    /// The zone of `cron`, of an `at` without an offset, and of the times
    /// it says, as `America/Chicago`: `UTC` where absent.
    #[serde(default)]
    pub zone: Option<String>,
    /// What it says when it fires: 1 to 1000 characters.
    #[schemars(length(min = 1, max = 1000))]
    pub note: String,
    /// A cron expression to fire on, from `at` on: five fields, minute
    /// hour day month weekday, as `0 9 * * 1-5`, or six with seconds
    /// first. It fires at most once a minute. Absent, it fires once.
    #[serde(default)]
    pub cron: Option<String>,
    /// How many times it fires on its `cron`, and then is gone; until it
    /// is cancelled where absent. Only with `cron`.
    #[serde(default)]
    #[schemars(range(min = 1))]
    pub count: Option<u64>,
}

/// What `list_wakeups` takes.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct List {
    /// How many to answer: 1 to 1000, 100 where absent.
    #[serde(default)]
    pub count: Option<usize>,
    /// Those after this id.
    #[serde(default)]
    pub after: Option<i64>,
    /// Those before this id; without `after`, the last `count` before
    /// it.
    #[serde(default)]
    pub before: Option<i64>,
}

/// What `cancel_wakeup` takes.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Cancel {
    /// The wakeup's id.
    pub id: i64,
}

/// Every tool, as `tools/list` states them.
pub fn all() -> Vec<Tool> {
    vec![
        tool::<Now>("now", "The time now: `utc`, in ISO 8601, `unix`, in seconds, and, where `zone` is given, `local`, the time there with its offset."),
        tool::<Convert>("convert", "Say a time in another zone: `utc`, `unix`, and `local`, in the zone `to`."),
        tool::<Between>("duration", "The duration from one time to another: `seconds`, negative where `to` is before `from`, and `duration`, in ISO 8601 with no sign."),
        tool::<Wake>(
            "wakeup",
            "Wake this agent with a chat message between <Time> and </Time> that says the wakeup's id and its note, and starts the agent if it is not running. Without `cron`, it fires once, at `at`. With `cron`, a cron expression read in `zone`, it fires on it from `at` on, or from now, `count` times or until it is cancelled, at most once a minute, and each message says when the next is. Answers its `id` and its `next` firing. At most 100 wakeups are kept at once.",
        ),
        tool::<List>("list_wakeups", "This agent's wakeups, by id, a page at a time: each one's `id`, `note`, `zone` and `next` firing, its `at`, and its `cron` and `remaining` firings where it has them. `refused` is why its last message was refused, where it was; one with no `next` fires no more. `more_before` and `more_after` say whether there are more."),
        tool::<Cancel>("cancel_wakeup", "Cancel a wakeup by its id: it fires no more."),
    ]
}

/// A wakeup, as it is listed.
fn listed(wakeup: &Wakeup) -> Value {
    let zone = clock::zone(Some(&wakeup.zone)).unwrap_or(chrono_tz::Tz::UTC);
    let mut value = json!({ "id": wakeup.id, "note": wakeup.note, "zone": wakeup.zone });
    if !wakeup.over {
        value["next"] = json!(clock::local(wakeup.next, zone));
    }
    if let Some(why) = &wakeup.refused {
        value["refused"] = json!(why);
    }
    if let Some(at) = wakeup.at {
        value["at"] = json!(clock::local(at, zone));
    }
    if let Some(cron) = &wakeup.cron {
        value["cron"] = json!(cron);
    }
    if let Some(remaining) = wakeup.remaining {
        value["remaining"] = json!(remaining);
    }
    value
}

/// A note, checked.
fn note(note: &str) -> Result<(), String> {
    match note.chars().count() {
        0 => Err("`note` is what the wakeup says, and it is empty".to_string()),
        length if length > NOTE => Err(format!("`note` is {NOTE} characters at most, and is {length}")),
        _ => Ok(()),
    }
}

/// A wakeup kept, or why not.
fn kept(id: Option<i64>) -> Result<i64, String> {
    id.ok_or_else(|| format!("this agent has {MOST} wakeups, which is the most: cancel one first"))
}

/// Do what the tool `name` does with `arguments`.
async fn answer(state: &Shared, name: &str, arguments: JsonObject) -> Result<Value, String> {
    let now = Utc::now();
    match name {
        "now" => {
            let Now { zone } = parameters(arguments)?;
            let mut value = json!({ "utc": clock::utc(now), "unix": now.timestamp() });
            if let Some(zone) = zone {
                value["local"] = json!(clock::local(now, clock::zone(Some(&zone))?));
                value["zone"] = json!(zone);
            }
            Ok(value)
        }
        "convert" => {
            let Convert { time, from, to } = parameters(arguments)?;
            let at = clock::instant(&time, clock::zone(from.as_deref())?, now)?;
            let to = clock::zone(to.as_deref())?;
            Ok(json!({ "utc": clock::utc(at), "unix": at.timestamp(), "local": clock::local(at, to), "zone": to.name() }))
        }
        "duration" => {
            let Between { from, to, zone } = parameters(arguments)?;
            let zone = clock::zone(zone.as_deref())?;
            // Both from the one now, so that `0s` to `15m` is fifteen minutes.
            let (from, to) = (clock::instant(&from, zone, now)?, clock::instant(&to, zone, now)?);
            let seconds = (to - from).num_seconds();
            Ok(json!({ "seconds": seconds, "duration": clock::duration(from, to, zone), "from": clock::utc(from), "to": clock::utc(to) }))
        }
        "wakeup" => {
            let Wake { at, zone, note: said, cron, count } = parameters(arguments)?;
            note(&said)?;
            let zone = clock::zone(zone.as_deref())?;
            let at = at.map(|at| clock::instant(&at, zone, now)).transpose()?;
            let pool = state.store.instance(&state.client).await?;
            let (cron, remaining, next) = match (cron, count) {
                (None, Some(_)) => return Err("`count` is how many times a wakeup fires on its `cron`, and there is no `cron`".to_string()),
                (None, None) => {
                    let at = at.ok_or("`at` is when the wakeup fires, and is required without `cron`")?;
                    if at <= now {
                        return Err(format!("{} has passed: a wakeup is for an instant to come", clock::utc(at)));
                    }
                    (None, None, at)
                }
                (Some(cron), count) => {
                    let parsed = clock::schedule(&cron, zone, now)?;
                    // From `at` on, and never before now: its first firing is at `at` or after.
                    let from = at.map_or(now, |at| at.max(now)) - chrono::Duration::seconds(1);
                    let next = clock::next(&parsed, zone, from.max(now)).ok_or_else(|| format!("{cron:?} never fires from then on"))?;
                    let remaining = count.map(|count| i64::try_from(count).unwrap_or(i64::MAX));
                    (Some(cron.trim().to_string()), remaining, next)
                }
            };
            let id = kept(store::add(pool, &said, at, cron.as_deref(), remaining, zone.name(), next).await?)?;
            state.changed.notify_one();
            Ok(json!({ "id": id, "next": clock::local(next, zone) }))
        }
        "list_wakeups" => {
            let List { count, after, before } = parameters(arguments)?;
            let count = paging::count(count)?;
            let pool = state.store.instance(&state.client).await?;
            let page = paging::page(store::all(pool).await?, |wakeup| wakeup.id, after.as_ref(), before.as_ref(), count);
            Ok(json!({ "wakeups": page.items.iter().map(listed).collect::<Vec<_>>(), "more_before": page.more_before, "more_after": page.more_after }))
        }
        "cancel_wakeup" => {
            let Cancel { id } = parameters(arguments)?;
            let pool = state.store.instance(&state.client).await?;
            if !store::remove(pool, id).await? {
                return Err(format!("there is no wakeup or schedule {id}: it was cancelled, it fired once already, or there never was one"));
            }
            state.changed.notify_one();
            Ok(json!({ "cancelled": id }))
        }
        _ => Err(format!("there is no tool named {name}")),
    }
}

/// Call the tool `name` with `arguments`. A tool's own failure is its
/// error result, for the agent to read.
async fn call(state: &Shared, name: &str, arguments: JsonObject) -> CallToolResult {
    match answer(state, name, arguments).await {
        Ok(value) => CallToolResult::structured(value),
        Err(why) => CallToolResult::error(vec![ContentBlock::text(why)]),
    }
}

/// A tool, its input schema the JSON Schema of its parameters.
fn tool<P: JsonSchema>(name: &'static str, description: &'static str) -> Tool {
    let schema = serde_json::to_value(schemars::schema_for!(P)).ok().and_then(|value| value.as_object().cloned()).unwrap_or_default();
    Tool::new(name, description, Arc::new(schema))
}

/// The call's arguments, read as the tool's parameters.
fn parameters<P: DeserializeOwned>(arguments: JsonObject) -> Result<P, String> {
    serde_json::from_value(Value::Object(arguments)).map_err(|error| format!("the parameters are not what this tool takes: {error}"))
}

/// The MCP server: one for each session the proxy opens, all sharing
/// the container's state.
#[derive(Clone)]
pub struct Server(pub Shared);

impl ServerHandler for Server {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build()).with_server_info(Implementation::new(NAME, env!("CARGO_PKG_VERSION")))
    }

    async fn list_tools(&self, _request: Option<PaginatedRequestParams>, _context: RequestContext<RoleServer>) -> Result<ListToolsResult, ErrorData> {
        Ok(ListToolsResult::with_all_items(all()))
    }

    async fn call_tool(&self, request: CallToolRequestParams, _context: RequestContext<RoleServer>) -> Result<CallToolResponse, ErrorData> {
        if !NAMES.contains(&request.name.as_ref()) {
            return Err(ErrorData::invalid_params(format!("there is no tool named {}", request.name), None));
        }
        Ok(CallToolResponse::from(call(&self.0, &request.name, request.arguments.clone().unwrap_or_default()).await))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_name_is_a_tool_and_no_description_breaks_a_line() {
        let all = all();
        assert_eq!(all.iter().map(|tool| tool.name.as_ref()).collect::<Vec<_>>(), NAMES);
        for tool in &all {
            let description = tool.description.as_deref().unwrap_or_default();
            assert!(!description.is_empty() && !description.contains('\n') && !description.contains("  "), "{}", tool.name);
        }
    }

    /// An agent knows the forms of a time from the schema alone, and each
    /// form stated is read.
    #[test]
    fn a_time_states_the_forms_it_is_read_in() {
        for (name, parameter) in [("convert", "time"), ("duration", "from"), ("wakeup", "at")] {
            let all = all();
            let schema = &all.iter().find(|tool| tool.name == name).expect("the tool").input_schema;
            let said = schema["properties"][parameter]["description"].as_str().expect("a description");
            for form in ["2026-12-24T09:00:00-06:00", "PT15M", "15m", "P2D", "2d"] {
                assert!(said.contains(&format!("`{form}`")), "{name} {parameter}: {form}");
                clock::instant(form, chrono_tz::Tz::UTC, Utc::now()).expect(form);
            }
            assert!(said.contains("ISO 8601") && said.contains("Prometheus"), "{name} {parameter}");
        }
    }

    #[test]
    fn a_note_is_one_to_a_thousand_characters() {
        assert!(note("").is_err() && note(&"a".repeat(NOTE + 1)).is_err() && note("ok").is_ok());
    }
}
