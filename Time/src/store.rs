//! What is kept, in the tool's database: the agent's wakeups.
//!
//! The proxy beside the program serves it Postgres on the loopback, in
//! three scopes. One is used here: **`Instance`**, this Time's alone,
//! which goes with the agent it is of.
//!
//! The rules:
//!
//! 1. **A wakeup is a note and when it fires**: once, at an instant; or
//!    on a cron expression read in a zone, from an instant on, and as
//!    many times as its `remaining` says, or until it is cancelled where
//!    it says none. Its `next` is when it fires next.
//! 2. **A wakeup is known by its id**, which the database draws and
//!    never draws again.
//! 3. **An agent has at most [`MOST`] wakeups**, of both kinds: one
//!    more is refused, in the one statement that counts them.
//! 4. **A wakeup is kept until it is cancelled, or has fired its last.**

use chrono::{DateTime, Utc};
use diverge_sdk::container_proxy::inside::{Client, Scope};
use serde::Serialize;
use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;
use tokio::sync::OnceCell;

/// How many wakeups an agent has at most: rule 3.
pub const MOST: i64 = 100;

/// The wakeups: rules 1 and 2. One with no cron fires once, at `at`; one
/// with a cron fires from `at` on, and only one with a cron counts its
/// firings.
pub const WAKEUPS: &str = "create table if not exists wakeups (id bigint generated always as identity primary key, note text not null, at timestamptz, cron text, zone text not null, next timestamptz not null, remaining bigint, created timestamptz not null default now(), check (at is not null or cron is not null), check (remaining is null or (cron is not null and remaining > 0)))";

/// A wakeup: rule 1.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Wakeup {
    /// Its id: rule 2.
    pub id: i64,
    /// What it says when it fires.
    pub note: String,
    /// When it fires, where it has no cron; when its cron starts, where
    /// it has one and it was given.
    pub at: Option<DateTime<Utc>>,
    /// Its cron expression, where it fires on one.
    pub cron: Option<String>,
    /// How many more times it fires, where it was given a count.
    pub remaining: Option<i64>,
    /// The zone it was read in.
    pub zone: String,
    /// When it fires next.
    pub next: DateTime<Utc>,
}

/// What a database's failure says.
pub fn failed(error: sqlx::Error) -> String {
    format!("the database could not be used: {error}")
}

/// The pool, made and its table ensured on first use. A failure leaves
/// nothing behind, so the next use tries again.
#[derive(Default)]
pub struct Store {
    instance: OnceCell<PgPool>,
}

impl Store {
    /// This instance's database.
    pub async fn instance(&self, client: &Client) -> Result<&PgPool, String> {
        self.instance
            .get_or_try_init(|| async {
                let pool = PgPoolOptions::new().max_connections(4).connect(&client.postgres_url(Scope::Instance)).await?;
                sqlx::query(WAKEUPS).execute(&pool).await?;
                Ok::<_, sqlx::Error>(pool)
            })
            .await
            .map_err(failed)
    }
}

/// A row, as a wakeup.
type Row = (i64, String, Option<DateTime<Utc>>, Option<String>, Option<i64>, String, DateTime<Utc>);

fn wakeup((id, note, at, cron, remaining, zone, next): Row) -> Wakeup {
    Wakeup { id, note, at, cron, remaining, zone, next }
}

/// Keep a wakeup, and say its id: rules 2 and 3. `None` where the agent
/// has [`MOST`] already.
pub async fn add(pool: &PgPool, note: &str, at: Option<DateTime<Utc>>, cron: Option<&str>, remaining: Option<i64>, zone: &str, next: DateTime<Utc>) -> Result<Option<i64>, String> {
    sqlx::query_scalar("insert into wakeups (note, at, cron, remaining, zone, next) select $1, $2, $3, $4, $5, $6 where (select count(*) from wakeups) < $7 returning id")
        .bind(note)
        .bind(at)
        .bind(cron)
        .bind(remaining)
        .bind(zone)
        .bind(next)
        .bind(MOST)
        .fetch_optional(pool)
        .await
        .map_err(failed)
}

/// Every wakeup, by id.
pub async fn all(pool: &PgPool) -> Result<Vec<Wakeup>, String> {
    let rows: Vec<Row> = sqlx::query_as("select id, note, at, cron, remaining, zone, next from wakeups order by id").fetch_all(pool).await.map_err(failed)?;
    Ok(rows.into_iter().map(wakeup).collect())
}

/// Every wakeup due at `now`, the soonest first.
pub async fn due(pool: &PgPool, now: DateTime<Utc>) -> Result<Vec<Wakeup>, String> {
    let rows: Vec<Row> = sqlx::query_as("select id, note, at, cron, remaining, zone, next from wakeups where next <= $1 order by next, id").bind(now).fetch_all(pool).await.map_err(failed)?;
    Ok(rows.into_iter().map(wakeup).collect())
}

/// When the soonest wakeup fires, where there is one.
pub async fn soonest(pool: &PgPool) -> Result<Option<DateTime<Utc>>, String> {
    sqlx::query_scalar("select min(next) from wakeups").fetch_one(pool).await.map_err(failed)
}

/// It fired on its cron: it fires next at `next`, one time fewer where it
/// counts its firings.
pub async fn advance(pool: &PgPool, id: i64, next: DateTime<Utc>) -> Result<(), String> {
    sqlx::query("update wakeups set next = $2, remaining = remaining - 1 where id = $1").bind(id).bind(next).execute(pool).await.map_err(failed)?;
    Ok(())
}

/// The wakeup `id`, kept no longer: rule 4. Whether there was one.
pub async fn remove(pool: &PgPool, id: i64) -> Result<bool, String> {
    let removed = sqlx::query("delete from wakeups where id = $1").bind(id).execute(pool).await.map_err(failed)?;
    Ok(removed.rows_affected() > 0)
}
