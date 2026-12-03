use std::collections::BTreeMap;

use axum::{
    Extension, Json,
    extract::{Path, State},
    response::{IntoResponse, Redirect, Response},
};
use rustpal_core::{Access, CacheMetadata, EntityId, Renderable};
use rustpal_entity::{
    ACCESS_CONTENT, ADMINISTER_TAXONOMY, Error as EntityError, NODE_LIST_TAG, Node, Term,
    Vocabulary,
};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{App, Error, Result, node::summary, visitor::Visitor};

pub(crate) fn url(term: &Term) -> String {
    format!("/taxonomy/{}", term.id)
}

struct TermPage {
    term: Term,
    nodes: Vec<Node>,
    access: Access,
}

impl Renderable for TermPage {
    fn component(&self) -> &str {
        "Term"
    }
    fn props(&self) -> rustpal_core::Result<Value> {
        let nodes: Vec<_> = self.nodes.iter().map(summary).collect();
        Ok(json!({ "name": self.term.name, "nodes": nodes }))
    }
    fn cache_metadata(&self) -> CacheMetadata {
        self.access
            .cache
            .clone()
            .with_tag(NODE_LIST_TAG)
            .with_tag(self.term.cache_tag())
    }
}

/// Content that has the term.
pub(crate) async fn show(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
    Path(id): Path<i64>,
) -> Result<Response> {
    let access = visitor.permissions.check(&ACCESS_CONTENT);
    if !access.is_allowed() {
        return Err(Error::Denied);
    }
    let term = app.content.term(EntityId(id)).await?;
    let nodes = app.content.tagged(&term, 50).await?;
    visitor.show(&TermPage {
        term,
        nodes,
        access,
    })
}

async fn vocabularies_props(app: &App, visitor: &Visitor) -> Result<Value> {
    let mut vocabularies = app.content.vocabularies().await?;
    vocabularies.retain(|vocabulary| vocabulary.manage_access(&visitor.permissions).is_allowed());
    Ok(json!({
        "vocabularies": vocabularies,
        "canCreate": visitor.permissions.has(&ADMINISTER_TAXONOMY),
    }))
}

pub(crate) async fn vocabularies(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
) -> Result<Response> {
    if !rustpal_entity::can_manage_terms(&visitor.permissions) {
        return Err(Error::Denied);
    }
    Ok(visitor.page("AdminTaxonomy", vocabularies_props(&app, &visitor).await?))
}

pub(crate) async fn create_vocabulary(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
    Json(vocabulary): Json<Vocabulary>,
) -> Result<Response> {
    visitor.require(&ADMINISTER_TAXONOMY)?;
    match app.content.create_vocabulary(&vocabulary).await {
        Ok(()) => Ok(Redirect::to("/admin/taxonomy").into_response()),
        Err(EntityError::Invalid(errors)) => {
            let props = vocabularies_props(&app, &visitor).await?;
            Ok(visitor.invalid("AdminTaxonomy", props, &errors))
        }
        Err(error) => Err(error.into()),
    }
}

/// The vocabulary, if the visitor may manage its terms.
async fn managed(app: &App, visitor: &Visitor, id: &str) -> Result<Vocabulary> {
    let vocabulary = app.content.vocabulary(id).await?;
    if vocabulary.manage_access(&visitor.permissions).is_allowed() {
        Ok(vocabulary)
    } else {
        Err(Error::Denied)
    }
}

async fn managed_term(app: &App, visitor: &Visitor, id: i64) -> Result<(Vocabulary, Term)> {
    let term = app.content.term(EntityId(id)).await?;
    Ok((managed(app, visitor, &term.vocabulary).await?, term))
}

async fn show_terms(
    app: &App,
    visitor: &Visitor,
    vocabulary: &Vocabulary,
    errors: &BTreeMap<String, String>,
) -> Result<Response> {
    let terms = app.content.terms(&vocabulary.id).await?;
    let terms: Vec<_> = terms
        .iter()
        .map(|term| json!({ "id": term.id, "name": term.name, "url": url(term) }))
        .collect();
    let props = json!({ "vocabulary": vocabulary, "terms": terms });
    if errors.is_empty() {
        return Ok(visitor.page("AdminTerms", props));
    }
    let visitor = Visitor {
        url: terms_url(vocabulary),
        ..visitor.clone()
    };
    Ok(visitor.invalid("AdminTerms", props, errors))
}

fn terms_url(vocabulary: &Vocabulary) -> String {
    format!("/admin/taxonomy/{}", vocabulary.id)
}

/// Goes back to the list of terms, with what went wrong if anything did.
async fn finish(
    app: &App,
    visitor: &Visitor,
    vocabulary: &Vocabulary,
    result: rustpal_entity::Result<()>,
) -> Result<Response> {
    match result {
        Ok(()) => Ok(Redirect::to(&terms_url(vocabulary)).into_response()),
        Err(EntityError::Invalid(errors)) => show_terms(app, visitor, vocabulary, &errors).await,
        Err(error) => Err(error.into()),
    }
}

pub(crate) async fn terms(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
    Path(id): Path<String>,
) -> Result<Response> {
    let vocabulary = managed(&app, &visitor, &id).await?;
    show_terms(&app, &visitor, &vocabulary, &BTreeMap::new()).await
}

#[derive(Deserialize)]
pub(crate) struct TermForm {
    name: String,
}

pub(crate) async fn add_term(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
    Path(id): Path<String>,
    Json(form): Json<TermForm>,
) -> Result<Response> {
    let vocabulary = managed(&app, &visitor, &id).await?;
    let result = app
        .content
        .add_term(&vocabulary, &form.name)
        .await
        .map(drop);
    finish(&app, &visitor, &vocabulary, result).await
}

pub(crate) async fn rename_term(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
    Path(id): Path<i64>,
    Json(form): Json<TermForm>,
) -> Result<Response> {
    let (vocabulary, term) = managed_term(&app, &visitor, id).await?;
    let result = app.content.rename_term(&term, &form.name).await;
    finish(&app, &visitor, &vocabulary, result).await
}

pub(crate) async fn delete_term(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
    Path(id): Path<i64>,
) -> Result<Response> {
    let (vocabulary, term) = managed_term(&app, &visitor, id).await?;
    let result = app.content.delete_term(&term).await;
    finish(&app, &visitor, &vocabulary, result).await
}
