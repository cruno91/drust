use axum::{Json, extract::State};
use rustpal_entity::{ACCESS_CONTENT, ContentType, FieldDefinition, Vocabulary, Workflow};
use serde_json::{Map, Value, json};

use crate::{Api, BASE_PATH, caller::Caller, content::MAX_LIMIT, problem::Result};

/// The contract, built from the content types of the site.
pub(crate) async fn document(State(api): State<Api>, caller: Caller) -> Result<Json<Value>> {
    caller.require(&ACCESS_CONTENT)?;
    let types = api.content.types().await?;
    let vocabularies = api.content.vocabularies().await?;
    let workflows = api.content.workflows().await?;
    Ok(Json(build(&types, &vocabularies, &workflows)))
}

fn reference(name: &str) -> Value {
    json!({ "$ref": format!("#/components/schemas/{name}") })
}

fn nullable(kind: &str) -> Value {
    json!({ "type": [kind, "null"] })
}

fn responses(description: &str, schema: &Value) -> Value {
    json!({
        "200": {
            "description": description,
            "content": { "application/json": { "schema": schema } },
        },
        "default": { "$ref": "#/components/responses/Problem" },
    })
}

fn list_of(schema: &Value) -> Value {
    json!({
        "type": "object",
        "required": ["data", "next_cursor"],
        "properties": {
            "data": { "type": "array", "items": schema },
            "next_cursor": {
                "type": ["string", "null"],
                "description": "Send this as `cursor` to get the rest. Null at the end.",
            },
        },
    })
}

/// An operation that returns part of a list.
fn list_operation(id: &str, summary: &str, schema: &Value) -> Value {
    json!({
        "operationId": id,
        "summary": summary,
        "parameters": [
            { "$ref": "#/components/parameters/limit" },
            { "$ref": "#/components/parameters/cursor" },
        ],
        "responses": responses("Part of the list", &list_of(schema)),
    })
}

fn id_parameter() -> Value {
    json!({
        "name": "id",
        "in": "path",
        "required": true,
        "schema": { "type": "string", "format": "uuid" },
    })
}

fn field_schema(field: &FieldDefinition) -> Value {
    let mut item = match field.field_type.as_str() {
        "integer" => json!({ "type": "integer" }),
        "decimal" => json!({ "type": "number" }),
        "boolean" => json!({ "type": "boolean" }),
        "term" | "media" | "content" => json!({ "type": "string", "format": "uuid" }),
        "date" => json!({ "type": "string", "format": "date" }),
        "date_time" => json!({ "type": "string", "format": "date-time" }),
        "email" => json!({ "type": "string", "format": "email" }),
        "list" => {
            let keys: Vec<_> = field.options.iter().map(|option| &option.key).collect();
            json!({ "type": "string", "enum": keys })
        }
        "link" => json!({
            "type": "object",
            "required": ["url"],
            "additionalProperties": false,
            "properties": {
                "url": { "type": "string" },
                "title": { "type": "string" },
            },
        }),
        _ => json!({ "type": "string" }),
    };
    let describe = |mut schema: Value| {
        schema["description"] = json!(match field.field_type.as_str() {
            "rich_text" => format!("{} (HTML)", field.label),
            "term" => format!("{} (ID of a term)", field.label),
            "media" => format!("{} (ID of a file)", field.label),
            "content" => format!(
                "{} (ID of other content). It includes the IDs of content that the caller \
                cannot see, so that sending the content back keeps them.",
                field.label
            ),
            "date" => format!("{} (a day, like 2026-12-04)", field.label),
            "date_time" => format!("{} (UTC, like 2026-12-04T10:30:00Z)", field.label),
            _ => field.label.clone(),
        });
        schema
    };
    if field.multiple {
        return describe(json!({ "type": "array", "items": item }));
    }
    // A field without a value is null.
    if let Value::String(kind) = item["type"].clone() {
        item["type"] = json!([kind, "null"]);
    }
    if let Some(keys) = item.get_mut("enum").and_then(Value::as_array_mut) {
        keys.push(Value::Null);
    }
    describe(item)
}

