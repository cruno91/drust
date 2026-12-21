use std::{
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

use serde::Serialize;
use serde_json::{Map, Value, json};
use sqlx::PgPool;
use tokio::sync::{mpsc, watch};
use tracing::{
    Event, Level, Subscriber,
    field::{Field, Visit},
};
use tracing_subscriber::{Layer, layer::Context};

use crate::Result;

/// Entries waiting to be written. More than this are dropped, so that a slow
/// database can never slow down requests.
const QUEUE: usize = 10_000;
const BATCH: usize = 200;
const FLUSH_EVERY: Duration = Duration::from_secs(1);
/// The target that marks events as worth keeping for administrators.
pub const AUDIT: &str = "audit";

struct Entry {
    level: &'static str,
    target: String,
    message: String,
    fields: Value,
}

/// Sends warnings, errors and audit events to the database, through a queue.
pub struct LogLayer {
    sender: mpsc::Sender<Entry>,
    dropped: Arc<AtomicU64>,
}

/// Writes what [`LogLayer`] collected. Start it once the database is connected.
pub struct LogWriter {
    receiver: mpsc::Receiver<Entry>,
    dropped: Arc<AtomicU64>,
}

/// Makes the layer and its writer. The layer can be installed before the
/// database is connected: entries wait in the queue until the writer runs.
pub fn log_layer() -> (LogLayer, LogWriter) {
    let (sender, receiver) = mpsc::channel(QUEUE);
    let dropped = Arc::new(AtomicU64::new(0));
    (
        LogLayer {
            sender,
            dropped: dropped.clone(),
        },
        LogWriter { receiver, dropped },
    )
}

fn is_kept(level: &Level, target: &str) -> bool {
    // The database driver's own warnings would be written by the writer,
    // which would produce more warnings.
    if target.starts_with("sqlx") {
        return false;
    }
    *level <= Level::WARN || (*level == Level::INFO && target == AUDIT)
}

const MAX_MESSAGE: usize = 2_000;
const MAX_VALUE: usize = 500;
const MAX_FIELDS: usize = 20;

/// Anyone can make the site log text of any size, so every piece is cut.
fn cut(text: &str, max: usize) -> String {
    match text.char_indices().nth(max) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text.to_owned(),
    }
}

#[derive(Default)]
struct Collect {
    message: String,
    fields: Map<String, Value>,
}

impl Collect {
    fn insert(&mut self, field: &Field, value: Value) {
        if self.fields.len() < MAX_FIELDS {
            self.fields.insert(field.name().into(), value);
        }
    }
}

impl Visit for Collect {
    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        self.record_str(field, &format!("{value:?}"));
    }
    fn record_str(&mut self, field: &Field, value: &str) {
        if field.name() == "message" {
            self.message = cut(value, MAX_MESSAGE);
        } else {
            self.insert(field, json!(cut(value, MAX_VALUE)));
        }
    }
    fn record_i64(&mut self, field: &Field, value: i64) {
        self.insert(field, json!(value));
    }
    fn record_u64(&mut self, field: &Field, value: u64) {
        self.insert(field, json!(value));
    }
    fn record_bool(&mut self, field: &Field, value: bool) {
        self.insert(field, json!(value));
    }
}

impl<S: Subscriber> Layer<S> for LogLayer {
    fn on_event(&self, event: &Event<'_>, _: Context<'_, S>) {
        let meta = event.metadata();
        if !is_kept(meta.level(), meta.target()) {
            return;
        }
        let mut collected = Collect::default();
        event.record(&mut collected);
        let entry = Entry {
            level: meta.level().as_str(),
            target: meta.target().to_owned(),
            message: collected.message,
            fields: Value::Object(collected.fields),
        };
        // Never waits: a full queue means the entry is lost, and counted.
        if self.sender.try_send(entry).is_err() {
            self.dropped.fetch_add(1, Ordering::Relaxed);
        }
    }
}

