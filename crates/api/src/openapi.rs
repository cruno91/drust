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
            "next_offset": {
                "type": ["integer", "null"],
                "description": "Send this as `page[offset]` to get the rest. Only there when the list is sorted or read by `page[offset]`. Null at the end.",
            },
            "included": included_property(),
        },
    })
}

fn included_property() -> Value {
    json!({
        "type": "array",
        "description": "What `include` asked for, each once, and not what is already in `data`. Only there when `include` is sent.",
        "items": reference("Included"),
    })
}

/// Filters, order, words and offset of lists of content.
fn searching_parameters() -> Vec<Value> {
    vec![
        json!({
            "name": "filter",
            "in": "query",
            "style": "deepObject",
            "explode": true,
            "description": "Only content that passes every filter, written `filter[field][op]=value`. \
                `op` is `eq` (any value of the field is it; a reference by ID), `gte` and `lte` \
                (numbers, dates and text), or `contains` (words in text). `eq` is the default. \
                The title only takes `contains`. Only for published content.",
            "schema": {
                "type": "object",
                "additionalProperties": {
                    "type": "object",
                    "properties": {
                        "eq": { "type": "string" },
                        "gte": { "type": "string" },
                        "lte": { "type": "string" },
                        "contains": { "type": "string" },
                    },
                },
            },
        }),
        json!({
            "name": "sort",
            "in": "query",
            "description": "Keys separated by commas, each `created`, `title`, `relevance` (needs `q`; best first) \
                or the name of a field that has numbers, dates or text. A `-` in front puts the \
                biggest first: `-created,title`. Without it, content is newest first by ID. \
                With `q`, best matches come first.",
            "schema": { "type": "string" },
        }),
        json!({
            "name": "q",
            "in": "query",
            "description": "Words to search for in published content, as on the search page of the site. \
                It combines with the filters.",
            "schema": { "type": "string" },
        }),
        json!({
            "name": "page",
            "in": "query",
            "style": "deepObject",
            "explode": true,
            "description": "`page[offset]` skips that many items, up to 10,000. Use it with `sort`, or \
                filters; without them, `cursor` is faster and does not move when content is added.",
            "schema": {
                "type": "object",
                "properties": { "offset": { "type": "integer", "minimum": 0, "maximum": 10000 } },
            },
        }),
    ]
}

fn reading_parameters() -> Vec<Value> {
    vec![
        json!({ "$ref": "#/components/parameters/fields" }),
        json!({ "$ref": "#/components/parameters/include" }),
    ]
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

fn schedule_operations(content_type: &ContentType) -> Value {
    let (id, label) = (&content_type.id, &content_type.label);
    let mut created = responses("It was planned", &reference("Schedule"));
    if let Some(response) = created.as_object_mut().and_then(|map| map.remove("200")) {
        created["201"] = response;
    }
    json!({
        "parameters": [id_parameter()],
        "post": {
            "operationId": format!("schedule_{id}"),
            "summary": format!("Plan a change of state: {label}"),
            "description": "The version in `If-Match` changes to the state of the transition at \
                `run_at`. The caller needs the right to change the content and to use the \
                transition. This is checked again when the time comes, with the rights the \
                caller has then. A version that was published after this one was approved is \
                never replaced: that plan fails, and says why in its `outcome`. A change that \
                takes the content offline is made to the version that is live at the time.",
            "security": [{ "token": [] }],
            "parameters": [{
                "name": "If-Match",
                "in": "header",
                "required": true,
                "description": "The ETag of the version to change, or `*` for the newest one.",
                "schema": { "type": "string" },
            }],
            "requestBody": body("application/json", &json!({
                "type": "object",
                "required": ["transition", "run_at"],
                "properties": {
                    "transition": {
                        "type": "string",
                        "description": "The ID of a transition of the workflow, or `published` or `draft` without one.",
                    },
                    "run_at": {
                        "type": "string",
                        "format": "date-time",
                        "description": "RFC 3339, with the offset or Z, in the future and less than two years ahead.",
                    },
                },
            })),
            "responses": created,
        },
    })
}

fn cancel_operation(content_type: &ContentType) -> Value {
    let (id, label) = (&content_type.id, &content_type.label);
    json!({
        "parameters": [
            id_parameter(),
            { "name": "schedule", "in": "path", "required": true, "schema": { "type": "integer" } },
        ],
        "delete": {
            "operationId": format!("unschedule_{id}"),
            "summary": format!("Cancel a planned change: {label}"),
            "description": "Only a change that is still waiting can be cancelled.",
            "security": [{ "token": [] }],
            "responses": {
                "204": { "description": "It was cancelled" },
                "default": { "$ref": "#/components/responses/Problem" },
            },
        },
    })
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
            "id", "type", "title", "state", "path", "url", "created_at", "updated_at", "fields", "meta"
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
            "meta": {
                "type": "object",
                "description": "What search engines and sharing sites are told about it, as the server puts in the page head.",
                "required": ["title", "description", "canonical", "image", "noindex"],
                "properties": {
                    "title": { "type": "string" },
                    "description": { "type": ["string", "null"] },
                    "canonical": { "type": "string", "description": "An absolute address, from the address of the site." },
                    "image": { "type": ["string", "null"] },
                    "noindex": { "type": "boolean" },
                },
            },
            "included": included_property(),
            "schedules": {
                "type": "array",
                "description": "Planned changes of state. Only there for those who may change the content.",
                "items": reference("Schedule"),
            },
        },
    })
}

