use axum::{Json, extract::State};
use rustpal_entity::{ACCESS_CONTENT, ContentType, FieldDefinition, Vocabulary};
use serde_json::{Map, Value, json};

use crate::{Api, BASE_PATH, caller::Caller, content::MAX_LIMIT, problem::Result};

/// The contract, built from the content types of the site.
pub(crate) async fn document(State(api): State<Api>, caller: Caller) -> Result<Json<Value>> {
    caller.require(&ACCESS_CONTENT)?;
    let types = api.content.types().await?;
    let vocabularies = api.content.vocabularies().await?;
    Ok(Json(build(&types, &vocabularies)))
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
    let (kind, format) = match field.field_type.as_str() {
        "integer" => ("integer", None),
        "boolean" => ("boolean", None),
        "term" | "media" => ("string", Some("uuid")),
        _ => ("string", None),
    };
    let describe = |mut schema: Value| {
        schema["description"] = json!(match field.field_type.as_str() {
            "rich_text" => format!("{} (HTML)", field.label),
            "term" => format!("{} (ID of a term)", field.label),
            "media" => format!("{} (ID of a file)", field.label),
            _ => field.label.clone(),
        });
        schema
    };
    let mut item = json!({ "type": kind });
    if let Some(format) = format {
        item["format"] = json!(format);
    }
    if field.multiple {
        return describe(json!({ "type": "array", "items": item }));
    }
    item["type"] = json!([kind, "null"]);
    describe(item)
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
            "state": reference("State"),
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

fn build(types: &[ContentType], vocabularies: &[Vocabulary]) -> Value {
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
        paths.insert(format!("/content/{id}"), json!({ "get": list }));
        let get = json!({
            "operationId": format!("get_{id}"),
            "summary": format!("Read: {label}"),
            "responses": responses(label, &reference(&name)),
        });
        let item = json!({ "parameters": [id_parameter()], "get": get });
        paths.insert(format!("/content/{id}/{{id}}"), item);
        schemas.insert(name, content_schema(content_type));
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
        json!({ "type": "string", "enum": ["draft", "review", "published", "archived"] }),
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
            "required": ["id", "kind", "name", "url", "bytes", "alt", "width", "height"],
            "properties": {
                "id": { "type": "string", "format": "uuid" },
                "kind": { "type": "string", "enum": ["image", "document"] },
                "name": { "type": "string" },
                "url": { "type": "string", "description": "Where the file is on the site." },
                "bytes": { "type": "integer" },
                "alt": nullable("string"),
                "width": nullable("integer"),
                "height": nullable("integer"),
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
