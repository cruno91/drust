use rustpal_core::{CacheMetadata, EntityId};
use rustpal_entity::{ACCESS_CONTENT, Node, Operation, Result, Term};
use rustpal_views::View;
use serde::{Deserialize, Serialize};

use crate::{Layout, Viewer};

/// Where a link leads. Apart from web addresses, links keep working when the
/// thing they lead to moves.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum LinkTarget {
    Node(EntityId),
    Term(EntityId),
    View(String),
    Url(String),
}

/// A link that the visitor can follow.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Link {
    pub label: String,
    pub url: String,
    pub children: Vec<Link>,
}

/// What a set of links leads to, as far as it exists.
#[derive(Debug, Default)]
pub(crate) struct Targets {
    nodes: Vec<Node>,
    terms: Vec<Term>,
    views: Vec<View>,
}

/// What menus, blocks and settings can use, by ID.
#[derive(Debug, Default)]
pub struct Known {
    pub nodes: Vec<EntityId>,
    pub terms: Vec<EntityId>,
    pub views: Vec<String>,
    pub menus: Vec<String>,
}

impl LinkTarget {
    /// What is wrong with a link, if anything.
    pub(crate) fn error(&self, known: &Known) -> Option<&'static str> {
        let works = match self {
            Self::Node(id) => known.nodes.contains(id),
            Self::Term(id) => known.terms.contains(id),
            Self::View(id) => known.views.contains(id),
            Self::Url(url) => {
                let help = "Enter a path such as /about, or an address starting with https://.";
                return (!is_safe_url(url)).then_some(help);
            }
        };
        (!works).then_some("Choose where the link leads.")
    }
}

impl Layout {
    /// Everything that the links, and blocks, can use.
    pub(crate) async fn known(&self, links: &[&LinkTarget]) -> Result<Known> {
        let targets = self.load_targets(links).await?;
        Ok(Known {
            nodes: targets.nodes.iter().filter_map(|node| node.id).collect(),
            terms: targets.terms.iter().map(|term| term.id).collect(),
            views: self
                .views
                .list()
                .await?
                .into_iter()
                .map(|view| view.id)
                .collect(),
            menus: self
                .menus()
                .await?
                .into_iter()
                .map(|menu| menu.id)
                .collect(),
        })
    }

    pub(crate) async fn load_targets(&self, links: &[&LinkTarget]) -> Result<Targets> {
        let mut nodes = Vec::new();
        let mut terms = Vec::new();
        let mut has_views = false;
        for link in links {
            match link {
                LinkTarget::Node(id) => nodes.push(id.0),
                LinkTarget::Term(id) => terms.push(id.0),
                LinkTarget::View(_) => has_views = true,
                LinkTarget::Url(_) => {}
            }
        }
        let mut targets = Targets::default();
        if !nodes.is_empty() {
            targets.nodes = self.content.load_many(&nodes).await?;
        }
        if !terms.is_empty() {
            targets.terms = self.content.terms_by_id(&terms).await?;
        }
        if has_views {
            targets.views = self.views.list().await?;
        }
        Ok(targets)
    }
}

impl Targets {
    /// The address, if the viewer can open it, and what that depends on.
    pub(crate) fn resolve(
        &self,
        link: &LinkTarget,
        viewer: Viewer<'_>,
    ) -> (Option<String>, CacheMetadata) {
        let found = match link {
            LinkTarget::Node(id) => {
                self.nodes
                    .iter()
                    .find(|node| node.id == Some(*id))
                    .map(|node| {
                        let access =
                            node.access(Operation::View, viewer.account, viewer.permissions);
                        (access, node.url())
                    })
            }
            LinkTarget::Term(id) => self.terms.iter().find(|term| term.id == *id).map(|term| {
                let tag = CacheMetadata::default().with_tag(term.cache_tag());
                (
                    viewer.permissions.check(&ACCESS_CONTENT).with_cache(tag),
                    term.url(),
                )
            }),
            LinkTarget::View(id) => self
                .views
                .iter()
                .find(|view| view.id == *id)
                .map(|view| (view.access(viewer.permissions), view.path.clone())),
            LinkTarget::Url(url) => {
                return (
                    is_safe_url(url).then(|| url.clone()),
                    CacheMetadata::default(),
                );
            }
        };
        match found {
            Some((access, url)) => (access.is_allowed().then_some(url), access.cache),
            None => (None, CacheMetadata::default()),
        }
    }
}

/// Whether the address leads to a page, and cannot run code.
fn is_safe_url(url: &str) -> bool {
    let is_path = url.starts_with('/') && !url.starts_with("//") && !url.contains('\\');
    let schemes = ["https://", "http://", "mailto:", "tel:"];
    let is_address = schemes
        .iter()
        .any(|scheme| url.len() > scheme.len() && url.starts_with(scheme));
    (is_path || is_address) && !url.contains(|c: char| c.is_whitespace() || c.is_control())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_cannot_run_code_or_hide_where_they_lead() {
        for url in [
            "/",
            "/about?x=1#top",
            "https://example.com",
            "mailto:a@example.com",
        ] {
            assert!(is_safe_url(url), "{url}");
        }
        for url in [
            "",
            "about",
            "//evil.example",
            "/\\evil.example",
            "javascript:alert(1)",
            "/a\tb",
            " https://example.com",
            "https://",
            "data:text/html,x",
        ] {
            assert!(!is_safe_url(url), "{url}");
        }
    }
}