/// Content of any type.
fn content_items(types: &[ContentType]) -> Value {
    let any: Vec<_> = types
        .iter()
        .map(|kind| reference(&format!("content.{}", kind.id)))
        .collect();
    if any.is_empty() {
        json!({ "type": "object" })
    } else {
        json!({ "anyOf": any })
    }
}

/// What every read says about caches. Answers without a token can be kept
/// and checked again with `If-None-Match`; answers with a token are not kept.
fn add_caching(operation: &mut Value) {
    if let Some(parameters) = operation["parameters"].as_array_mut() {
        parameters.push(json!({ "$ref": "#/components/parameters/ifNoneMatch" }));
    } else {
        operation["parameters"] = json!([{ "$ref": "#/components/parameters/ifNoneMatch" }]);
    }
    let headers = json!({
        "ETag": { "$ref": "#/components/headers/ETag" },
        "Cache-Control": { "$ref": "#/components/headers/CacheControl" },
        "Cache-Tag": { "$ref": "#/components/headers/CacheTag" },
        "Vary": { "$ref": "#/components/headers/Vary" },
    });
    operation["responses"]["200"]["headers"] = headers;
    operation["responses"]["304"] = json!({
        "description": "Not changed since the `ETag` that `If-None-Match` named. There is no body.",
        "headers": {
            "ETag": { "$ref": "#/components/headers/ETag" },
            "Cache-Control": { "$ref": "#/components/headers/CacheControl" },
            "Cache-Tag": { "$ref": "#/components/headers/CacheTag" },
        },
    });
    operation["responses"]["413"] = json!({
        "description": "The answer is larger than 16 MB. Ask for fewer items with `limit`, \
            `include` or `fields`.",
        "content": { "application/problem+json": { "schema": reference("Problem") } },
    });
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
            parameters.extend(reading_parameters());
            parameters.extend(searching_parameters());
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
            "parameters": [
                {
                    "name": "version",
                    "in": "query",
                    "description": "`latest` can be a draft that is not live yet.",
                    "schema": { "type": "string", "enum": ["live", "latest"], "default": "live" },
                },
                { "$ref": "#/components/parameters/fields" },
                { "$ref": "#/components/parameters/include" },
            ],
            "responses": responses(label, &reference(&name)),
        });
        let mut item = json!({ "parameters": [id_parameter()], "get": get });
        add_changes(content_type, &mut list, &mut item);
        paths.insert(
            format!("/content/{id}/{{id}}/schedule"),
            schedule_operations(content_type),
        );
        paths.insert(
            format!("/content/{id}/{{id}}/schedule/{{schedule}}"),
            cancel_operation(content_type),
        );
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

    let views = json!({
        "operationId": "get_view",
        "summary": "Read the results of a view",
        "description": "The results are content, as in the lists. The view's own permission applies.",
        "parameters": [
            { "name": "id", "in": "path", "required": true, "schema": { "type": "string" } },
            { "name": "page", "in": "query", "schema": { "type": "integer", "minimum": 1, "default": 1 } },
            { "$ref": "#/components/parameters/fields" },
            { "$ref": "#/components/parameters/include" },
        ],
        "responses": responses("The results", &reference("ViewResults")),
    });
    paths.insert("/views/{id}".into(), json!({ "get": views }));
    let menus = json!({
        "operationId": "get_menu",
        "summary": "Read a menu",
        "description": "Without the links to content that the caller may not see.",
        "parameters": [{ "name": "id", "in": "path", "required": true, "schema": { "type": "string" } }],
        "responses": responses("The menu", &reference("Menu")),
    });
    paths.insert("/menus/{id}".into(), json!({ "get": menus }));
    let site = json!({
        "operationId": "get_site",
        "summary": "Read the settings of the site",
        "responses": responses("The site", &reference("Site")),
    });
    paths.insert("/site".into(), json!({ "get": site }));
    let route = json!({
        "operationId": "get_route",
        "summary": "Find what is at a path",
        "description": "Content, a view, or a redirect from an old path. Content that is not published, that the caller may \
            not see, and paths where nothing is, all give the same 404.",
        "parameters": [{
            "name": "path",
            "in": "query",
            "required": true,
            "description": "A path of the site, such as `/about`.",
            "schema": { "type": "string" },
        }],
        "responses": responses("What is there", &reference("Route")),
    });
    paths.insert("/route".into(), json!({ "get": route }));
    let preview = json!({
        "operationId": "get_preview",
        "summary": "Read the newest version with a preview link",
        "description": "Editors make the link on the site. It works without an access token, for \
            as long as it was made for, and shows the newest version, which can be a draft. \
            Links that are wrong, old or stopped all give the same 404. Answers are never \
            kept by caches and search engines are asked to leave them out. Anyone with the \
            link can read the content, so keep it out of logs and pages.",
        "parameters": [{
            "name": "token",
            "in": "path",
            "required": true,
            "schema": { "type": "string" },
        }],
        "responses": responses("The content", &content_items(types)),
    });
    paths.insert("/preview/{token}".into(), json!({ "get": preview }));

    let link = json!({
        "type": "object",
        "required": ["label", "url", "children"],
        "properties": {
            "label": { "type": "string" },
            "url": { "type": "string" },
            "children": { "type": "array", "items": { "type": "object" } },
        },
    });
    schemas.insert(
        "Menu".into(),
        json!({
            "type": "object",
            "required": ["id", "label", "links"],
            "properties": {
                "id": { "type": "string" },
                "label": { "type": "string" },
                "links": { "type": "array", "items": link },
            },
        }),
    );
    let target = json!({
        "type": ["object", "null"],
        "description": "Content or a view, as `/route` gives. Null if there is none, or the caller may not see it.",
        "required": ["kind", "id", "url"],
        "properties": {
            "kind": { "type": "string", "enum": ["content", "view"] },
            "type": { "type": "string", "description": "The content type, for content." },
            "id": { "type": "string" },
            "url": { "type": "string" },
        },
    });
    schemas.insert(
        "Site".into(),
        json!({
            "type": "object",
            "required": ["name", "front_page"],
            "properties": { "name": { "type": "string" }, "front_page": target },
        }),
    );
    schemas.insert(
        "Route".into(),
        json!({
            "type": "object",
            "required": ["kind", "url"],
            "properties": {
                "kind": { "type": "string", "enum": ["content", "view", "redirect"] },
                "type": { "type": "string", "description": "The content type, for content." },
                "id": { "type": "string", "description": "For content and views." },
                "url": {
                    "type": "string",
                    "description": "Where it is. For a redirect, where to go: a path of the site, or an address on another site.",
                },
                "status": {
                    "type": "integer",
                    "enum": [301, 302, 307, 308],
                    "description": "For a redirect, how the redirect works.",
                },
            },
        }),
    );
    schemas.insert(
        "ViewResults".into(),
        json!({
            "type": "object",
            "required": ["id", "label", "page", "pages", "total", "data"],
            "properties": {
                "id": { "type": "string" },
                "label": { "type": "string" },
                "page": { "type": "integer" },
                "pages": { "type": "integer" },
                "total": { "type": "integer" },
                "data": {
                    "type": "array",
                    "items": content_items(types),
                },
                "included": included_property(),
            },
        }),
    );
    schemas.insert(
        "Included".into(),
        json!({
            "type": "object",
            "description": "A content item, term or file that something refers to. It is as it is \
                when read by itself, with `entity` added.",
            "required": ["entity", "id"],
            "properties": {
                "entity": { "type": "string", "enum": ["content", "term", "media"] },
                "id": { "type": "string", "format": "uuid" },
            },
        }),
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
        "Schedule".into(),
        json!({
            "type": "object",
            "required": ["id", "transition", "label", "run_at", "version", "state", "outcome"],
            "properties": {
                "id": { "type": "integer" },
                "transition": { "type": "string" },
                "label": { "type": "string" },
                "run_at": { "type": "string", "format": "date-time" },
                "version": { "type": "string", "description": "The ETag of the version that was approved." },
                "state": { "type": "string", "enum": ["waiting", "done", "failed"] },
                "outcome": {
                    "type": ["string", "null"],
                    "description": "Why a plan failed. Null while it waits or when it worked.",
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
    for item in paths.values_mut() {
        if let Some(get) = item.get_mut("get") {
            add_caching(get);
        }
    }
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
            "headers": {
                "ETag": {
                    "description": "Names this version of the answer. Not sent with an access token.",
                    "schema": { "type": "string" },
                },
                "CacheControl": {
                    "description": "`public` for answers without a token, `private, no-cache` with one.",
                    "schema": { "type": "string" },
                },
                "CacheTag": {
                    "description": "The cache tags of what the answer shows, separated by commas, for a CDN that purges by tag.",
                    "schema": { "type": "string" },
                },
                "Vary": {
                    "description": "Always `Authorization`.",
                    "schema": { "type": "string" },
                },
            },
            "parameters": {
                "ifNoneMatch": {
                    "name": "If-None-Match",
                    "in": "header",
                    "description": "The `ETag` that you have. If it is still the current one, the answer is 304 without a body.",
                    "schema": { "type": "string" },
                },
                "fields": {
                    "name": "fields",
                    "in": "query",
                    "description": "Only these, separated by commas: `title`, `state`, `path`, \
                        `created_at`, `updated_at`, `meta` and the names of fields. `id`, `type` and `url` \
                        are always sent, and the items then have only what was asked for.",
                    "schema": { "type": "string" },
                },
                "include": {
                    "name": "include",
                    "in": "query",
                    "description": "Sends what these fields refer to in `included`, each once, if the \
                        caller may see it. A path of up to two fields follows references of references: \
                        `tags,related.author`. At most 50 items are included.",
                    "schema": { "type": "string" },
                },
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
