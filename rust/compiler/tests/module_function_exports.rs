#![forbid(unsafe_code)]

use loom_compiler::{
    ActionOp, CompileError, Document, ModuleSource, Options, Trust, compile,
    libraries::{Libraries, Library},
};

fn libraries() -> Libraries {
    let mut libs = Libraries::standard();
    libs.declare(
        Library::from_json(
            r#"{"name":"api","functions":[
                {"name":"ping","parameters":["message"],"kind":"action"},
                {"name":"fetch","parameters":["id"],"kind":"async"},
                {"name":"format","parameters":["value"],"kind":"pure"}
            ]}"#,
        )
        .unwrap(),
    );
    libs
}

fn compile_with_modules(
    source: &str,
    modules: &[(&str, &str)],
) -> Result<Document, CompileError> {
    let libs = libraries();
    let resolver = |path: &str, _: Option<&str>| {
        modules
            .iter()
            .find(|(candidate, _)| *candidate == path)
            .map(|(id, text)| ModuleSource {
                id: (*id).to_owned(),
                text: (*text).to_owned(),
            })
            .ok_or_else(|| format!("missing module {path}"))
    };
    let options = Options {
        trust: Trust::App,
        prelude: None,
        libraries: &libs,
        resolver: Some(&resolver),
        source_id: None,
        lints: false,
        pixels: false,
    };
    compile(source, &options).map(|compiled| compiled.document)
}

fn has_host_call(document: &Document, function_name: &str) -> bool {
    let Some(target) = document
        .functions
        .iter()
        .position(|name| name.as_ref() == function_name)
    else {
        return false;
    };
    let target = target as i32;
    fn visits(ops: &[ActionOp], target: i32) -> bool {
        ops.iter().any(|op| match op {
            ActionOp::Host { function, .. } => *function == target,
            ActionOp::Animate { ops, .. } | ActionOp::Timer { ops, .. } => visits(ops, target),
            ActionOp::IfElse { then, otherwise, .. } => visits(then, target) || visits(otherwise, target),
            _ => false,
        })
    }
    document.actions.iter().any(|action| visits(&action.ops, target))
}

