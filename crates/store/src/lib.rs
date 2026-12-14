use std::path::Path;

use hop_policy::MachineName;
use hop_wakeup::{Admitted, RateLimit, RateLimited, UnixMillis, WakeId, WakeText, Wakeup};
use rusqlite::{Connection, OptionalExtension, Row, TransactionBehavior, params};

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS outbox (
    id TEXT NOT NULL,
    recipient TEXT NOT NULL,
    text TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    attempts INTEGER NOT NULL DEFAULT 0,
    next_attempt_at INTEGER NOT NULL,
    delivered_at INTEGER,
    PRIMARY KEY (id, recipient)
);
CREATE INDEX IF NOT EXISTS outbox_created_at ON outbox (created_at);
CREATE TABLE IF NOT EXISTS inbox (
    id TEXT NOT NULL,
    sender TEXT NOT NULL,
    text TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    received_at INTEGER NOT NULL,
    shown_at INTEGER,
    clicked_at INTEGER,
    PRIMARY KEY (id, sender)
);
CREATE INDEX IF NOT EXISTS inbox_received_at ON inbox (sender, received_at);
";

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("the local wake-up store failed: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("the local wake-up store holds a record this version cannot read: {0}")]
    Corrupt(String),
    #[error(transparent)]
    RateLimited(#[from] RateLimited),
    #[error("a wake-up needs at least one recipient")]
    NoRecipients,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pending {
    pub wakeup: Wakeup,
    pub recipient: MachineName,
    pub attempts: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Received {
    New,
    Duplicate,
    Busy(RateLimited),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InboxEntry {
    pub wakeup: Wakeup,
    pub sender: MachineName,
    pub received_at: UnixMillis,
    pub shown_at: Option<UnixMillis>,
    pub clicked_at: Option<UnixMillis>,
}

pub struct Store {
    connection: Connection,
}

fn millis(value: UnixMillis) -> i64 {
    i64::try_from(value.0).unwrap_or(i64::MAX)
}

fn from_millis(value: i64) -> UnixMillis {
    UnixMillis(u64::try_from(value).unwrap_or(0))
}

impl Store {
    pub fn open(path: &Path) -> Result<Store, StoreError> {
        let connection = Connection::open(path)?;
        connection.pragma_update(None, "journal_mode", "WAL")?;
        connection.pragma_update(None, "synchronous", "FULL")?;
        connection.busy_timeout(std::time::Duration::from_secs(5))?;
        connection.execute_batch(SCHEMA)?;
        Ok(Store { connection })
    }

    pub fn enqueue(
        &mut self,
        text: WakeText,
        recipients: &[MachineName],
        now: UnixMillis,
    ) -> Result<Wakeup, StoreError> {
        if recipients.is_empty() {
            return Err(StoreError::NoRecipients);
        }
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let history = sent_since(
            &transaction,
            now.saturating_sub(RateLimit::WAKEUP.window_millis()),
        )?;
        let admitted = Admitted::admit(text, &history, now)?;
        let wakeup = admitted.wakeup().clone();
        recipients.iter().try_for_each(|recipient| {
            transaction
                .execute(
                    "INSERT INTO outbox (id, recipient, text, created_at, next_attempt_at) VALUES (?1, ?2, ?3, ?4, ?4)",
                    params![wakeup.id.to_string(), recipient.as_str(), wakeup.text.as_str(), millis(now)],
                )
                .map(|_| ())
        })?;
        transaction.commit()?;
        Ok(wakeup)
    }

    pub fn due(&self, now: UnixMillis) -> Result<Vec<Pending>, StoreError> {
        self.pending_where(
            "delivered_at IS NULL AND next_attempt_at <= ?1",
            millis(now),
        )
    }

    pub fn undelivered(&self) -> Result<Vec<Pending>, StoreError> {
        self.due(UnixMillis(u64::MAX))
    }

    fn pending_where(&self, condition: &str, value: i64) -> Result<Vec<Pending>, StoreError> {
        let sql = format!(
            "SELECT id, recipient, text, created_at, attempts FROM outbox WHERE {condition} ORDER BY created_at, id"
        );
        let mut statement = self.connection.prepare(&sql)?;
        let rows = statement.query_map(params![value], read_pending_row)?;
        rows.map(|row| row.map_err(StoreError::from).and_then(pending_from_row))
            .collect()
    }

    pub fn mark_delivered(
        &self,
        id: WakeId,
        recipient: &MachineName,
        now: UnixMillis,
    ) -> Result<Option<UnixMillis>, StoreError> {
        let created_at: Option<i64> = self
            .connection
            .query_row(
                "UPDATE outbox SET delivered_at = ?3 WHERE id = ?1 AND recipient = ?2 AND delivered_at IS NULL RETURNING created_at",
                params![id.to_string(), recipient.as_str(), millis(now)],
                |row| row.get(0),
            )
            .optional()?;
        Ok(created_at.map(from_millis))
    }

    pub fn defer(
        &self,
        id: WakeId,
        recipient: &MachineName,
        until: UnixMillis,
    ) -> Result<(), StoreError> {
        self.connection.execute(
            "UPDATE outbox SET attempts = attempts + 1, next_attempt_at = ?3 WHERE id = ?1 AND recipient = ?2",
            params![id.to_string(), recipient.as_str(), millis(until)],
        )?;
        Ok(())
    }

    pub fn make_due(&self, recipient: &MachineName, now: UnixMillis) -> Result<(), StoreError> {
        self.connection.execute(
            "UPDATE outbox SET next_attempt_at = ?2 WHERE recipient = ?1 AND delivered_at IS NULL AND next_attempt_at > ?2",
            params![recipient.as_str(), millis(now)],
        )?;
        Ok(())
    }

    pub fn receive(
        &mut self,
        sender: &MachineName,
        wakeup: &Wakeup,
        now: UnixMillis,
    ) -> Result<Received, StoreError> {
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let known: Option<i64> = transaction
            .query_row(
                "SELECT 1 FROM inbox WHERE id = ?1 AND sender = ?2",
                params![wakeup.id.to_string(), sender.as_str()],
                |row| row.get(0),
            )
            .optional()?;
        if known.is_some() {
            return Ok(Received::Duplicate);
        }
        let history = received_since(
            &transaction,
            sender,
            now.saturating_sub(RateLimit::WAKEUP.window_millis()),
        )?;
        if let Err(limited) = RateLimit::WAKEUP.check(&history, now) {
            return Ok(Received::Busy(limited));
        }
        transaction.execute(
            "INSERT INTO inbox (id, sender, text, created_at, received_at) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                wakeup.id.to_string(),
                sender.as_str(),
                wakeup.text.as_str(),
                millis(wakeup.created_at),
                millis(now)
            ],
        )?;
        transaction.commit()?;
        Ok(Received::New)
    }

    pub fn inbox(&self) -> Result<Vec<InboxEntry>, StoreError> {
        self.inbox_where("1 = 1")
    }

    pub fn unshown(&self) -> Result<Vec<InboxEntry>, StoreError> {
        self.inbox_where("shown_at IS NULL")
    }

    fn inbox_where(&self, condition: &str) -> Result<Vec<InboxEntry>, StoreError> {
        let sql = format!(
            "SELECT id, sender, text, created_at, received_at, shown_at, clicked_at FROM inbox WHERE {condition} ORDER BY received_at, id"
        );
        let mut statement = self.connection.prepare(&sql)?;
        let rows = statement.query_map([], read_inbox_row)?;
        rows.map(|row| row.map_err(StoreError::from).and_then(inbox_from_row))
            .collect()
    }

    pub fn mark_shown(
        &self,
        id: WakeId,
        sender: &MachineName,
        now: UnixMillis,
    ) -> Result<(), StoreError> {
        self.connection.execute(
            "UPDATE inbox SET shown_at = ?3 WHERE id = ?1 AND sender = ?2 AND shown_at IS NULL",
            params![id.to_string(), sender.as_str(), millis(now)],
        )?;
        Ok(())
    }

    pub fn mark_clicked(
        &self,
        id: WakeId,
        sender: &MachineName,
        now: UnixMillis,
    ) -> Result<(), StoreError> {
        self.connection.execute(
            "UPDATE inbox SET clicked_at = ?3 WHERE id = ?1 AND sender = ?2 AND clicked_at IS NULL",
            params![id.to_string(), sender.as_str(), millis(now)],
        )?;
        Ok(())
    }
}

fn sent_since(connection: &Connection, since: UnixMillis) -> Result<Vec<UnixMillis>, StoreError> {
    let mut statement = connection.prepare(
        "SELECT created_at FROM outbox WHERE created_at >= ?1 GROUP BY id ORDER BY created_at",
    )?;
    let rows = statement.query_map(params![millis(since)], |row| row.get::<_, i64>(0))?;
    rows.map(|row| row.map(from_millis).map_err(StoreError::from))
        .collect()
}

fn received_since(
    connection: &Connection,
    sender: &MachineName,
    since: UnixMillis,
) -> Result<Vec<UnixMillis>, StoreError> {
    let mut statement = connection.prepare(
        "SELECT received_at FROM inbox WHERE sender = ?1 AND received_at >= ?2 ORDER BY received_at",
    )?;
    let rows = statement.query_map(params![sender.as_str(), millis(since)], |row| {
        row.get::<_, i64>(0)
    })?;
    rows.map(|row| row.map(from_millis).map_err(StoreError::from))
        .collect()
}

type PendingRow = (String, String, String, i64, i64);

fn read_pending_row(row: &Row<'_>) -> rusqlite::Result<PendingRow> {
    Ok((
        row.get(0)?,
        row.get(1)?,
        row.get(2)?,
        row.get(3)?,
        row.get(4)?,
    ))
}

fn pending_from_row(
    (id, recipient, text, created_at, attempts): PendingRow,
) -> Result<Pending, StoreError> {
    Ok(Pending {
        wakeup: wakeup_from_columns(&id, &text, created_at)?,
        recipient: MachineName::parse(&recipient)
            .map_err(|e| StoreError::Corrupt(e.to_string()))?,
        attempts: u32::try_from(attempts).unwrap_or(u32::MAX),
    })
}

type InboxRow = (String, String, String, i64, i64, Option<i64>, Option<i64>);

fn read_inbox_row(row: &Row<'_>) -> rusqlite::Result<InboxRow> {
    Ok((
        row.get(0)?,
        row.get(1)?,
        row.get(2)?,
        row.get(3)?,
        row.get(4)?,
        row.get(5)?,
        row.get(6)?,
    ))
}

fn inbox_from_row(
    (id, sender, text, created_at, received_at, shown_at, clicked_at): InboxRow,
) -> Result<InboxEntry, StoreError> {
    Ok(InboxEntry {
        wakeup: wakeup_from_columns(&id, &text, created_at)?,
        sender: MachineName::parse(&sender).map_err(|e| StoreError::Corrupt(e.to_string()))?,
        received_at: from_millis(received_at),
        shown_at: shown_at.map(from_millis),
        clicked_at: clicked_at.map(from_millis),
    })
}

fn wakeup_from_columns(id: &str, text: &str, created_at: i64) -> Result<Wakeup, StoreError> {
    Ok(Wakeup {
        id: WakeId::parse(id).ok_or_else(|| StoreError::Corrupt(format!("wake-up id {id:?}")))?,
        text: WakeText::parse(text).map_err(|e| StoreError::Corrupt(e.to_string()))?,
        created_at: from_millis(created_at),
    })
}
