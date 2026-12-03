use std::{collections::HashSet, time::Duration};

/// What a cached value depends on, and how long it may be kept.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CacheMetadata {
    /// Data the value was built from, such as `node:5`.
    pub tags: HashSet<String>,
    /// Request properties the value varies by, such as `user.permissions`.
    pub contexts: Vec<String>,
    /// `None` keeps the value until one of its tags is invalidated.
    pub max_age: Option<Duration>,
}

impl CacheMetadata {
    pub fn uncacheable() -> Self {
        Self::default().with_max_age(Duration::ZERO)
    }

    #[must_use]
    pub fn with_tag(mut self, tag: impl Into<String>) -> Self {
        self.tags.insert(tag.into());
        self
    }

    #[must_use]
    pub fn with_context(mut self, context: impl Into<String>) -> Self {
        self.contexts.push(context.into());
        self.normalize_contexts();
        self
    }

    #[must_use]
    pub fn with_max_age(mut self, max_age: Duration) -> Self {
        self.max_age = Some(max_age);
        self
    }

    pub fn is_cacheable(&self) -> bool {
        self.max_age != Some(Duration::ZERO)
    }

    /// Combines the dependencies of two values, keeping the shorter lifetime.
    #[must_use]
    pub fn merge(mut self, other: Self) -> Self {
        self.tags.extend(other.tags);
        self.contexts.extend(other.contexts);
        self.normalize_contexts();
        self.max_age = match (self.max_age, other.max_age) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        self
    }

    fn normalize_contexts(&mut self) {
        self.contexts.sort_unstable();
        self.contexts.dedup();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merge_unions_dependencies() {
        let a = CacheMetadata::default()
            .with_tag("node:1")
            .with_context("url");
        let b = CacheMetadata::default()
            .with_tag("node:2")
            .with_context("url")
            .with_context("user.permissions");
        let merged = a.merge(b);
        assert_eq!(merged.tags.len(), 2);
        assert_eq!(merged.contexts, ["url", "user.permissions"]);
    }

    #[test]
    fn merge_keeps_the_shortest_lifetime() {
        let permanent = CacheMetadata::default();
        let minute = CacheMetadata::default().with_max_age(Duration::from_secs(60));
        assert_eq!(
            permanent.clone().merge(minute.clone()).max_age,
            minute.max_age
        );
        assert_eq!(
            minute.clone().merge(permanent.clone()).max_age,
            minute.max_age
        );
        assert_eq!(permanent.clone().merge(permanent).max_age, None);
        assert!(!minute.merge(CacheMetadata::uncacheable()).is_cacheable());
    }
}
