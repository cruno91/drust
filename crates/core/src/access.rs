use crate::CacheMetadata;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccessResult {
    Allowed,
    /// No opinion. Access is denied unless another check allows it.
    Neutral,
    /// Denied, whatever any other check says.
    Forbidden,
}

/// An access decision and what it depends on.
#[must_use]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Access {
    pub result: AccessResult,
    /// Why access was not granted.
    pub reason: Option<String>,
    pub cache: CacheMetadata,
}

impl Access {
    pub fn allowed() -> Self {
        Self::new(AccessResult::Allowed, None)
    }

    pub fn neutral(reason: impl Into<String>) -> Self {
        Self::new(AccessResult::Neutral, Some(reason.into()))
    }

    pub fn forbidden(reason: impl Into<String>) -> Self {
        Self::new(AccessResult::Forbidden, Some(reason.into()))
    }

    fn new(result: AccessResult, reason: Option<String>) -> Self {
        Self {
            result,
            reason,
            cache: CacheMetadata::default(),
        }
    }

    /// Adds to what this decision depends on.
    pub fn with_cache(mut self, cache: CacheMetadata) -> Self {
        self.cache = self.cache.merge(cache);
        self
    }

    pub fn is_allowed(&self) -> bool {
        self.result == AccessResult::Allowed
    }

    pub fn is_forbidden(&self) -> bool {
        self.result == AccessResult::Forbidden
    }

    /// Allowed if either check allows it and neither forbids it.
    pub fn or(self, other: Self) -> Self {
        let allowed = self.is_allowed() || other.is_allowed();
        self.combine(other, allowed)
    }

    /// Allowed only if both checks allow it.
    pub fn and(self, other: Self) -> Self {
        let allowed = self.is_allowed() && other.is_allowed();
        self.combine(other, allowed)
    }

    fn combine(self, other: Self, allowed: bool) -> Self {
        // A forbidden check settles the outcome alone, so only its own
        // dependencies matter. Otherwise either check could later become
        // forbidden, and the outcome depends on both.
        match (self.is_forbidden(), other.is_forbidden()) {
            (true, true) if !self.cache.is_cacheable() => other,
            (true, _) => self,
            (false, true) => other,
            (false, false) => Self {
                result: if allowed {
                    AccessResult::Allowed
                } else {
                    AccessResult::Neutral
                },
                reason: if allowed {
                    None
                } else {
                    self.reason.or(other.reason)
                },
                cache: self.cache.merge(other.cache),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use AccessResult::{Allowed, Forbidden, Neutral};

    fn access(result: AccessResult) -> Access {
        Access::new(result, None)
    }

    #[test]
    fn truth_tables() {
        for (a, b, or, and) in [
            (Allowed, Allowed, Allowed, Allowed),
            (Allowed, Neutral, Allowed, Neutral),
            (Allowed, Forbidden, Forbidden, Forbidden),
            (Neutral, Neutral, Neutral, Neutral),
            (Neutral, Forbidden, Forbidden, Forbidden),
            (Forbidden, Forbidden, Forbidden, Forbidden),
        ] {
            for (a, b) in [(a, b), (b, a)] {
                assert_eq!(access(a).or(access(b)).result, or, "{a:?} or {b:?}");
                assert_eq!(access(a).and(access(b)).result, and, "{a:?} and {b:?}");
            }
        }
    }

    #[test]
    fn allowed_result_depends_on_both_checks() {
        let per_role = CacheMetadata::default().with_context("user.permissions");
        let result = Access::allowed().or(Access::allowed().with_cache(per_role.clone()));
        assert_eq!(result.cache, per_role);
    }

    #[test]
    fn forbidden_result_depends_only_on_the_forbidding_check() {
        let volatile = Access::allowed().with_cache(CacheMetadata::uncacheable());
        let result = volatile.or(Access::forbidden("archived"));
        assert!(result.cache.is_cacheable());
        assert_eq!(result.reason.as_deref(), Some("archived"));
    }

    #[test]
    fn two_forbidden_checks_prefer_the_cacheable_one() {
        let volatile = Access::forbidden("a").with_cache(CacheMetadata::uncacheable());
        assert!(
            volatile
                .clone()
                .and(Access::forbidden("b"))
                .cache
                .is_cacheable()
        );
        assert!(Access::forbidden("b").and(volatile).cache.is_cacheable());
    }
}
