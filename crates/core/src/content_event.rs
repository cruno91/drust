//! What happened to content, for modules that react to it.
//!
//! Saving or deleting content writes an event to the job queue in the same
//! transaction, so a rolled-back change emits nothing and a committed one
//! cannot lose its event. A module reacts by returning a [`ContentSubscriber`]
//! from `Module::content_subscribers`.

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

use crate::{EntityId, Plugin};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ContentEventKind {
    /// The first save. Read `live` and the API for the state it was saved in.
    Created,
    /// Saved again, without going live or leaving the live state.
    Updated,
    Published,
    Unpublished,
    Deleted,
}

impl ContentEventKind {
    pub const ALL: [Self; 5] = [
        Self::Created,
        Self::Updated,
        Self::Published,
        Self::Unpublished,
        Self::Deleted,
    ];

    /// The name that people and receivers see, such as `content.published`.
    pub fn name(self) -> &'static str {
        match self {
            Self::Created => "content.created",
            Self::Updated => "content.updated",
            Self::Published => "content.published",
            Self::Unpublished => "content.unpublished",
            Self::Deleted => "content.deleted",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.name() == name)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContentEvent {
    pub kind: ContentEventKind,
    pub entity: EntityId,
    pub uuid: String,
    pub content_type: String,
    /// The revision that was saved. `None` when the content was deleted.
    pub revision: Option<i64>,
    /// False when the save is a draft that waits beside the live version.
    pub live: bool,
    /// The ID of the person who did it, if it was a person.
    pub actor: Option<i64>,
    /// When, as an RFC 3339 time in UTC.
    pub at: String,
}

impl ContentEvent {
    /// An event that happened now.
    pub fn now(
        kind: ContentEventKind,
        entity: EntityId,
        uuid: String,
        content_type: String,
        revision: Option<i64>,
        live: bool,
        actor: Option<i64>,
    ) -> Self {
        Self {
            kind,
            entity,
            uuid,
            content_type,
            revision,
            live,
            actor,
            at: OffsetDateTime::now_utc()
                .format(&Rfc3339)
                .unwrap_or_default(),
        }
    }
}

/// Why a subscriber could not handle an event. The event is tried again later.
#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct SubscriberError(pub String);

/// Reacts to content events. Its `id` names the jobs it gets, so two
/// subscribers cannot have the same one. Each subscriber is tried again on its
/// own, so a failing one never keeps another from its events. Events are not
/// batched: a bulk change gives one event per item.
#[async_trait]
pub trait ContentSubscriber: Plugin {
    /// Cheap and without the database. Events that it refuses make no job.
    fn wants(&self, event: &ContentEvent) -> bool;

    async fn handle(&self, event: &ContentEvent) -> Result<(), SubscriberError>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_kind_is_found_by_its_name() {
        for kind in ContentEventKind::ALL {
            assert_eq!(ContentEventKind::from_name(kind.name()), Some(kind));
        }
        assert_eq!(ContentEventKind::from_name("content.moved"), None);
    }

    #[test]
    fn events_are_stamped_with_a_utc_time() {
        let event = ContentEvent::now(
            ContentEventKind::Created,
            EntityId(1),
            "u".into(),
            "page".into(),
            Some(2),
            true,
            None,
        );
        assert!(event.at.ends_with('Z'), "{}", event.at);
    }
}