#[test]
fn module_exports_remain_strictly_pure() {
    let kit = r#"import api
func title() = "Title"
func notify(message: string) { api.ping(message) }
func relay(message: string) { notify(message) }
func multi(message: string) {
    api.ping(message)
    api.ping(message)
}
func announce(message: string) { emit("note", message) }
async func refresh(id: int) { await api.fetch(id) }"#;
    let mid = r#"import Leaf from "./kit.loom"
func relay(message: string) { Leaf.notify(message) }"#;
    let modules = [("./kit.loom", kit), ("./mid.loom", mid)];
    let module_export_error = |alias: &str, name: &str| {
        format!(
            "{alias}.{name} is not a function {alias} exports: a module exports pure functions only, whose body is an expression or lets and ifs where every path returns"
        )
    };

    for (source, expected) in [
        (
            "import M from \"./kit.loom\"\non tap() { M.notify(\"hi\") }\nText(\"ok\")",
            module_export_error("M", "notify"),
        ),
        (
            "import M from \"./kit.loom\"\non tap() { await M.notify(\"hi\") }\nText(\"ok\")",
            module_export_error("M", "notify"),
        ),
        (
            "import M from \"./kit.loom\"\nText(M.notify(\"hi\"))",
            module_export_error("M", "notify"),
        ),
        (
            "import M from \"./kit.loom\"\non tap() { M.relay(\"hi\") }\nText(\"ok\")",
            module_export_error("M", "relay"),
        ),
        (
            "import Mid from \"./mid.loom\"\non tap() { Mid.relay(\"hi\") }\nText(\"ok\")",
            module_export_error("Leaf", "notify"),
        ),
        (
            "import \"./kit.loom\"\non tap() { notify(\"hi\") }\nText(\"ok\")",
            "unknown function notify".to_owned(),
        ),
        (
            "import \"./kit.loom\"\non tap() { await notify(\"hi\") }\nText(\"ok\")",
            "unknown function notify".to_owned(),
        ),
        (
            "import \"./kit.loom\"\nText(notify(\"hi\"))",
            "unknown function notify".to_owned(),
        ),
        (
            "import M from \"./kit.loom\"\nfunc dispatch(msg: string) {\n  let text = upper(msg)\n  M.notify(text)\n}\non tap() { dispatch(\"hi\") }\nText(\"ok\")",
            module_export_error("M", "notify"),
        ),
        (
            "import \"./kit.loom\"\nfunc dispatch(msg: string) {\n  let text = upper(msg)\n  notify(text)\n}\non tap() { dispatch(\"hi\") }\nText(\"ok\")",
            "unknown function notify".to_owned(),
        ),
        (
            "import M from \"./kit.loom\"\non tap() { M.title() }\nText(\"ok\")",
            "M.title returns a value; use it in an expression".to_owned(),
        ),
        (
            "import M from \"./kit.loom\"\non tap() { await M.title() }\nText(\"ok\")",
            "M.title is not async; remove `await`".to_owned(),
        ),
        (
            "import \"./kit.loom\"\non tap() { title() }\nText(\"ok\")",
            "title returns a value; use it in an expression".to_owned(),
        ),
        (
            "import \"./kit.loom\"\non tap() { await title() }\nText(\"ok\")",
            "title is not async; remove `await`".to_owned(),
        ),
        (
            "import M from \"./kit.loom\"\non tap() { M.multi(\"hi\") }\nText(\"ok\")",
            module_export_error("M", "multi"),
        ),
        (
            "import M from \"./kit.loom\"\nText(M.multi(\"hi\"))",
            module_export_error("M", "multi"),
        ),
        (
            "import M from \"./kit.loom\"\non tap() { M.announce(\"hi\") }\nText(\"ok\")",
            module_export_error("M", "announce"),
        ),
        (
            "import M from \"./kit.loom\"\non tap() { await M.refresh(1) }\nText(\"ok\")",
            module_export_error("M", "refresh"),
        ),
        (
            "import M from \"./kit.loom\"\non tap() { M.refresh(1) }\nText(\"ok\")",
            module_export_error("M", "refresh"),
        ),
        (
            "import M from \"./kit.loom\"\non tap() { M.missing() }\nText(\"ok\")",
            module_export_error("M", "missing"),
        ),
    ] {
        let err = compile_with_modules(source, &modules).unwrap_err();
        assert_eq!(err.message, expected, "{source}");
    }
}

#[test]
fn local_action_notify_runs_alongside_unaliased_import_of_pure_notify() {
    let direct_pure = "func notify(x: int) -> int = x + 1";
    let single_call_pure = "func bump(x: int) -> int = x + 1\nfunc notify(x: int) -> int { bump(x) }";
    let modules = [("./pure.loom", direct_pure), ("./single.loom", single_call_pure)];

    for path in ["./pure.loom", "./single.loom"] {
        compile_with_modules(
            &format!(
                "import \"{path}\"\nstate count = 0\nfunc notify() {{ count += 1 }}\non load() {{ notify() }}\nText(str(notify(count)))"
            ),
            &modules,
        )
        .unwrap_or_else(|e| panic!("{path} direct local action: {e}"));

        let host_doc = compile_with_modules(
            &format!(
                "import api\nimport \"{path}\"\nfunc notify(message: string) {{ api.ping(message) }}\non load() {{ notify(\"hi\") }}\nText(str(notify(1)))"
            ),
            &modules,
        )
        .unwrap_or_else(|e| panic!("{path} host local action: {e}"));
        assert!(has_host_call(&host_doc, "api.ping"));

        compile_with_modules(
            &format!(
                "import \"{path}\"\nstate count = 0\nfunc notify() {{ count += 1 }}\nfunc wrapper() {{ notify() }}\non load() {{ wrapper() }}\nText(str(notify(count)))"
            ),
            &modules,
        )
        .unwrap_or_else(|e| panic!("{path} local single-call wrapper: {e}"));

        compile_with_modules(
            &format!(
                "import \"{path}\"\nstate count = 0\nfunc notify() {{ count += 1 }}\nfunc dispatch() {{\n  let step = 1\n  notify()\n}}\non load() {{ dispatch() }}\nText(str(notify(count)))"
            ),
            &modules,
        )
        .unwrap_or_else(|e| panic!("{path} local bindings wrapper: {e}"));

        compile_with_modules(
            &format!(
                "import api\nimport \"{path}\"\nstate count = 0\nasync func notify() {{\n  await api.fetch(1)\n  count += 1\n}}\non load() {{ await notify() }}\nText(str(notify(count)))"
            ),
            &modules,
        )
        .unwrap_or_else(|e| panic!("{path} local async action: {e}"));

        let pure_call_err = compile_with_modules(
            &format!("import \"{path}\"\non load() {{ notify(1) }}\nText(\"ok\")"),
            &modules,
        )
        .unwrap_err();
        assert_eq!(pure_call_err.message, "notify returns a value; use it in an expression");

        let pure_await_err = compile_with_modules(
            &format!("import \"{path}\"\non load() {{ await notify(1) }}\nText(\"ok\")"),
            &modules,
        )
        .unwrap_err();
        assert_eq!(pure_await_err.message, "notify is not async; remove `await`");
    }
}

