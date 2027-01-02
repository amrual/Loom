use loom_compiler::{Record, Value, json, language::Fields};
use std::rc::Rc;

const CATALOG: &str = include_str!("../../resources/agent.json");

/// The tools that a command line lists. Three of them it lists only on the Mac.
pub(super) fn specs() -> Vec<Value> {
    let mut specs = entries("app.settings");
    if !cfg!(target_os = "macos") {
        let hosted = ["loom_version", "loom_pending_changes", "loom_demo"];
        specs.retain(|spec| {
            !spec
                .string("name")
                .is_some_and(|name| hosted.contains(&name))
        });
    }
    specs
}

fn entries(example: &str) -> Vec<Value> {
    let mut quoted = String::new();
    json::write_value(&Value::string(example), &mut quoted);
    let all = json::parse(&CATALOG.replace("{exampleScreenID}", &quoted[1..quoted.len() - 1]));
    all.unwrap().as_list().unwrap().to_vec()
}

pub(super) fn unknown(name: &str, specs: &[Value]) -> String {
    let names: Vec<_> = specs
        .iter()
        .filter_map(|spec| spec.string("name"))
        .collect();
    format!("unknown tool {name}; tools: {}", names.join(", "))
}

pub(super) fn topics<'a>(pages: impl Iterator<Item = (&'a str, &'a str)>) -> String {
    let list = pages
        .map(|(topic, page)| {
            let title = page
                .split([
                    '\r', '\n', '\u{000b}', '\u{000c}', '\u{0085}', '\u{2028}', '\u{2029}',
                ])
                .find_map(|line| line.strip_prefix("# "));
            title.map_or_else(|| topic.to_owned(), |title| format!("{topic} ({title})"))
        })
        .collect::<Vec<_>>();
    if list.is_empty() {
        String::new()
    } else {
        format!(" Host topics: {}.", list.join(", "))
    }
}

fn object<const N: usize>(pairs: [(&str, Value); N]) -> Value {
    Value::Record(Record::from_pairs(
        pairs.into_iter().map(|(key, value)| (key.into(), value)),
    ))
}

pub(super) fn schemas(entries: Vec<Value>, extra: &str) -> Value {
    Value::list(
        entries
            .into_iter()
            .map(|spec| {
                let mut properties = spec
                    .field("parameters")
                    .as_list()
                    .unwrap()
                    .iter()
                    .map(|entry| {
                        let values = entry.as_list().unwrap();
                        (
                            values[0].as_str().unwrap().into(),
                            object([
                                ("type", values[1].clone()),
                                ("description", values[2].clone()),
                            ]),
                        )
                    })
                    .collect::<Vec<(Rc<str>, Value)>>();
                properties.sort_by(|a, b| a.0.cmp(&b.0));
                let schema = object([
                    ("type", Value::string("object")),
                    ("properties", Value::Record(Record::from_pairs(properties))),
                    ("required", spec.field("required").clone()),
                ]);
                let mut description = spec.string("description").unwrap().to_string();
                if spec.string("name") == Some("loom_docs") {
                    description.push_str(extra)
                }
                object([
                    ("name", spec.field("name").clone()),
                    ("description", Value::string(&description)),
                    ("input_schema", schema),
                ])
            })
            .collect(),
    )
}

/// The schemas of every tool, or what to say about the tool `unknown`.
pub fn bind(request: &Value) -> String {
    let entries = entries(request.string("example").unwrap_or_default());
    if let Some(name) = request.string("unknown") {
        return unknown(name, &entries);
    }
    let extra = topics(
        request
            .field("topics")
            .as_list()
            .unwrap_or_default()
            .iter()
            .filter_map(|pair| {
                let [name, page] = pair.as_list()? else {
                    return None;
                };
                Some((name.as_str()?, page.as_str()?))
            }),
    );
    let mut output = String::new();
    json::write_value(&schemas(entries, &extra), &mut output);
    output
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_tool_lists_the_host_title_with_either_line_ending() {
        for page in ["# Checkout guide\n\nShow the currency.\n", "# Checkout guide\r\n\r\nShow the currency.\r\n"] {
            let topic = Value::list(vec![Value::string("checkout"), Value::string(page)]);
            let request = object([("topics", Value::list(vec![topic]))]);
            let result = json::parse(&bind(&request)).unwrap();
            let tools = result.as_list().unwrap();
            assert_eq!(tools.len(), 33);
            assert!(tools[0].string("description").unwrap().ends_with(" Host topics: checkout (Checkout guide)."));
        }
    }

    #[test]
    fn schema_uses_host_topic_titles_and_quoted_example_id() {
        let request = object([
            ("example", Value::string("a\"b")),
            (
                "topics",
                Value::list(vec![
                    Value::list(vec![
                        Value::string("first"),
                        Value::string("Intro\r# Title\rBody"),
                    ]),
                    Value::list(vec![Value::string("second"), Value::string("")]),
                ]),
            ),
        ]);
        let data = bind(&request);
        let result = json::parse(&data).unwrap();
        let rows = result.as_list().unwrap();
        assert!(
            rows[0]
                .string("description")
                .unwrap()
                .ends_with(" Host topics: first (Title), second.")
        );
        assert_eq!(
            rows[3]
                .field("input_schema")
                .field("properties")
                .field("id")
                .string("description"),
            Some("screen id, e.g. a\"b")
        );
    }

    #[test]
    fn the_app_has_every_tool_in_one_order_and_names_them_for_an_unknown_one() {
        let names = [
            "loom_docs",
            "loom_strings",
            "loom_list_screens",
            "loom_read_screen",
            "loom_check",
            "loom_diff",
            "loom_record_start",
            "loom_record_stop",
            "loom_replay",
            "loom_step",
            "loom_task",
            "loom_ast",
            "loom_contract_test",
            "loom_previews",
            "loom_graph",
            "loom_budget",
            "loom_query",
            "loom_tree",
            "loom_why",
            "loom_render",
            "loom_write_screen",
            "loom_edit_screen",
            "loom_revert_screen",
            "loom_history",
            "loom_undo",
            "loom_redo",
            "loom_goto",
            "loom_version",
            "loom_pending_changes",
            "loom_read_components",
            "loom_write_components",
            "loom_revert_components",
            "loom_demo",
        ];
        let data = json::parse(&bind(&object([]))).unwrap();
        let rows = data.as_list().unwrap();
        assert_eq!(
            rows.iter()
                .map(|row| row.string("name").unwrap())
                .collect::<Vec<_>>(),
            names
        );
        assert_eq!(
            bind(&object([("unknown", Value::string("loom_other"))])),
            format!("unknown tool loom_other; tools: {}", names.join(", "))
        );
        let listed = specs();
        let listed: Vec<_> = listed.iter().filter_map(|tool| tool.string("name")).collect();
        let mac = ["loom_version", "loom_pending_changes", "loom_demo"];
        let mut expected = names.to_vec();
        expected.retain(|name| cfg!(target_os = "macos") || !mac.contains(name));
        assert_eq!(listed, expected);
    }

    #[test]
    fn every_parameter_has_a_name_a_type_and_a_description() {
        for row in entries("") {
            for parameter in row.field("parameters").as_list().unwrap() {
                let fields = parameter.as_list().unwrap();
                assert_eq!(fields.len(), 3);
                assert!(fields.iter().all(|field| field.as_str().is_some()));
            }
        }
    }
}