/// What can be sent to create or change content.
fn input_schema(content_type: &ContentType, is_new: bool) -> Value {
    let fields: Map<_, _> = content_type
        .fields
        .iter()
        .map(|field| (field.name.clone(), field_schema(field)))
        .collect();
    let required = if is_new { vec!["title"] } else { vec![] };
    json!({
        "type": "object",
        "required": required,
        "properties": {
            "title": { "type": "string" },
            "state": reference(&format!("state.{}", content_type.id)),
            "path": nullable("string"),
            "fields": { "type": "object", "properties": fields },
        },
    })
}

fn body(media_type: &str, schema: &Value) -> Value {
    json!({ "required": true, "content": { media_type: { "schema": schema } } })
}

/// Adds the operations that change content.
fn add_changes(content_type: &ContentType, list: &mut Value, item: &mut Value) {
    let (id, label) = (&content_type.id, &content_type.label);
    let content = reference(&format!("content.{id}"));
    let security = json!([{ "token": [] }]);
    let mut created = responses("It was created", &content);
    if let Some(response) = created.as_object_mut().and_then(|map| map.remove("200")) {
        created["201"] = response;
    }
    list["post"] = json!({
        "operationId": format!("create_{id}"),
        "summary": format!("Create: {label}"),
        "description": "New content is a draft, unless you send another state.",
        "security": security,
        "requestBody": body("application/json", &input_schema(content_type, true)),
        "responses": created,
    });
    item["patch"] = json!({
        "operationId": format!("update_{id}"),
        "summary": format!("Change: {label}"),
        "description": "Send only what changes (RFC 7396). Null clears a field. If a draft \
            is waiting, this changes the draft.",
        "security": security,
        "parameters": [{
            "name": "If-Match",
            "in": "header",
            "required": true,
            "description": "The ETag of the version you are changing.",
            "schema": { "type": "string" },
        }],
        "requestBody": body("application/merge-patch+json", &input_schema(content_type, false)),
        "responses": responses("The new version", &content),
    });
    item["delete"] = json!({
        "operationId": format!("delete_{id}"),
        "summary": format!("Delete: {label}"),
        "security": security,
        "responses": {
            "204": { "description": "It was deleted" },
            "default": { "$ref": "#/components/responses/Problem" },
        },
    });
}

fn content_schema(content_type: &ContentType) -> Value {
    let fields: Map<_, _> = content_type
        .fields
        .iter()
        .map(|field| (field.name.clone(), field_schema(field)))
        .collect();
    let names: Vec<_> = fields.keys().cloned().collect();
    json!({
        "type": "object",
        "required": [
            "id", "type", "title", "state", "path", "url", "created_at", "updated_at", "fields"
        ],
        "properties": {
            "id": { "type": "string", "format": "uuid" },
            "type": { "const": content_type.id },
            "title": { "type": "string" },
            "state": reference(&format!("state.{}", content_type.id)),
            "path": {
                "type": ["string", "null"],
                "description": "The path that was chosen for it, if any.",
            },
            "url": { "type": "string", "description": "Where it is on the site." },
            "created_at": { "type": "string", "format": "date-time" },
            "updated_at": { "type": "string", "format": "date-time" },
            "fields": { "type": "object", "required": names, "properties": fields },
        },
    })
}