#[test]
fn pure_single_call_module_wrappers_promote_and_typecheck() {
    let leaf = r#"import api
enum Status { idle, done(string) }
func double(x: int) -> int = x * 2
func quad(x: int) -> int { double(double(x)) }
func formatted(value: string) -> string { api.format(value) }
func identity<T>(x: T) -> T = x
func apply(x: int, f: fn) -> int = f(x)"#;
    let mid = r#"import Leaf from "./leaf.loom"
func wrap(x: int) -> int { Leaf.quad(x) }
func make(x: string) -> Leaf.Status { Leaf.Status.done(x) }
func idWrap<T>(x: T) -> T { Leaf.identity(x) }
func applyWrap(x: int, f: fn) -> int { Leaf.apply(x, f) }"#;
    let bad = r#"func helper(x: string) -> string = x
func broken(item: MissingType) { helper(item) }"#;
    let modules = [("./leaf.loom", leaf), ("./mid.loom", mid), ("./bad.loom", bad)];

    compile_with_modules(
        r#"import Leaf from "./leaf.loom"
import Mid from "./mid.loom"
func localWrap(x: int) -> int { Leaf.double(x) }
func localMake(x: string) -> Leaf.Status { Leaf.Status.done(x) }
state s: Leaf.Status = Mid.make("ok")
state localS: Leaf.Status = localMake("ok")
Text("\(localWrap(3)):\(Mid.wrap(3)):\(Leaf.formatted("a")):\(Mid.idWrap(5)):\(Mid.applyWrap(4, n => n + 1))")"#,
        &modules,
    )
    .unwrap();

    for (source, expected) in [
        (
            "import Leaf from \"./leaf.loom\"\nText(str(Leaf.quad(\"bad\")))",
            "expected int, got string",
        ),
        (
            "import Leaf from \"./leaf.loom\"\nText(Leaf.formatted(42))",
            "expected string, got int",
        ),
        (
            "import Mid from \"./mid.loom\"\nText(str(Mid.wrap(\"bad\")))",
            "expected int, got string",
        ),
        (
            "import Leaf from \"./leaf.loom\"\nfunc wrap(x: int) -> int { Leaf.double(x) }\nText(str(wrap(\"bad\")))",
            "expected int, got string",
        ),
    ] {
        let err = compile_with_modules(source, &modules).unwrap_err();
        assert_eq!(err.message, expected, "{source}");
    }

    let missing = compile_with_modules("import M from \"./bad.loom\"\nText(\"ok\")", &modules).unwrap_err();
    assert_eq!(missing.message, "unknown type MissingType");
    assert_eq!(missing.file.as_deref(), Some("./bad.loom"));
}

