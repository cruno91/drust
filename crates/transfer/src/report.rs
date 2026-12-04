use std::fmt;

/// What an import does, or would do.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Report {
    pub added: Vec<Change>,
    pub changed: Vec<Change>,
    pub deleted: Vec<Change>,
    /// What turns out differently than in the files.
    pub notes: Vec<String>,
    /// What has to be fixed first. With any of these, nothing is imported.
    pub problems: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    pub name: String,
    pub details: Vec<String>,
}

impl Report {
    pub fn has_changes(&self) -> bool {
        !(self.added.is_empty() && self.changed.is_empty() && self.deleted.is_empty())
    }
}

impl fmt::Display for Report {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (verb, changes) in [
            ("Add", &self.added),
            ("Change", &self.changed),
            ("Delete", &self.deleted),
        ] {
            for change in changes {
                writeln!(f, "{verb} {}", change.name)?;
                for detail in &change.details {
                    writeln!(f, "    {detail}")?;
                }
            }
        }
        for note in &self.notes {
            writeln!(f, "Note: {note}")?;
        }
        for problem in &self.problems {
            writeln!(f, "Problem: {problem}")?;
        }
        Ok(())
    }
}