fn build(types: &[ContentType], vocabularies: &[Vocabulary], workflows: &[Workflow]) -> Value {
    let mut paths = Map::new();
    let mut schemas = Map::new();
    for content_type in types {
        let (id, label) = (&content_type.id, &content_type.label);
        let name = format!("content.{id}");
        let mut list = list_operation(
            &format!("list_{id}"),
            &format!("List: {label}"),
            &reference(&name),
        );
        if let Some(parameters) = list["parameters"].as_array_mut() {
            parameters.push(json!({
                "name": "state",
                "in": "query",
                "description": "Content that is not published is only listed for those who may see it.",
                "schema": { "allOf": [reference("State")], "default": "published" },
            }));
        }
        let mut list = json!({ "get": list });
        let get = json!({
            "operationId": format!("get_{id}"),
            "summary": format!("Read: {label}"),
            "parameters": [{
                "name": "version",
                "in": "query",
                "description": "`latest` can be a draft that is not live yet.",
                "schema": { "type": "string", "enum": ["live", "latest"], "default": "live" },
            }],
            "responses": responses(label, &reference(&name)),
        });
        let mut item = json!({ "parameters": [id_parameter()], "get": get });
        add_changes(content_type, &mut list, &mut item);
        paths.insert(format!("/content/{id}"), list);
        paths.insert(format!("/content/{id}/{{id}}"), item);
        schemas.insert(name, content_schema(content_type));
        // The states are those of the workflow of the type.
        let states: Vec<&str> = match content_type
            .workflow
            .as_ref()
            .and_then(|id| workflows.iter().find(|workflow| workflow.id == *id))
        {
            Some(workflow) => workflow
                .states
                .iter()
                .map(|state| state.id.as_str())
                .collect(),
            None => vec!["draft", "published"],
        };
        schemas.insert(
            format!("state.{id}"),
            json!({ "type": "string", "enum": states }),
        );
    }
    for Vocabulary { id, label } in vocabularies {
        let summary = format!("List terms: {label}");
        let list = list_operation(&format!("list_terms_{id}"), &summary, &reference("Term"));
        paths.insert(format!("/terms/{id}"), json!({ "get": list }));
    }
    let media = list_operation("list_media", "List files", &reference("Media"));
    paths.insert("/media".into(), json!({ "get": media }));
    let get = json!({
        "operationId": "get_media",
        "summary": "Read about a file",
        "responses": responses("The file", &reference("Media")),
    });
    paths.insert(
        "/media/{id}".into(),
        json!({ "parameters": [id_parameter()], "get": get }),
    );

    schemas.insert(
        "State".into(),
        json!({
            "type": "string",
            "description": "The ID of one of the states of the workflow of the content type.",
        }),
    );
    schemas.insert(
        "Term".into(),
        json!({
            "type": "object",
            "required": ["id", "name", "url"],
            "properties": {
                "id": { "type": "string", "format": "uuid" },
                "name": { "type": "string" },
                "url": { "type": "string" },
            },
        }),
    );
    schemas.insert(
        "Media".into(),
        json!({
            "type": "object",
            "required": ["id", "kind", "name", "url", "bytes", "alt", "width", "height", "styles"],
            "properties": {
                "id": { "type": "string", "format": "uuid" },
                "kind": { "type": "string", "enum": ["image", "document"] },
                "name": { "type": "string" },
                "url": { "type": "string", "description": "Where the file is on the site." },
                "bytes": { "type": "integer" },
                "alt": nullable("string"),
                "width": nullable("integer"),
                "height": nullable("integer"),
                "styles": {
                    "type": "object",
                    "description": "Where the image is in each image style, by the ID of the style. Empty for documents.",
                    "additionalProperties": { "type": "string" },
                },
            },
        }),
    );
    schemas.insert(
        "Problem".into(),
        json!({
            "type": "object",
            "description": "An error (RFC 9457).",
            "required": ["title", "status", "detail"],
            "properties": {
                "title": { "type": "string" },
                "status": { "type": "integer" },
                "detail": { "type": "string" },
                "errors": {
                    "type": "array",
                    "items": {
                        "type": "object",
                        "required": ["pointer", "detail"],
                        "properties": {
                            "pointer": { "type": "string", "format": "json-pointer" },
                            "detail": { "type": "string" },
                        },
                    },
                },
            },
        }),
    );
    json!({
        "openapi": "3.1.0",
        "info": { "title": "Rustpal", "version": "1" },
        "servers": [{ "url": BASE_PATH }],
        // A token is only needed for what is not public.
        "security": [{}, { "token": [] }],
        "paths": paths,
        "components": {
            "securitySchemes": {
                "token": {
                    "type": "http",
                    "scheme": "bearer",
                    "description": "Create one on your account page.",
                },
            },
            "schemas": schemas,
            "parameters": {
                "limit": {
                    "name": "limit",
                    "in": "query",
                    "schema": { "type": "integer", "minimum": 1, "maximum": MAX_LIMIT, "default": 20 },
                },
                "cursor": {
                    "name": "cursor",
                    "in": "query",
                    "description": "The `next_cursor` of the part before.",
                    "schema": { "type": "string" },
                },
            },
            "responses": {
                "Problem": {
                    "description": "Something is wrong",
                    "content": { "application/problem+json": { "schema": reference("Problem") } },
                },
            },
        },
    })
}