#[test]
fn missing_module_constants_name_the_module_and_the_constant() {
    let theme = "let accent = \"red\"\nfunc twice(x: int) -> int = x * 2\nlet size = [width: 4]";
    let card = "import theme from \"./theme.loom\"\ncomponent Card() {\n  Text(theme.zz)\n}";
    let modules = [("./theme.loom", theme), ("./card.loom", card)];
    let import = "import theme from \"./theme.loom\"\n";
    for (body, member, line) in [
        ("Text(theme.zz)", "zz", 2),
        ("Text(\"\\(theme.zz)\")", "zz", 2),
        ("Text(\"a\")\n  .color(theme.acent)", "acent", 3),
        ("state x = 0\non tap() { x = theme.zz }\nText(str(x))", "zz", 3),
        ("func f() -> int = theme.zz + 1\nText(str(f()))", "zz", 2),
        ("Text(str(theme.zz.width))", "zz", 2),
        ("Text(str(theme.twice))", "twice", 2),
    ] {
        let source = format!("{import}{body}");
        let error = compile_with_modules(&source, &modules).unwrap_err();
        assert_eq!(error.message, format!("theme exports no constant {member}"), "{source}");
        assert_eq!(error.line, line, "{source}");
    }
    let error = compile_with_modules("import \"./card.loom\"\nCard()", &modules).unwrap_err();
    assert!(error.message.contains("theme exports no constant zz"), "{}", error.message);
    for body in [
        "Text(theme.accent + str(theme.size.width) + str(theme.twice(2)))",
        "state theme = [zz: 1]\nText(str(theme.zz))",
        "component C(theme) { Text(theme.zz) }\nC(theme: [zz: \"a\"])",
    ] {
        let source = format!("{import}{body}");
        assert!(compile_with_modules(&source, &modules).is_ok(), "{source}");
    }
}

#[test]
fn an_unknown_name_in_an_argument_that_nothing_reads_is_reported() {
    let kit = "func first(a: int, b: int) -> int = a\ncomponent Row(title, note) { Text(title) }";
    let modules = [("./kit.loom", kit)];
    let c = "component C(a) { Text(\"x\") }\n";
    let large = "component C(a) { VStack { Text(\"1\") Text(\"2\") Text(\"3\") Text(\"4\") } }\n";
    for (source, line, column) in [
        ("func f(a: int) -> int = 1\nText(str(f(missing)))".to_owned(), 2, 12),
        ("func f(a: int) -> int = 1\nText(str(f(1 + missing)))".into(), 2, 16),
        (format!("{c}C(a: missing)"), 2, 6),
        (format!("{c}C(a: [1, missing])"), 2, 10),
        (format!("{c}C(a: [title: \"t\", pick: missing])"), 2, 25),
        (format!("{c}C(a: x => x + missing)"), 2, 15),
        (format!("{c}C(a: missing.title)"), 2, 6),
        ("component C(a = missing) { Text(\"x\") }\nC()".into(), 1, 17),
        (format!("{c}component D(b) {{ C(a: b) }}\nD(b: missing)"), 3, 6),
        (format!("{c}component D(b) {{ C(a: missing) }}\nD(b: 1)"), 2, 23),
        (format!("{large}C(a: 1)\nC(a: missing)"), 3, 6),
        ("import kit from \"./kit.loom\"\nText(str(kit.first(1, missing)))".into(), 2, 23),
        ("import \"./kit.loom\"\nRow(title: \"a\", note: missing)".into(), 2, 23),
    ] {
        let error = compile_with_modules(&source, &modules).unwrap_err();
        assert_eq!(error.message, "unknown name missing", "{source}");
        assert_eq!((error.line, error.column), (line, column), "{source}");
    }
}

