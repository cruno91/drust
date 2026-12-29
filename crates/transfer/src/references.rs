use serde_json::Value;

const IMAGE: &str = "<img data-media=\"";

/// How configuration refers to content, which has other IDs on other sites.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Node,
    Term,
    /// A term that a view filters by. Without it, the view would list more.
    FilterTerm,
    Image,
}

/// Replaces every reference in a piece of configuration. Where `replace` has no
/// replacement, the link or image is removed. Returns whether anything is left.
pub(crate) fn replace_references(
    value: &mut Value,
    replace: &mut dyn FnMut(Kind, &Value) -> Option<Value>,
) -> bool {
    match value {
        Value::Array(items) => {
            let mut kept = Vec::new();
            for mut item in std::mem::take(items) {
                // The sublinks are done first, whatever the order of the keys,
                // so that they are done even if their parent is dropped.
                let mut children = item.get_mut("children").map(Value::take);
                if let Some(children) = &mut children {
                    replace_references(children, replace);
                }
                if replace_references(&mut item, replace) {
                    if let (Some(children), Some(slot)) = (children, item.get_mut("children")) {
                        *slot = children;
                    }
                    kept.push(item);
                } else if let Some(Value::Array(children)) = children {
                    // A menu link that leads nowhere is dropped, but its
                    // sublinks still work, so they take its place.
                    kept.extend(children);
                }
            }
            *items = kept;
            true
        }
        Value::String(text) => {
            if text.contains(IMAGE) {
                *text = replace_images(text, replace);
            }
            true
        }
        Value::Object(map) => {
            let text = |key| map.get(key).and_then(Value::as_str);
            let reference = match (text("kind"), text("test")) {
                (Some("node"), _) => Some((Kind::Node, "value")),
                (Some("term"), _) => Some((Kind::Term, "value")),
                (_, Some("tagged")) => Some((Kind::FilterTerm, "term")),
                _ => None,
            };
            if let Some((kind, key)) = reference {
                let Some(slot) = map.get_mut(key) else {
                    return true;
                };
                let new = replace(kind, slot);
                let found = new.is_some();
                *slot = new.unwrap_or_default();
                return found;
            }
            for (key, child) in map {
                if !replace_references(child, replace) {
                    if key != "front_page" {
                        // For example, a menu link that leads nowhere.
                        return false;
                    }
                    *child = Value::Null;
                }
            }
            true
        }
        _ => true,
    }
}

fn replace_images(text: &str, replace: &mut dyn FnMut(Kind, &Value) -> Option<Value>) -> String {
    let mut parts = text.split(IMAGE);
    let mut result = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        let Some((id, rest)) = part.split_once("\">") else {
            continue;
        };
        if let Some(Value::String(id)) = replace(Kind::Image, &Value::from(id)) {
            result.push_str(&format!("{IMAGE}{id}\">"));
        }
        result.push_str(rest);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn broken_links_go_but_everything_else_stays() {
        let mut value = json!({
            "menu": { "links": [
                { "label": "a", "target": { "kind": "node", "value": 1 }, "children": [
                    { "label": "b", "target": { "kind": "node", "value": 2 } },
                    { "label": "c", "target": { "kind": "url", "value": "/" } },
                ] },
                { "label": "d", "target": { "kind": "node", "value": 2 } },
            ] },
            "site": { "name": "x", "front_page": { "kind": "node", "value": 2 } },
            "text": r#"<p>a</p><img data-media="1"><img data-media="2"><p>b</p>"#,
        });
        let mut replace =
            |_, id: &Value| (*id == json!(1) || *id == json!("1")).then(|| json!("one"));
        assert!(replace_references(&mut value, &mut replace));
        assert_eq!(
            value,
            json!({
                "menu": { "links": [
                    { "label": "a", "target": { "kind": "node", "value": "one" }, "children": [
                        { "label": "c", "target": { "kind": "url", "value": "/" } },
                    ] },
                ] },
                "site": { "name": "x", "front_page": null },
                "text": r#"<p>a</p><img data-media="one"><p>b</p>"#,
            })
        );
    }

    #[test]
    fn the_sublinks_of_a_broken_link_stay() {
        let mut value = json!({ "links": [
            { "label": "a", "target": { "kind": "node", "value": 2 }, "children": [
                { "label": "b", "target": { "kind": "node", "value": 1 }, "children": [] },
                { "label": "c", "target": { "kind": "node", "value": 2 }, "children": [] },
            ] },
            { "label": "d", "target": { "kind": "url", "value": "/" }, "children": [] },
        ] });
        let mut replace = |_, id: &Value| (*id == json!(1)).then(|| json!("one"));
        assert!(replace_references(&mut value, &mut replace));
        let labels: Vec<_> = value["links"]
            .as_array()
            .unwrap()
            .iter()
            .map(|link| link["label"].as_str().unwrap())
            .collect();
        assert_eq!(labels, ["b", "d"]);
        assert_eq!(value["links"][0]["target"]["value"], "one");
    }
}
