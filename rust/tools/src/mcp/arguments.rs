use super::*;

fn screen(s: &str) -> bool {
    (1..=96).contains(&s.len())
        && !s.starts_with('.')
        && !s.contains("..")
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}

pub fn client_name(s: &str) -> bool {
    s.is_ascii() && project_name(s)
}

fn project_name(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s == s.trim()
        && s.chars().all(|c| c.is_alphanumeric() || " ._-".contains(c))
}

fn app_id(s: &str) -> bool {
    (3..=48).contains(&s.len())
        && s.as_bytes()[0].is_ascii_lowercase()
        && s.as_bytes()[s.len() - 1].is_ascii_alphanumeric()
        && !s.contains("..")
        && !s.contains("--")
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b".-".contains(&b))
}

pub fn string_map(v: &Value) -> bool {
    v.as_record()
        .is_some_and(|r| r.values().iter().all(|s| s.as_str().is_some()))
}

pub fn wire(key: &str, v: &Value) -> Option<String> {
    match key {
        "style" | "theme" => {
            v.as_record()?;
        }
        "files" if string_map(v) => {}
        "screens" => {
            let screens = v
                .as_list()?
                .iter()
                .map(|s| s.as_str().filter(|id| screen(id)))
                .collect::<Option<Vec<_>>>()?;
            return Some(screens.join(","));
        }
        "since" => {
            return match v {
                Value::Int(n) => Some(n.to_string()),
                Value::Double(n) => Some(format!("{n:?}")),
                _ => None,
            };
        }
        "budget" | "seconds" | "step" | "offset" | "to" | "points" | "color" | "steps"
        | "version" | "limit" | "tokens" | "width" => {
            return match v {
                Value::Int(n) if (0..=1_000_000).contains(n) => Some(n.to_string()),
                Value::Double(n) if n.fract() == 0. && (0.0..=1_000_000.).contains(n) => {
                    Some((*n as i64).to_string())
                }
                _ => None,
            };
        }
        "anonymize" | "discard" | "dry_run" | "fix" => {
            return if let Value::Bool(flag) = v {
                Some(flag.to_string())
            } else {
                None
            };
        }
        "variants"
            if v.as_list().is_some_and(|items| {
                (1..=12).contains(&items.len()) && items.iter().all(|v| v.as_record().is_some())
            }) => {}
        "edits"
            if v.as_list()
                .is_some_and(|items| items.iter().all(string_map)) => {}
        "files" | "variants" | "edits" => return None,
        _ => return v.as_str().map(str::to_owned),
    }
    Some(encode(v))
}

fn valid(method: &str, key: &str, s: &str) -> bool {
    let length = s.len();
    let number = |lo, hi| s.parse::<usize>().is_ok_and(|n| (lo..=hi).contains(&n));
    let skin = || {
        screen(s) && !s.bytes().any(|b| b.is_ascii_uppercase()) && !matches!(s, "builtin" | "add")
    };
    match key {
        "skin" => method == "contract_test" && s == "builtin" || skin(),
        "id" | "screen" | "component" => screen(s),
        "screens" => s.split(',').count() <= 4 && s.split(',').all(screen),
        "slot" => matches!(s, "settings" | "chatList.leading"),
        "brief" => length <= 1024 && !s.trim().is_empty(),
        "style" | "theme" => (2..=16384).contains(&length),
        "template" => s == "empty" || skin(),
        "source" if method == "skin_import" => (1..=2 << 20).contains(&length),
        "files" if method == "skin_import" => (2..=2 << 20).contains(&length),
        "source" if matches!(method, "skin_override" | "skin_add_screen") => {
            length <= 128 << 10 && !s.contains('\0')
        }
        "text" => length <= 4 << 20,
        "base64" => length <= ((4 << 20) + 2) / 3 * 4,
        "name" if method == "component" => {
            (1..=96).contains(&length) && s.bytes().all(|b| (32..=126).contains(&b))
        }
        "name" => project_name(s),
        "kind" => matches!(s, "plugin" | "screen"),
        "since" => s.parse::<f64>().is_ok_and(|n| n.is_finite() && n >= 0.),
        "variants" | "source" | "edits" => (1..=1 << 20).contains(&length) && !s.contains('\0'),
        "app" => app_id(s),
        "icon" => (1..=(256 << 10) / 3 * 4 + 4).contains(&length),
        "budget" => number(1, 12),
        "seconds" => number(1, 60),
        "direction" => matches!(s, "forward" | "back"),
        "mode" => matches!(s, "live" | "mock"),
        "discard" | "anonymize" | "dry_run" | "fix" => matches!(s, "true" | "false"),
        "step" | "offset" | "to" | "points" | "color" | "steps" | "version" => {
            (1..=7).contains(&length) && s.bytes().all(|b| b.is_ascii_digit())
        }
        "tokens" => number(256, 64000),
        "width" => number(1, 4096),
        "limit" => number(1, 40),
        _ => (1..=4096).contains(&length) && !s.contains('\0'),
    }
}