#[test]
fn a_known_name_in_an_argument_that_nothing_reads_is_accepted() {
    let kit = "export let size = 4\nenum Tone { calm, loud(string) }\nfunc twice(x: int) -> int = x * 2\ncomponent Row(title, pick = twice, tone = Tone.calm, room = size) { Text(title) }\ncomponent Outer(pick) { Row(title: \"a\", pick: pick) }";
    let modules = [("./kit.loom", kit)];
    let c = "component C(a) { Text(\"x\") }\n";
    let nested = "component D(b) { C(a: b) }\ncomponent E(c) { D(b: c) }\n";
    let double = "func double(x: int) -> int = x * 2\n";
    let import = "import K from \"./kit.loom\"\n";
    for source in [
        "state x = 0\nfunc f(a: int) -> int = 1\nText(str(f(x)))".to_owned(),
        format!("state x = 0\n{c}C(a: $x)"),
        format!("state x = 0\n{c}{nested}E(c: $x)"),
        format!("{c}C(a: x => x + 1)"),
        format!("{c}{nested}D(b: x => x + 1)"),
        format!("{c}{nested}E(c: (x, y) => [x, y].map(z => z + x))"),
        format!("{c}C(a: [pick: x => x + 1, list: [1, 2].map(y => y * 2)])"),
        format!("{c}{nested}E(c: [x => x + 1, x => x + 2])"),
        format!("{double}{c}C(a: double)"),
        format!("{double}{c}{nested}E(c: double)"),
        format!("{double}{c}{nested}E(c: [pick: double, all: [double, double]])"),
        format!("state on = true\n{double}{c}{nested}E(c: on ? double : (x => x))"),
        format!("{double}{c}C(a: [1, 2].map(double))"),
        format!("{c}{nested}for i in [1, 2] {{ E(c: i) }}"),
        format!("state rows = [1, 2]\n{c}component D() {{ C(a: i) }}\nfor i in rows {{ D() }}"),
        format!("{double}component C(a, b = a, pick = double, last = [a, b]) {{ Text(\"x\") }}\nC(a: x => x)"),
        "component A(a) { Text(\"x\") }\ncomponent B(a) { A(a: a) }\nB(a: x => x)".into(),
        "component A(a, n) { if n > 0 { A(a: a, n: n - 1) } }\nA(a: x => x, n: 3)".into(),
        "component A(a, b, n) { if n > 0 { A(a: b, b: a, n: n - 1) } }\nA(a: x => x, b: 1, n: 3)".into(),
        format!("enum Kind {{ one, two(string) }}\nstate k: Kind = Kind.two(\"t\")\n{c}{nested}E(c: match(k, Kind.two, t => t, \"none\"))\nE(c: Kind.one)\nE(c: Kind.allCases)"),
        format!("type Item {{ id: int }}\nstate text = \"{{}}\"\n{c}C(a: jsonDecode(text, Item))"),
        format!("state x = 0\nfunc bump() {{ x += 1 }}\n{c}{nested}E(c: bump)"),
        format!("let size = 4\n{c}{nested}E(c: size + 1)"),
        format!("{c}C(a: focusedField)"),
        format!("{import}{c}{nested}E(c: K.twice)\nE(c: K.size)\nE(c: K.Tone.calm)\nE(c: [K.twice, x => K.twice(x)])"),
        "import \"./kit.loom\"\nRow(title: \"a\")\nRow(title: \"a\", pick: twice, tone: Tone.calm)\nOuter(pick: x => x)".into(),
    ] {
        let result = compile_with_modules(&source, &modules);
        assert!(result.is_ok(), "{source}: {}", result.unwrap_err().message);
    }
}

#[test]
fn await_in_an_argument_that_nothing_reads_is_rejected() {
    let modules = [];
    for (source, line, column) in [
        ("func f(a: int) -> int = 1\nText(str(f(await Foo.bar())))", 2, 12),
        ("func pick(r) = r.a\nText(str(pick([\"a\": 1, \"b\": await Foo.bar()])))", 2, 29),
        ("component C(a) { Text(\"x\") }\nC(a: await Foo.bar())", 2, 6),
        ("component C(a) { Text(\"x\") }\nC(a: x => await Foo.bar())", 2, 11),
    ] {
        let error = compile_with_modules(source, &modules).unwrap_err();
        assert_eq!(error.message, "await is only allowed inside actions", "{source}");
        assert_eq!((error.line, error.column), (line, column), "{source}");
    }
    let mut libraries = Libraries::standard();
    libraries.declare(loom_compiler::libraries::Library::from_json(
        r#"{"name":"demo","functions":[{"name":"fetch","kind":"async","params":[],"returnType":"int"}]}"#,
    ).unwrap());
    let source = "import demo\nfunc f(a: int) -> int = 1\nButton(\"Go\") { let x = f(await demo.fetch()) }";
    let compiled = compile(source, &Options {
        trust: Trust::App,
        prelude: None,
        libraries: &libraries,
        resolver: None,
        source_id: None,
        lints: false,
        pixels: false,
    });
    if let Err(error) = compiled {
        panic!("{source}: {}", error.message);
    }
}

