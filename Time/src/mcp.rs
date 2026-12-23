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
pub const NAMES: [&str; 8] = ["now", "convert", "duration", "wake_at", "schedule", "preview_schedule", "list_wakeups", "cancel_wakeup"];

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
    /// The time: RFC 3339, as `2026-12-24T09:00:00-06:00`, or words, as
    /// `next Tuesday 9am` or `in 3 hours`.
    pub time: String,
    /// The zone words are read in: `UTC` where absent.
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
    /// The first time, as `convert` reads one.
    pub from: String,
    /// The second time, as `convert` reads one.
    pub to: String,
    /// The zone words are read in: `UTC` where absent.
    #[serde(default)]
    pub zone: Option<String>,
}

/// What `wake_at` takes.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WakeAt {
    /// When: an instant to come, as `convert` reads one.
    pub at: String,
    /// The zone words are read in, and the wakeup says its time in:
    /// `UTC` where absent.
    #[serde(default)]
    pub zone: Option<String>,
    /// What the wakeup says when it comes: 1 to 1000 characters.
    #[schemars(length(min = 1, max = 1000))]
    pub note: String,
}

/// What `schedule` takes.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Schedule {
    /// The cron expression: five fields, minute hour day month weekday,
    /// as `0 9 * * 1-5`, or six with seconds first. It fires at most once
    /// a minute.
    pub cron: String,
    /// The zone the expression is read in: `UTC` where absent.
    #[serde(default)]
    pub zone: Option<String>,
    /// What each firing says: 1 to 1000 characters.
    #[schemars(length(min = 1, max = 1000))]
    pub note: String,
}

/// What `preview_schedule` takes.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Preview {
    /// The cron expression, as `schedule` takes one.
    pub cron: String,
    /// The zone the expression is read in: `UTC` where absent.
    #[serde(default)]
    pub zone: Option<String>,
    /// How many firings to answer: 1 to 1000, 100 where absent.
    #[serde(default)]
    pub count: Option<usize>,
    /// Firings after this time, as `convert` reads one: now where both
    /// `after` and `before` are absent.
    #[serde(default)]
    pub after: Option<String>,
    /// Firings before this time; without `after`, the last `count`
    /// before it.
    #[serde(default)]
    pub before: Option<String>,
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
    /// The wakeup's or the schedule's id.
    pub id: i64,
}

/// Every tool, as `tools/list` states them.
pub fn all() -> Vec<Tool> {
    vec![
        tool::<Now>("now", "The time now: `utc`, in RFC 3339, `unix`, in seconds, and, where `zone` is given, `local`, the time there with its offset."),
        tool::<Convert>("convert", "Read a time, RFC 3339 or words such as `next Tuesday 9am` or `in 3 hours`, and say it: `utc`, `unix`, and `local`, in the zone `to`. Words are read in the zone `from`, from now."),
        tool::<Between>("duration", "The duration from one time to another: `seconds`, negative where `to` is before `from`, and `words`, such as `3 days, 4 hours and 5 seconds`."),
        tool::<WakeAt>(
            "wake_at",
            "Wake this agent once, at an instant to come, with a chat message between <Time> and </Time> that says the wakeup's id and its note. It starts the agent if it is not running. Answers the wakeup's `id` and when it fires. At most 100 wakeups and schedules are kept at once.",
        ),
        tool::<Schedule>(
            "schedule",
            "Wake this agent on a schedule: a cron expression read in a zone, so `0 9 * * 1-5` is nine each weekday morning there. Each firing is a chat message between <Time> and </Time> that says the schedule's id, its note, and when the next firing is. It fires at most once a minute, and until it is cancelled. Answers its `id` and its `next` firing.",
        ),
        tool::<Preview>("preview_schedule", "The firings of a cron expression, to check one before scheduling it: `firings`, each in `utc` and `local`, a page at a time. `more_before` and `more_after` say whether there are more."),
        tool::<List>("list_wakeups", "This agent's wakeups and schedules, by id, a page at a time: each one's `id`, `note`, `zone`, `next` firing, and its `at` or its `cron`. `more_before` and `more_after` say whether there are more."),
        tool::<Cancel>("cancel_wakeup", "Cancel a wakeup or a schedule by its id: it fires no more."),
    ]
}