impl LogWriter {
    /// Writes entries in batches until `shutdown` changes, then writes what is
    /// left. Failures to write are printed, not logged, to avoid a loop.
    pub async fn run(mut self, db: PgPool, mut shutdown: watch::Receiver<bool>) {
        let mut batch = Vec::new();
        loop {
            let stopping = tokio::select! {
                () = self.fill(&mut batch) => false,
                _ = shutdown.changed() => true,
            };
            if stopping {
                while let Ok(entry) = self.receiver.try_recv() {
                    batch.push(entry);
                }
            }
            self.report_dropped(&mut batch);
            for chunk in batch.chunks(BATCH) {
                if let Err(error) = write(&db, chunk).await {
                    eprintln!("could not write the log to the database: {error}");
                }
            }
            batch.clear();
            if stopping {
                return;
            }
        }
    }

    /// Waits for an entry, then takes the ones that arrive in the next moment.
    async fn fill(&mut self, batch: &mut Vec<Entry>) {
        if let Some(entry) = self.receiver.recv().await {
            batch.push(entry);
        } else {
            // All layers are gone; wait for shutdown.
            std::future::pending::<()>().await;
        }
        tokio::time::sleep(FLUSH_EVERY).await;
        while batch.len() < QUEUE
            && let Ok(entry) = self.receiver.try_recv()
        {
            batch.push(entry);
        }
    }

    fn report_dropped(&self, batch: &mut Vec<Entry>) {
        let dropped = self.dropped.swap(0, Ordering::Relaxed);
        if dropped > 0 {
            batch.push(Entry {
                level: "WARN",
                target: "rustpal_system::log".into(),
                message: format!("{dropped} log entries were lost because the log was too busy"),
                fields: json!({ "dropped": dropped }),
            });
        }
    }
}

async fn write(db: &PgPool, entries: &[Entry]) -> Result<()> {
    let levels: Vec<_> = entries.iter().map(|e| e.level.to_owned()).collect();
    let targets: Vec<_> = entries.iter().map(|e| e.target.clone()).collect();
    let messages: Vec<_> = entries.iter().map(|e| e.message.clone()).collect();
    let fields: Vec<_> = entries.iter().map(|e| e.fields.clone()).collect();
    sqlx::query!(
        "INSERT INTO log_entries (level, target, message, fields)
        SELECT * FROM UNNEST($1::text[], $2::text[], $3::text[], $4::jsonb[])",
        &levels,
        &targets,
        &messages,
        &fields
    )
    .execute(db)
    .await?;
    Ok(())
}

/// One line of the log.
#[derive(Debug, Clone, Serialize)]
pub struct LogEntry {
    pub id: i64,
    /// UTC, as "2025-01-31 12:00:00".
    pub at: String,
    pub level: String,
    pub target: String,
    pub message: String,
    pub fields: Value,
}

pub const PAGE_SIZE: i64 = 50;

/// What the logs page asks for.
#[derive(Debug, Clone, Default)]
pub struct LogFilter {
    /// "error", "warn" or "info".
    pub level: Option<String>,
    pub search: Option<String>,
    /// Counting from 1.
    pub page: i64,
}

/// A page of the log, newest first, and whether there is a next page.
pub async fn entries(db: &PgPool, filter: &LogFilter) -> Result<(Vec<LogEntry>, bool)> {
    let offset = (filter.page.max(1) - 1).saturating_mul(PAGE_SIZE);
    let mut entries = sqlx::query_as!(
        LogEntry,
        r#"SELECT id, to_char(at AT TIME ZONE 'UTC', 'YYYY-MM-DD HH24:MI:SS') AS "at!",
            level, target, message, fields
        FROM log_entries
        WHERE ($1::text IS NULL OR level = upper($1))
            AND ($2::text IS NULL OR position(lower($2) in lower(message)) > 0)
        ORDER BY at DESC, id DESC
        LIMIT $3 OFFSET $4"#,
        filter.level,
        filter.search,
        PAGE_SIZE + 1,
        offset
    )
    .fetch_all(db)
    .await?;
    let more = entries.len() > usize::try_from(PAGE_SIZE).unwrap_or(50);
    entries.truncate(usize::try_from(PAGE_SIZE).unwrap_or(50));
    Ok((entries, more))
}
