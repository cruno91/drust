use std::collections::BTreeSet;

/// Paths of pages that the site serves itself, with parts like `{id}` or
/// `{*rest}`. Content and views cannot use a path that one of them matches,
/// because the page of the site would be shown instead.
///
/// It matches the way the web server does, so `/weather/{city}` holds
/// `/weather/paris`.
#[derive(Clone, Default)]
pub struct ReservedPaths {
    router: matchit::Router<()>,
    inserted: BTreeSet<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PathError {
    /// Another path matches some of the same addresses.
    #[error("the path `{0}` overlaps with another one")]
    Conflict(String),
    #[error("`{0}` is not a valid path")]
    Invalid(String),
}

impl ReservedPaths {
    pub fn new<T: AsRef<str>>(paths: impl IntoIterator<Item = T>) -> Result<Self, PathError> {
        let mut all = Self::default();
        for path in paths {
            // Pages with other methods can share a path.
            if !all.inserted.contains(path.as_ref()) {
                all.insert(path.as_ref())?;
            }
        }
        Ok(all)
    }

    /// Fails if a path is already there, as well as if it overlaps with one.
    pub fn insert(&mut self, path: &str) -> Result<(), PathError> {
        if self.inserted.contains(path) {
            return Err(PathError::Conflict(path.to_owned()));
        }
        self.router.insert(path, ()).map_err(|error| match error {
            matchit::InsertError::Conflict { .. } => PathError::Conflict(path.to_owned()),
            _ => PathError::Invalid(path.to_owned()),
        })?;
        self.inserted.insert(path.to_owned());
        Ok(())
    }

    pub fn contains(&self, path: &str) -> bool {
        self.router.at(path).is_ok()
    }

    pub fn is_empty(&self) -> bool {
        self.inserted.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_parameters_and_refuses_overlaps() {
        let mut paths = ReservedPaths::new(["/weather", "/w/{city}", "/f/{*rest}"]).unwrap();
        assert!(paths.contains("/weather") && paths.contains("/w/paris"));
        assert!(paths.contains("/f/a/b"));
        assert!(!paths.contains("/w") && !paths.contains("/weather/x"));
        assert!(paths.insert("/weather").is_err());
        assert!(ReservedPaths::new(["/a", "/a"]).is_ok());
        assert_eq!(
            paths.insert("/w/{town}"),
            Err(PathError::Conflict("/w/{town}".into()))
        );
        assert!(matches!(paths.insert("/x/{id"), Err(PathError::Invalid(_))));
    }
}