/// A time read in `zone`, and the time now.
fn read(text: &str, zone: Option<&str>) -> Result<(chrono::DateTime<Utc>, chrono_tz::Tz), String> {
    let zone = clock::zone(zone)?;
    Ok((clock::instant(text, zone, Utc::now())?, zone))
}

/// A wakeup, as it is listed.
fn listed(wakeup: &Wakeup) -> Value {
    let zone = clock::zone(Some(&wakeup.zone)).unwrap_or(chrono_tz::Tz::UTC);
    let mut value = json!({ "id": wakeup.id, "note": wakeup.note, "zone": wakeup.zone, "next": clock::local(wakeup.next, zone) });
    match (&wakeup.cron, wakeup.at) {
        (Some(cron), _) => value["cron"] = json!(cron),
        (None, Some(at)) => value["at"] = json!(clock::local(at, zone)),
        (None, None) => {}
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
    id.ok_or_else(|| format!("this agent has {MOST} wakeups and schedules, which is the most: cancel one first"))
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
            let (at, _) = read(&time, from.as_deref())?;
            let to = clock::zone(to.as_deref())?;
            Ok(json!({ "utc": clock::utc(at), "unix": at.timestamp(), "local": clock::local(at, to), "zone": to.name() }))
        }
        "duration" => {
            let Between { from, to, zone } = parameters(arguments)?;
            let ((from, _), (to, _)) = (read(&from, zone.as_deref())?, read(&to, zone.as_deref())?);
            let seconds = (to - from).num_seconds();
            Ok(json!({ "seconds": seconds, "words": clock::words(seconds), "from": clock::utc(from), "to": clock::utc(to) }))
        }
        "wake_at" => {
            let WakeAt { at, zone, note: said } = parameters(arguments)?;
            note(&said)?;
            let (at, zone) = read(&at, zone.as_deref())?;
            if at <= now {
                return Err(format!("{} has passed: a wakeup is for an instant to come", clock::utc(at)));
            }
            let pool = state.store.instance(&state.client).await?;
            let id = kept(store::add(pool, &said, Some(at), None, zone.name(), at).await?)?;
            state.changed.notify_one();
            Ok(json!({ "id": id, "at": clock::local(at, zone) }))
        }
        "schedule" => {
            let Schedule { cron, zone, note: said } = parameters(arguments)?;
            note(&said)?;
            let zone = clock::zone(zone.as_deref())?;
            let parsed = clock::schedule(&cron, zone, now)?;
            let next = clock::next(&parsed, zone, now).ok_or_else(|| format!("{cron:?} never fires from now on"))?;
            let pool = state.store.instance(&state.client).await?;
            let id = kept(store::add(pool, &said, None, Some(cron.trim()), zone.name(), next).await?)?;
            state.changed.notify_one();
            Ok(json!({ "id": id, "next": clock::local(next, zone) }))
        }
        "preview_schedule" => {
            let Preview { cron, zone, count, after, before } = parameters(arguments)?;
            let count = paging::count(count)?;
            let zone = clock::zone(zone.as_deref())?;
            let parsed = clock::schedule(&cron, zone, now)?;
            let after = after.map(|after| clock::instant(&after, zone, now)).transpose()?;
            let before = before.map(|before| clock::instant(&before, zone, now)).transpose()?;
            let window = clock::window(&parsed, zone, after, before, count, now);
            let firings: Vec<Value> = window.firings.iter().map(|at| json!({ "utc": clock::utc(*at), "local": clock::local(*at, zone) })).collect();
            Ok(json!({ "firings": firings, "more_before": window.more_before, "more_after": window.more_after }))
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

    #[test]
    fn a_note_is_one_to_a_thousand_characters() {
        assert!(note("").is_err() && note(&"a".repeat(NOTE + 1)).is_err() && note("ok").is_ok());
    }
}
