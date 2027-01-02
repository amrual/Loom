#![forbid(unsafe_code)]

use loom_compiler::{Record, Value, json, service};
use std::thread;

fn request_compile(source: &str) -> Result<Vec<u8>, String> {
    let request = Value::Record(Record::from_pairs([
        ("operation".into(), "compile".into()),
        ("source".into(), source.into()),
        ("trust".into(), "app".into()),
    ]));
    let encoded = json::encode(&request).ok_or_else(|| "encode failed".to_owned())?;
    let none = |_, _| None;
    let bytes = service::request(encoded.as_bytes(), &none)
        .ok_or_else(|| "service request failed".to_owned())?;
    let split = bytes
        .iter()
        .position(|&byte| byte == b'\n')
        .ok_or_else(|| "missing header newline".to_owned())?;
    let reply = json::read(&bytes[..split], 1 << 20, 16, true)
        .ok_or_else(|| "invalid reply json".to_owned())?
        .as_record()
        .ok_or_else(|| "reply is not a record".to_owned())?
        .clone();
    if let Some(failure) = reply.get("failure").and_then(Value::as_record) {
        return Err(failure.get("message").unwrap().text());
    }
    Ok(bytes[split + 1..].to_vec())
}

fn direct_compile(source: &str) -> Vec<u8> {
    request_compile(source).unwrap()
}

fn parenthesized(depth: usize) -> String {
    format!(
        "Text(str({}1{}))",
        "(1 + ".repeat(depth),
        ")".repeat(depth)
    )
}

fn calls(depth: usize) -> String {
    format!(
        "Text(str({}2{}))",
        "abs(1 - ".repeat(depth),
        ")".repeat(depth)
    )
}

fn user_calls(depth: usize) -> String {
    format!(
        "func step(x) = x * 2 - 1\nText(str({}1{}))",
        "step(".repeat(depth),
        ")".repeat(depth)
    )
}

fn chain(operators: usize) -> String {
    let ops = [" + ", " * ", " - "];
    let mut source = String::from("Text(str(1");
    for i in 0..operators {
        source.push_str(ops[i % 3]);
        source.push('2');
    }
    source.push_str("))");
    source
}

fn nested(opening: &str, depth: usize, inside: &str) -> String {
    format!(
        "{opening}{inside}{closing}",
        opening = format!("{opening} {{ ").repeat(depth),
        closing = " }".repeat(depth)
    )
}

fn deepest(make: impl Fn(usize) -> String) -> (usize, String) {
    for depth in (1..=128).rev() {
        let source = make(depth);
        if request_compile(&source).is_ok() {
            return (depth, source);
        }
    }
    (0, make(0))
}

#[test]
fn deeply_nested_arithmetic_compiles_on_workers() {
    let cases = [
        deepest(parenthesized),
        deepest(calls),
        deepest(user_calls),
        deepest(chain),
    ];
    let depths: Vec<usize> = cases.iter().map(|(depth, _)| *depth).collect();
    assert_eq!(depths, [128 / 2 - 3, 128 / 2 - 3, 128 / 2 - 3, 128]);
    let expected: Vec<Vec<u8>> = cases.iter().map(|(_, source)| direct_compile(source)).collect();
    thread::scope(|scope| {
        let handles: Vec<_> = (0..12)
            .map(|index| {
                let variant = index % cases.len();
                let source = cases[variant].1.as_str();
                let want = expected[variant].as_slice();
                scope.spawn(move || {
                    assert_eq!(direct_compile(source).as_slice(), want);
                })
            })
            .collect();
        for handle in handles {
            handle.join().unwrap();
        }
    });
}

#[test]
fn deeply_nested_views_and_actions_compile_on_a_one_mib_stack() {
    let found = [
        deepest(|d| nested("VStack", d, "Text(\"a\")")),
        deepest(|d| format!("state on = true\n{}", nested("if on", d, "Text(\"a\")"))),
        deepest(|d| {
            format!(
                "state list = [1, 2]\n{}",
                nested("for item in list", d, "Text(\"a\")")
            )
        }),
        deepest(|d| {
            format!(
                "state on = true\nButton(\"a\") {{ {} }}",
                nested("if on", d, "on = false")
            )
        }),
    ];
    let depths: Vec<usize> = found.iter().map(|(depth, _)| *depth).collect();
    assert_eq!(depths, [128 - 3, 128 - 3, 128 - 3, 128 - 4]);
    let mut sources: Vec<String> = found.into_iter().map(|(_, source)| source).collect();
    sources.push(format!(
        "component Card() {{ VStack {{ content }} }}\n{}",
        nested("Card", 31, "Text(\"a\")")
    ));
    let mut chain_source = String::new();
    for i in 0..31 {
        chain_source.push_str(&format!(
            "component Card{i}() {{ VStack {{ Card{}() }} }}\n",
            i + 1
        ));
    }
    chain_source.push_str("component Card31() { Text(\"a\") }\nCard0()");
    sources.push(chain_source);
    for source in sources {
        let prefix = source.chars().take(60).collect::<String>();
        let handle = thread::Builder::new()
            .stack_size(1 << 20)
            .spawn(move || request_compile(&source))
            .unwrap();
        assert!(handle.join().unwrap().is_ok(), "{prefix}");
    }
}
