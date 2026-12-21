use rustpal_entity::{Content, ContentType, Result, Vocabulary, Workflow};

/// What the permissions of a site depend on: there are permissions for each
/// content type, vocabulary and transition of a workflow.
#[derive(Debug, Clone, Default)]
pub struct SiteDefinition {
    pub types: Vec<ContentType>,
    pub vocabularies: Vec<Vocabulary>,
    pub workflows: Vec<Workflow>,
}

impl SiteDefinition {
    /// Reads it from the site.
    pub async fn load(content: &Content) -> Result<Self> {
        Ok(Self {
            types: content.types().await?,
            vocabularies: content.vocabularies().await?,
            workflows: content.workflows().await?,
        })
    }
}
