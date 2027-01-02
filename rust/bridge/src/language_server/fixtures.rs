use super::steps;
use loom_compiler::{Value, language::Fields};

pub(super) fn call(request: &Value) -> Result<String, String> {
    let name = request.string("name").ok_or("missing name")?;
    let count = request
        .integer("count")
        .and_then(|n| usize::try_from(n).ok())
        .ok_or("missing count")?;
    if let Some(kind) = request.string("function") {
        use loom_compiler::DocumentFunction;
        let function = match kind {
            "pure" => Some(DocumentFunction::Pure {
                index: 0,
                arity: request
                    .integer("arity")
                    .and_then(|n| usize::try_from(n).ok())
                    .ok_or("missing arity")?,
            }),
            "async" | "action" => Some(DocumentFunction::Action {
                asynchronous: kind == "async",
            }),
            "higherOrder" => Some(DocumentFunction::HigherOrder),
            _ => None,
        };
        steps::invocation(name, count, function, || kind == "handler")?;
        return Ok(String::new());
    }
    if let Some(command) = request.string("expectation") {
        steps::expect_count(command, name, request.field("expected"), count)?;
        return Ok(String::new());
    }
    Err("missing step operation".into())
}

use loom_runtime::session::{Input, packet};

fn value(input: Input<'_>) -> Value {
    match input {
        Input::Bool(v) => Value::Bool(v),
        Input::Int(v) => Value::Int(v),
        Input::Double(v) => Value::Double(v),
        Input::Text(v) => Value::string(v),
        Input::List(items) => Value::list(items.iter().copied().map(value).collect()),
        Input::Record(pairs) => Value::Record(loom_compiler::Record::from_pairs(
            pairs.iter().map(|(k, v)| ((*k).into(), value(*v))),
        )),
        _ => Value::Null,
    }
}

pub(super) fn on_page(bytes: &[u8]) -> Option<Result<String, String>> {
    packet::unpacked(bytes, 2_000_000, |value| {
        let Input::List([Input::Int(page), Input::Text(id), instance, argument]) = value else {
            return None;
        };
        crate::with_page_snapshot(*page as u64, |snapshot| {
            let runtime = snapshot.session;
            let instances = runtime.instances();
            let rows = steps::Rows {
                runtime,
                page: snapshot.layout,
            };
            if let Input::Bool(scrolls) = argument {
                let listed = rows.listed((!scrolls).then_some(id));
                let listed: Vec<_> = listed.iter().map(u64::to_string).collect();
                return Some(Ok(format!("[{}]", listed.join(","))));
            }
            let at = match instance {
                Input::Int(instance) => instances
                    .iter()
                    .position(|item| item.identity.0 == *instance as u64)?,
                Input::Null => {
                    snapshot.layout.unique_instance(runtime, id, None).ok()?[0]? as usize
                }
                _ => return None,
            };
            match argument {
                Input::Int(to) => Some(match rows.plan(at, *to) {
                    Ok(Some((owner, from))) => Ok(format!("[6,{owner},{from},{to}]")),
                    Ok(None) => Ok("[]".into()),
                    Err(reason) => Err(format!("cannot move #{id}: {reason}")),
                }),
                Input::Text(option) => {
                    Some(steps::reveal(runtime, at, id, option).and_then(|row| {
                        if matches!(instance, Input::Null) && row != at {
                            return Err(steps::no_reveal(id));
                        }
                        Ok(format!("[{}]", instances[row].identity.0))
                    }))
                }
                _ => None,
            }
        })?
    })?
}

fn target(command: &str, id: &str, fields: &[Input<'_>]) -> Option<Result<String, String>> {
    let [
        Input::Int(kind),
        Input::Bool(secret),
        Input::Bool(disabled),
        reason,
        Input::Int(duplicates),
        issue,
        Input::Double(index),
        Input::Int(count),
        Input::Text(text),
    ] = fields
    else {
        return None;
    };
    Some((|| {
        let kind = u8::try_from(*kind).map_err(|_| steps::missing(command, id))?;
        steps::check_kind(command, id, kind)?;
        if let Input::Text(reason) = reason {
            let suffix = steps::duplicates(id, *duplicates as usize);
            return Err(format!(
                "cannot {} #{id}: {reason}{suffix}",
                steps::verb(command)
            ));
        }
        if command == "type" {
            steps::typing(id, kind, *secret, *disabled)?;
        }
        if let Input::Text(issue) = issue {
            return Err(issue.to_string());
        }
        if command == "select" {
            steps::select_index(id, *index, *count as usize, || text.to_string())?;
        }
        Ok(String::new())
    })())
}

pub(super) fn plan(bytes: &[u8]) -> Option<Result<String, String>> {
    packet::unpacked(bytes, 2_000_000, |input| {
        if let Input::List([Input::Text("action"), action]) = input {
            return Some(steps::plan_action(&value(*action)).map(|planned| {
                let mut out = String::new();
                loom_compiler::json::write_value(&planned.to_value(), &mut out);
                out
            }));
        }
        if let Input::List(
            [
                Input::Bool(setup),
                Input::Text(name),
                Input::List(pos),
                Input::Record(named),
            ],
        ) = input
        {
            let keys = named.iter().map(|(k, _)| *k).collect::<Vec<_>>();
            let args = pos.iter().copied().map(value).collect::<Vec<_>>();
            return Some(steps::identifier(name, &args, &keys, *setup).map(str::to_owned));
        }
        if let Input::List([Input::Text(name), Input::Text(id), fields @ ..]) = input {
            return target(name, id, fields);
        }
        None
    })?
}

#[cfg(test)]
mod tests {
    use super::*;
    use loom_compiler::language::Fields;

    #[test]
    fn nested_action_input_converts_and_plans_through_steps() {
        let args = [Input::Int(7), Input::Text("ok")];
        let payload = [
            ("name", Input::Text("save")),
            ("args", Input::List(&args)),
        ];
        let action = [("handle", Input::Record(&payload))];
        let planned = steps::plan_action(&value(Input::Record(&action))).unwrap();
        let encoded = planned.to_value();
        assert_eq!(encoded.string("command"), Some("handle"));
        assert_eq!(encoded.string("id"), Some("save"));
        assert_eq!(
            encoded.field("args").as_list().unwrap(),
            &[Value::Int(7), Value::string("ok")]
        );
    }
}