pub fn accept(method: &str, schema: &Value, args: &Parameters) -> bool {
    let required = list(schema, "required");
    let allowed = required.iter().chain(list(schema, "optional"));
    let has = |k: &str| args.contains_key(k);
    required.iter().all(|k| k.as_str().is_some_and(has))
        && args.iter().all(|(key, v)| {
            allowed.clone().any(|k| k.as_str() == Some(key.as_str())) && valid(method, key, v)
        })
        && match method {
            "tree" => has("project") != has("screen"),
            "check" => {
                ["project", "screen", "app", "skin"]
                    .iter()
                    .filter(|key| has(key))
                    .count()
                    == 1
            }
            "write_file" => has("text") != has("base64"),
            "skin_set_tokens" => has("style") || has("theme"),
            "skin_create" => has("brief") || has("template"),
            "skin_import" => has("source") != has("files"),
            _ => true,
        }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn command_fields_and_wire_parameter_validation() {
        let data = json::read(include_bytes!("../../resources/mcp.json"), 65536, 24, true).unwrap();
        let check = |method: &str, fields: &[(&str, &str)], ok: bool| {
            let args = fields
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect();
            assert_eq!(
                accept(method, data.field("arguments").field(method), &args),
                ok,
                "{method}"
            );
        };

        check(
            "edit_screen",
            &[
                ("id", "main.tabbar"),
                ("edits", "[]"),
                ("request", "r"),
                ("dry_run", "true"),
            ],
            true,
        );
        check(
            "check",
            &[("screen", "chatlist.list"), ("fix", "true")],
            true,
        );
        check("check", &[("skin", "desktop-base"), ("fix", "no")], false);
        check(
            "check",
            &[("project", "p"), ("screen", "chatlist.list")],
            false,
        );
        check("check", &[], false);
        check("history", &[("id", "components")], true);
        check("list_screens", &[], true);
        check(
            "write_screen",
            &[("id", "settings.main"), ("source", &"a".repeat(300000))],
            true,
        );
        check("component", &[("name", ".Card()")], true);
        check(
            "examples",
            &[("query", "transition(\"softGrow"), ("limit", "40")],
            true,
        );
        check("list_apps", &[], true);
        check(
            "create_app",
            &[
                ("app", "chats-glance"),
                ("title", "Chats Glance"),
                ("permissions", "chats.read"),
            ],
            true,
        );
        check(
            "write_app",
            &[("app", "my.app2"), ("source", "Text(\"Hi\")")],
            true,
        );
        check(
            "create_app",
            &[
                ("app", "abc"),
                ("title", "A"),
                ("icon", &"A".repeat((256 << 10) / 3 * 4 + 4)),
            ],
            true,
        );
        check("skin_create", &[("brief", "airy mint")], true);
        check(
            "skin_create",
            &[("skin", "violet"), ("template", "desktop-base")],
            true,
        );
        check(
            "skin_create",
            &[("template", "empty"), ("brief", "violet")],
            true,
        );
        check(
            "skin_screenshot",
            &[("skin", "desk"), ("screens", "settings.root,drawer")],
            true,
        );
        check(
            "skin_override",
            &[("skin", "desk"), ("component", "Row"), ("source", "")],
            true,
        );
        check(
            "skin_set_tokens",
            &[("skin", "desk"), ("theme", r#"{"icons":{}}"#)],
            true,
        );
        check("skin_contracts", &[], true);
        check(
            "skin_contracts",
            &[("query", "bubble"), ("skin", "desk")],
            true,
        );
        check("skin_delete", &[("skin", "desk")], true);
        check(
            "skin_import",
            &[("files", "{\"manifest.json\":\"{}\"}")],
            true,
        );
        check("skin_import", &[("source", "{}")], true);
        check(
            "task",
            &[("goal", "fix spacing"), ("screen", "s"), ("budget", "13")],
            false,
        );
        check("tree", &[("project", "x"), ("screen", "s")], false);
        check(
            "why",
            &[
                ("screen", "s"),
                ("element", "title"),
                ("question", "why"),
                ("tokens", "0"),
            ],
            false,
        );
        check("edit_screen", &[("id", "main.tabbar")], false);
        check("read_screen", &[("id", "a/b")], false);
        check("read_screen", &[("id", ".hidden")], false);
        check("goto", &[("id", "a"), ("version", "-1")], false);
        check("undo", &[("id", "a"), ("steps", "+1")], false);
        check(
            "write_screen",
            &[("id", "a"), ("source", &"a".repeat((1 << 20) + 1))],
            false,
        );
        check(
            "edit_screen",
            &[("id", "a"), ("edits", "[]"), ("dry_run", "1")],
            false,
        );
        check("list_screens", &[("project", "p")], false);
        check("current_screen", &[("id", "a")], false);
        check("examples", &[("query", "x"), ("limit", "0")], false);
        check("api", &[("query", "")], false);
        check("component", &[("name", "a\u{1}")], false);
        check("component", &[("name", &"a".repeat(97))], false);
        check("design_review", &[("id", "a/b")], false);
        check("design_review", &[("id", "a"), ("project", "p")], false);
        check("run_app", &[], false);
        check("run_app", &[("app", "Chats")], false);
        check("run_app", &[("app", "ab")], false);
        check("run_app", &[("app", "../x")], false);
        check("run_app", &[("app", "a--b")], false);
        check("run_app", &[("app", "app-")], false);
        check("run_app", &[("app", "1app")], false);
        check("create_app", &[("app", "abc")], false);
        check(
            "create_app",
            &[
                ("app", "abc"),
                ("title", "A"),
                ("icon", &"A".repeat((256 << 10) / 3 * 4 + 5)),
            ],
            false,
        );
        check("write_app", &[("app", "abc"), ("source", "")], false);
        check("stop_app", &[("app", "abc"), ("project", "p")], false);
        check("skin_read", &[("skin", "../file")], false);
        check(
            "skin_add_screen",
            &[
                ("skin", "desk"),
                ("screen", "drawer"),
                ("source", "Text(1)"),
                ("slot", "passcode"),
            ],
            false,
        );
        check(
            "skin_screenshot",
            &[("skin", "desk"), ("screens", "a,b,c,d,e")],
            false,
        );
        check(
            "skin_override",
            &[
                ("skin", "desk"),
                ("component", "Row"),
                ("source", &"a".repeat((128 << 10) + 1)),
            ],
            false,
        );
        check(
            "skin_export",
            &[("skin", "desk"), ("path", "/tmp/example")],
            false,
        );
        check("skin_create", &[], false);
        check("skin_create", &[("template", "Desktop-Base")], false);
        check("skin_create", &[("template", "builtin")], false);
        check("skin_set_tokens", &[("skin", "desk")], false);
        check("skin_contracts", &[("skin", "../desk")], false);
        check("skin_delete", &[], false);
        check("skin_delete", &[("skin", "builtin")], false);
        check("skin_import", &[], false);
        check("skin_import", &[("files", "{}"), ("source", "{}")], false);
    }
}