#[test]
fn match_lookup_uses_the_calling_modules_symbol() {
    let builtin_in_module = concat!(
        "enum Kind { one, two(string) }\n",
        "func label() = match(Kind.two(\"hi\"), Kind.two, t => t, \"none\")\n",
    );
    let user_in_module = concat!(
        "func match(a, b, c, d) = a + b + c + d\n",
        "func total() = match(1, 2, 3, 4)\n",
    );
    let async_in_module = concat!(
        "import api\n",
        "enum Kind { one, two(string) }\n",
        "component Card() {\n",
        "    Button(\"Go\") { let value = match(Kind.one, Kind.two, t => t, await api.fetch(1)) }\n",
        "}\n",
    );
    let modules = [
        ("./builtin.loom", builtin_in_module),
        ("./user.loom", user_in_module),
        ("./async.loom", async_in_module),
    ];
    let mut failures = Vec::new();
    for (name, source) in [
        ("builtin_in_module", "import B from \"./builtin.loom\"\nfunc match(x) = x + 1\nText(B.label())"),
        ("user_in_module", "import U from \"./user.loom\"\nText(str(U.total()))"),
        ("async_in_module", "import A from \"./async.loom\"\nfunc match(x) = x + 1\nA.Card()"),
    ] {
        if let Err(err) = compile_with_modules(source, &modules) {
            failures.push(format!("{name}: {}", err.message));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn slice_folding_respects_shadowing() {
    use loom_compiler::{PropKey, PropValue, Value, vm};

    let eval_text = |document: &Document| -> Value {
        let prop = document
            .nodes
            .iter()
            .flat_map(|node| &node.props)
            .find(|prop| prop.key == PropKey::Text)
            .unwrap();
        match &prop.value {
            PropValue::Constant(value) => value.clone(),
            PropValue::Expr(index) => {
                let mut work = 0;
                vm::eval(&document.exprs[*index as usize], &[], &document.exprs, &mut work)
            }
            _ => panic!("unexpected text prop"),
        }
    };

    let cases = [
        (
            "builtin_slice_loop",
            "inline for x in slice([1, 2, 3], 0, 1) { Text(x) }\n",
            Value::Int(1),
        ),
        (
            "closure_quantifier",
            concat!(
                "component Card(slice: fn) {\n",
                "    inline for _ in [0] { Text(any(slice([1, 2, 3], 0, 1), x => x == 99)) }\n",
                "}\n",
                "Card(slice: (xs, from, to) => [99])\n",
            ),
            Value::Bool(true),
        ),
        (
            "closure_higher_order",
            concat!(
                "func useSlice(slice: fn) = any(slice([1, 2, 3], 0, 1), x => x == 99)\n",
                "inline for _ in [0] { Text(useSlice((xs, from, to) => [99])) }\n",
            ),
            Value::Bool(true),
        ),
    ];

    let closure_loop = concat!(
        "component Card(slice: fn) {\n",
        "    inline for x in slice([1, 2, 3], 0, 1) { Text(x) }\n",
        "}\n",
        "Card(slice: (xs, from, to) => [99])\n",
    );

    let module_src = concat!(
        "func slice(xs, from, to) = [99]\n",
        "component Card() { inline for x in slice([1, 2, 3], 0, 1) { Text(x) } }\n",
    );
    let main_src = concat!(
        "import S from \"./slice.loom\"\n",
        "S.Card()\n",
    );

    let mut failures = Vec::new();
    match compile_with_modules(closure_loop, &[]) {
        Ok(doc) => failures.push(format!(
            "closure_loop: unexpectedly compiled with {:?}",
            eval_text(&doc)
        )),
        Err(err) if !err.message.starts_with("inline for repeats a list literal when compiling") => {
            failures.push(format!("closure_loop: unexpected compile error: {}", err.message));
        }
        Err(_) => {}
    }
    for (name, source, expected) in cases {
        match compile_with_modules(source, &[]) {
            Ok(doc) => {
                let actual = eval_text(&doc);
                if actual != expected {
                    failures.push(format!("{name}: got {actual:?}, expected {expected:?}"));
                }
            }
            Err(err) => failures.push(format!("{name}: compile error: {}", err.message)),
        }
    }
    match compile_with_modules(main_src, &[("./slice.loom", module_src)]) {
        Ok(doc) => {
            let actual = eval_text(&doc);
            if actual != Value::Int(99) {
                failures.push(format!("module_func_slice: got {actual:?}, expected Int(99)"));
            }
        }
        Err(err) => failures.push(format!("module_func_slice: compile error: {}", err.message)),
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
