use loom_compiler::{
    Action, ActionOp, AwaitSite, Document, Expr, Instr, Overlap, TimerKind, TimerTarget, Trust,
    libraries::{Libraries, Library},
};
use loom_tools::overrides::checks::{LibraryCheck, sensitive_functions};

fn compile_with_libraries(source: &str, libraries: &Libraries) -> Document {
    loom_compiler::compile(
        source,
        &loom_compiler::Options {
            trust: Trust::App,
            prelude: None,
            libraries,
            resolver: None,
            source_id: None,
            lints: false,
            pixels: false,
        },
    )
    .unwrap()
    .document
}

#[test]
fn timer_checks_host_action_access_in_async_action() {
    let mut libraries = Libraries::standard();
    let manifest = r#"{"name":"demo","functions":[{"name":"demo.op","kind":"async","access":"public","parameters":[]},{"name":"demo.op","kind":"action","access":"app","parameters":[]}]}"#;
    libraries.declare(Library::from_json(manifest).unwrap());
    let sensitive = sensitive_functions(&libraries);
    let source = "import demo\nstate x = 0\nButton(\"go\", onTap: { let _ = await demo.op(); after(1) { demo.op() } })";
    let document = compile_with_libraries(source, &libraries);
    let has_timer_host = document.actions.iter().any(|action| {
        action.ops.iter().any(|op| {
            matches!(
                op,
                ActionOp::Timer { ops, .. }
                    if ops.iter().any(|inner| matches!(inner, ActionOp::Host { .. }))
            )
        })
    });
    assert!(has_timer_host);
    let violation = LibraryCheck {
        libraries: &libraries,
        sensitive: &sensitive,
        refuses_sensitive: true,
    }
    .violation(&document, Trust::User);
    assert_eq!(
        violation.as_deref(),
        Some("demo.op needs app access; this screen is user")
    );
}

#[test]
fn timer_checks_await_host_access_in_async_action() {
    let mut libraries = Libraries::standard();
    let manifest = r#"{"name":"demo","functions":[{"name":"demo.op","kind":"pure","access":"public","parameters":[]},{"name":"demo.op","kind":"async","access":"app","parameters":[]}]}"#;
    libraries.declare(Library::from_json(manifest).unwrap());
    let sensitive = sensitive_functions(&libraries);
    let mut document = compile_with_libraries("Text(\"ok\")", &libraries);
    document.functions.push("demo.op".into());
    document.exprs.push(Expr::new(vec![Instr::Host(0, 0)]));
    document.actions.push(Action {
        overlap: Overlap::Together,
        ops: vec![ActionOp::Timer {
            kind: TimerKind::After,
            key: None,
            delay: 0,
            target: TimerTarget::Discard,
            ops: vec![ActionOp::AwaitHost {
                function: 0,
                args: vec![],
                site: AwaitSite {
                    timeout: -1,
                    waits: false,
                    result_local: -1,
                    resume: -1,
                    catch_local: -1,
                    on_error: -1,
                },
            }],
        }],
    });
    let violation = LibraryCheck {
        libraries: &libraries,
        sensitive: &sensitive,
        refuses_sensitive: true,
    }
    .violation(&document, Trust::User);
    assert_eq!(
        violation.as_deref(),
        Some("demo.op needs app access; this screen is user")
    );
}
