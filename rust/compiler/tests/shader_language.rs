#![forbid(unsafe_code)]

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use loom_compiler::{
    Options, Prelude, Trust, Value, compile,
    libraries::Libraries,
    shader::{self, compile as compile_shader},
};
use loom_shader_program::{Program, Stmt, Value as ShaderValue};

fn package_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn built_in_corpus_from(text: &str) -> Vec<(String, String)> {
    let mut chunks = Vec::new();
    let mut current = String::new();
    let mut depth: isize = 0;
    let normalized = text.replace("\r\n", "\n");
    for line in normalized.split('\n') {
        if depth == 0 && current.is_empty() && (line.starts_with('#') || line.trim().is_empty()) {
            continue;
        }
        current.push_str(line);
        current.push('\n');
        let opens = line.bytes().filter(|&b| b == b'{').count() as isize;
        let closes = line.bytes().filter(|&b| b == b'}').count() as isize;
        depth += opens - closes;
        if depth == 0 && (line.contains('}') || line.ends_with(';')) {
            chunks.push(std::mem::take(&mut current));
        }
    }
    let helpers: Vec<&String> = chunks
        .iter()
        .filter(|c| c.starts_with("static ") || c.starts_with("constant "))
        .collect();
    chunks
        .iter()
        .filter_map(|chunk| {
            if !chunk.starts_with("LOOM_") {
                return None;
            }
            let open = chunk.find('(')?;
            let close = chunk.find(')')?;
            let name = chunk[open + 1..close].to_owned();
            let mut source = String::new();
            for &h in &helpers {
                let delim = if h.starts_with("constant ") { '[' } else { '(' };
                let Some(paren) = h.find(delim) else { continue };
                let used = if h.starts_with("constant ") {
                    let helper_name = h[..paren].split(' ').rfind(|s| !s.is_empty()).unwrap_or("_");
                    chunk.contains(helper_name)
                } else {
                    let helper_name = h[..paren].split(' ').rfind(|s| !s.is_empty()).unwrap_or("");
                    let needle = format!("{helper_name}(");
                    chunk.contains(&needle)
                        || helpers.iter().any(|&other| {
                            if other == h || !other.contains(&needle) {
                                return false;
                            }
                            let end = other.find('(').unwrap_or(other.len());
                            let other_name = other[..end].split(' ').rfind(|s| !s.is_empty()).unwrap_or("_");
                            chunk.contains(&format!("{other_name}("))
                        })
                };
                if used {
                    source.push_str(h);
                }
            }
            source.push_str(chunk);
            Some((name, source))
        })
        .collect()
}

fn built_in_corpus() -> Vec<(String, String)> {
    let text = fs::read_to_string(package_root().join("Sources/LoomUI/Shaders/LoomShaders.metal")).unwrap();
    built_in_corpus_from(&text)
}

fn options<'a>(trust: Trust, prelude: Option<&'a Prelude>, libraries: &'a Libraries) -> Options<'a> {
    Options { trust, prelude, libraries, resolver: None, source_id: None, lints: false, pixels: false }
}

fn shader_entries(doc: &loom_compiler::Document) -> Vec<(String, &loom_compiler::Record)> {
    let Some(record) = doc.meta.get("shaders").and_then(Value::as_record) else {
        return Vec::new();
    };
    let mut out: Vec<_> = record
        .iter()
        .filter_map(|(k, v)| {
            let fields = v.as_record()?;
            fields.get("source")?.as_str()?;
            fields.get("kind")?.as_str()?;
            Some((k.as_ref().to_owned(), fields))
        })
        .collect();
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

fn to_shader_value<'a>(v: &'a Value) -> ShaderValue<'a> {
    match v {
        Value::Null => ShaderValue::Null,
        Value::Bool(b) => ShaderValue::Bool(*b),
        Value::Int(i) => ShaderValue::Int(*i),
        Value::Double(d) => ShaderValue::Double(*d),
        Value::String(s) => ShaderValue::String(s),
        Value::List(items) => ShaderValue::List(items.iter().map(to_shader_value).collect()),
        Value::LongList(_) => ShaderValue::Null,
        Value::Record(fields) => {
            ShaderValue::Record(fields.iter().map(|(k, v)| (k.as_ref(), to_shader_value(v))).collect())
        }
    }
}

#[test]
fn built_in_corpus_reads_lf_and_crlf_identically() {
    let text = fs::read_to_string(package_root().join("Sources/LoomUI/Shaders/LoomShaders.metal")).unwrap();
    let lf = text.replace("\r\n", "\n");
    let expected = built_in_corpus_from(&lf);
    let actual = built_in_corpus_from(&lf.replace('\n', "\r\n"));
    assert!(expected.len() >= 16);
    assert_eq!(actual, expected);
}

#[test]
fn built_in_shaders_are_inside_the_subset() {
    let corpus = built_in_corpus();
    assert!(corpus.len() >= 16);
    let mut failures = Vec::new();
    for (name, source) in corpus {
        match compile_shader(&source, &name) {
            Ok(program) => {
                let value = program.value().unwrap();
                let decoded = Program::from_value(&value).unwrap();
                assert_eq!(decoded, program, "{name}");
                assert!(program.metal_source(&name).is_ok(), "{name}");
                assert!(program.wgsl_source().is_ok(), "{name}");
            }
            Err(error) => failures.push(format!("{name}: {}:{}: {}", error.loc.line, error.loc.column, error.message)),
        }
    }
    assert_eq!(failures, Vec::<String>::new());
}

#[test]
fn wgsl_fixtures_are_current() {
    let dir = package_root().join("Tests/Fixtures/shader-language");
    let update = std::env::var_os("LOOM_UPDATE_SHADER_FIXTURES").is_some();
    if update {
        fs::create_dir_all(&dir).unwrap();
    }
    let material = (
        "material_surface".to_owned(),
        r#"LOOM_MATERIAL(material_surface) {
            float3 axis = surface.model * normalize(surface.localNormal);
            float facing = saturate(dot(surface.normal, surface.view)) + saturate(dot(surface.localNormal, surface.localView));
            half4 behind = inputs.sample0(surface.screen);
            float3 tint = surface.color.rgb * 0.5 + surface.local * 0.25 + surface.world * 0.25 + axis * 0.1;
            return mix(behind, half4(half3(tint * facing + u.camera.xyz * 0.0 + u.light.xyz * u.light.w * 0.0), 1), half(loom_arg(u, 0, 0.5)));
        }"#
        .to_owned(),
    );
    let place = (
        "place_orbit".to_owned(),
        r#"float orbit(float i, float t) { return i * 0.7 + t; }
        LOOM_PLACE(place_orbit) {
            float a = orbit(instance.index, u.time);
            float2 center = u.size * 0.5 + float2(cos(a), sin(a)) * u.size.y * 0.4;
            return float4x4(float4(center, 6.0 + u.args[0].x, a), float4(1, 0.5, 0, 1), float4(0), float4(fract(a), 0, 0, 0));
        }"#
        .to_owned(),
    );
    let search = (
        "open_search".to_owned(),
        r#"LOOM_FILL(open_search) {
            uint2 cell = uint2(position) % 7u + 1u;
            float3 light = float3(float2(cell), u.time);
            int reach = int(ceil(u.args[0].x));
            for (int turn = 0; turn < 12 && any(light < 0.1 || light > 1.0); turn++) { light *= 0.85; }
            float total = 0;
            for (int i = -reach; i <= reach; i++) {
                if (i == 0) { continue; }
                total += 1.0 / float(i * i);
            }
            light = select(light, 1.0 - light, light >= 0.5);
            return half4(half3(light * total), all(!(light < 0.0)) ? 1.0h : 0.0h);
        }"#
        .to_owned(),
    );
    let mut expected = BTreeSet::new();
    let mut items = built_in_corpus();
    items.extend([material, place, search]);
    for (name, source) in items {
        let Ok(program) = compile_shader(&source, &name) else { continue };
        let filename = format!("{name}.wgsl");
        let file = dir.join(&filename);
        expected.insert(filename);
        let wgsl = program.wgsl_source().unwrap();
        if update {
            fs::write(&file, &wgsl).unwrap();
        }
        let disk = fs::read_to_string(&file).ok().map(|s| s.replace("\r\n", "\n"));
        assert_eq!(disk.as_deref(), Some(wgsl.as_str()), "{name}: run with LOOM_UPDATE_SHADER_FIXTURES=1");
    }
    let present: BTreeSet<String> = fs::read_dir(&dir)
        .unwrap()
        .filter_map(|e| {
            let name = e.ok()?.file_name().into_string().ok()?;
            name.ends_with(".wgsl").then_some(name)
        })
        .collect();
    assert_eq!(present, expected);
}

#[test]
fn prelude_families_share_their_shaders_with_the_documents_that_use_them() {
    let prelude_source = r#"component Plain() { Text("plain") }
//@family glows
shader familyGlow """
LOOM_FILL(familyGlow) { return half4(half3(loom_arg(u, 0, 0.5)), 1); }
"""
component Glow(level = 0.5) { MetalView("familyGlow", args: [level]).frame(width: 40, height: 40) }"#;
    let prelude = Prelude::parse(prelude_source).unwrap();
    let libs = Libraries::standard();
    let opts = options(Trust::User, Some(&prelude), &libs);

    let using = compile("Glow(level: 0.25)", &opts).unwrap().document;
    let shaders = shader_entries(&using);
    assert_eq!(shaders.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>(), ["familyGlow"]);
    assert!(shaders[0].1.get("program").is_some());

    let other = compile("Plain()", &opts).unwrap().document;
    assert!(shader_entries(&other).is_empty());

    let own = compile(
        r#"shader familyGlow """
LOOM_FILL(familyGlow) { return half4(1, 0, half(loom_arg(u, 0, 0)), 1); }
"""
Glow()"#,
        &opts,
    )
    .unwrap()
    .document;
    let replaced = shader_entries(&own)[0].1.get("source").and_then(Value::as_str).unwrap();
    assert_ne!(replaced, shaders[0].1.get("source").and_then(Value::as_str).unwrap());
}

#[test]
fn a_document_carries_the_shaders_of_a_family_only_when_it_can_draw_them() {
    let prelude_source = r#"component Plain() { Text("plain") }
//@family rows
component Row(title) { Text(title) }
component BusyRow(title) { HStack { Row(title: title)  Glow() } }
component QuietRow() { Quiet() }
//@family glows
shader familyGlow """
LOOM_FILL(familyGlow) { return half4(half3(loom_arg(u, 0, 0.5)), 1); }
"""
component Glow(level = 0.5) { MetalView("familyGlow", args: [level]).frame(width: 40, height: 40) }
component Quiet() { Text("quiet") }"#;
    let prelude = Prelude::parse(prelude_source).unwrap();
    let libs = Libraries::standard();
    let opts = options(Trust::User, Some(&prelude), &libs);
    let count = |source: &str| shader_entries(&compile(source, &opts).unwrap().document).len();

    assert_eq!(count(r#"Row(title: "a")"#), 0);
    assert_eq!(count(r#"BusyRow(title: "a")"#), 1);
    assert_eq!(count("Glow()"), 1);
    assert_eq!(count("Quiet()"), 1);
    assert_eq!(count(r#"VStack { Row(title: "a")  MetalView("familyGlow") }"#), 1);

    let skin = r#"component Glow(level = 0.5) { MetalView("familyGlow") }"#;
    let prelude = Prelude::parse(&format!("{prelude_source}\n//@family skin\n{skin}")).unwrap();
    let opts = options(Trust::User, Some(&prelude), &libs);
    let document = compile(r#"BusyRow(title: "a")"#, &opts).unwrap().document;
    assert_eq!(shader_entries(&document).len(), 1);
}

#[test]
fn rejects_everything_outside_the_subset() {
    let deep = format!(
        "LOOM_FILL(s) {{ return half4({}1{}); }}",
        "(".repeat(400),
        ")".repeat(400)
    );
    let cases: Vec<(&str, &str)> = vec![
        ("#include <metal_stdlib>\nLOOM_FILL(s) { return half4(1); }", "preprocessor"),
        ("LOOM_FILL(s) { device float *p; return half4(1); }", "unknown type device"),
        ("LOOM_FILL(s) { float a = 1; float *p = &a; return half4(1); }", "pointers"),
        ("LOOM_FILL(s) { float a = 0; while (a < 1) { a += 0.1; } return half4(a); }", "while loops"),
        ("LOOM_FILL(s) { float a = 0; for (int i = 0; i < 9; a += 1) { a += 1; } return half4(a); }", "moves it by a constant"),
        ("LOOM_FILL(s) { float a = 0; for (int i = 0; i < 9; i += int(u.time)) { a += 1; } return half4(a); }", "moves it by a constant"),
        ("LOOM_FILL(s) { float a = 0; int n = int(u.time); for (int i = 0; i < n; i++) { for (int j = 0; j < n; j++) { a += 1; } } return half4(a); }", "give this one a smaller bound"),
        ("LOOM_FILL(s) { float a = 0; for (int i = 0; i < min(int(u.time), 5000); i++) { a += 1; } return half4(a); }", "can run 5000"),
        ("LOOM_FILL(s) { return half4(any(position)); }", "any takes a bool vector"),
        ("LOOM_FILL(s) { return half4(any(position < float3(1))); }", "does not apply to float2 and float3"),
        ("LOOM_FILL(s) { if (true == 1) { return half4(1); } return half4(0); }", "== does not apply to bool and int"),
        ("LOOM_FILL(s) { if (1 == true) { return half4(1); } return half4(0); }", "== does not apply to int and bool"),
        ("LOOM_FILL(s) { if (true != 0.0) { return half4(1); } return half4(0); }", "!= does not apply to bool and float"),
        ("LOOM_FILL(s) { if (any(bool2(true) == float2(1))) { return half4(1); } return half4(0); }", "== does not apply to bool2 and float2"),
        ("LOOM_FILL(s) { if (any(int2(1) != bool2(true))) { return half4(1); } return half4(0); }", "!= does not apply to int2 and bool2"),
        ("LOOM_FILL(s) { if (position < 1) { return half4(1); } return half4(0); }", "a condition is a bool; got bool2"),
        ("LOOM_FILL(s) { return half4(select(position, position, position.xyx < 1).x); }", "a bool2 for float2"),
        ("LOOM_FILL(s) { float a = 0; for (int i = 0; i < 2000; i++) { a += 1; } return half4(a); }", "at most 1024"),
        ("LOOM_FILL(s) { float a = 0; for (int i = 0; i < 1000; i++) { for (int j = 0; j < 1000; j++) { a += 1; } } return half4(a); }", "nested for loops"),
        ("LOOM_FILL(s) { float a = 0; for (int i = 0; i < 8; i--) { a += 1; } return half4(a); }", "never ends"),
        ("LOOM_FILL(s) { float a = 0; for (int i = 0; i < 8; i++) { i = 7; a += 1; } return half4(a); }", "read-only"),
        ("float f(float x) { return g(x); }\nfloat g(float x) { return f(x); }\nLOOM_FILL(s) { return half4(f(1)); }", "unknown function g"),
        ("float f(float x) { return f(x); }\nLOOM_FILL(s) { return half4(f(1)); }", "unknown function f"),
        ("void f(thread float &x) { x = 1; }\nLOOM_FILL(s) { return half4(1); }", "return a value"),
        ("float f(thread float &x) { return x; }\nLOOM_FILL(s) { return half4(1); }", "references"),
        ("LOOM_FILL(s) { float a = 1.5 % 2.0; return half4(a); }", "use fmod"),
        ("LOOM_FILL(s) { return half4(texture.sample(position)); }", "unknown name texture"),
        ("LOOM_FILL(s) { return layer.sample(position); }", "unknown name layer"),
        ("LOOM_COLOR_EFFECT(s) { return color * surface.world.x; }", "unknown name surface"),
        ("LOOM_FILL(s) { return half4(u.camera); }", "not available in a fill shader"),
        ("LOOM_FILL(s) { int2 i = float3(1); return half4(i.x); }", "expected int2, got float3"),
        ("LOOM_FILL(s) { if (1) { return half4(1); } return half4(0); }", "a condition is a bool"),
        ("LOOM_FILL(s) { float a[300]; return half4(1); }", "array size"),
        ("LOOM_FILL(s) { switch (1) { } return half4(1); }", "switch"),
        ("LOOM_FILL(s) { discard_fragment(); return half4(1); }", "discard_fragment"),
        ("LOOM_FILL(s) { return half4(as_type<float>(1u)); }", "as_type"),
        ("LOOM_FILL(t) { return half4(1); }", "must define"),
        ("LOOM_FILL(s) { return half4(1); }\nLOOM_FILL(t) { return half4(0); }", "own shader block"),
        ("LOOM_KERNEL(s) { }", "unknown entry"),
        ("LOOM_FILL(s) { float x = 1; float x = 2; return half4(x); }", "declared twice"),
        ("LOOM_FILL(s) { return half4(1) }", "expected ;"),
        ("LOOM_FILL(s) { return half4(1); ", "expected }"),
        (&deep, "nested too deeply"),
        ("LOOM_FILL(s) { float a = 1e40; return half4(a); }", "out of range"),
        ("LOOM_FILL(s) { int a = 99999999999; return half4(a); }", "out of range"),
        ("LOOM_FILL(s) { return half4(position.q); }", "has no member q"),
        ("LOOM_FILL(s) { float2 p = position; p.xx = float2(1); return half4(p.x); }", "each component once"),
        ("LOOM_FILL(s) { return half4(1); } @", "unexpected character @"),
    ];
    for (source, expected) in cases {
        let started = std::time::Instant::now();
        let err = compile_shader(source, "s").expect_err(source);
        assert!(started.elapsed() < std::time::Duration::from_millis(200), "{source}");
        assert!(err.message.contains(expected), "{source}: {}", err.message);
    }
}

#[test]
fn compares_matching_bool_operands() {
    for body in [
        "if (true == false) { return half4(1); }",
        "if (true != false) { return half4(1); }",
        "if (any(bool2(true, false) == bool2(true, true))) { return half4(1); }",
        "if (all(bool2(true) != false)) { return half4(1); }",
        "if (any(true == bool2(true, false))) { return half4(1); }",
    ] {
        let source = format!("LOOM_FILL(s) {{ {body} return half4(0); }}");
        compile_shader(&source, "s").unwrap_or_else(|e| panic!("{source}: {}", e.message));
    }
}

#[test]
fn loops_become_counted_loops() {
    let cases = [
        ("for (int i = 0; i < 8; i++)", 0, 8, 1),
        ("for (int i = 1; i <= 7; ++i)", 1, 7, 1),
        ("for (int i = 6; i >= 0; i--)", 6, 7, -1),
        ("for (uint i = 0; i < 10; i += 3)", 0, 4, 3),
        ("for (int i = 10; i > 0; i -= 4)", 10, 3, -4),
        ("for (int i = 0; 5 > i; i++)", 0, 5, 1),
        ("for (int i = 0; i != 6; i += 2)", 0, 3, 2),
        ("for (int i = 0; i < N * 2; i++)", 0, 8, 1),
    ];
    for (header, start, count, step) in cases {
        let source = format!(
            "constant int N = 4;\nLOOM_FILL(s) {{ float a = 0; {header} {{ if (a > 3) {{ break; }} a += 1; }} return half4(a); }}"
        );
        let program = compile_shader(&source, "s").unwrap();
        let loops: Vec<_> = program
            .functions
            .last()
            .unwrap()
            .body
            .iter()
            .filter_map(|stmt| match *stmt {
                Stmt::Loop { start, count, step, .. } => Some((start, count, step)),
                _ => None,
            })
            .collect();
        assert_eq!(loops, [(start, count, step)], "{header}");
    }
}

#[test]
fn open_loops_keep_the_smallest_limit_their_bound_gives() {
    let cases = [
        ("for (int i = 0; i < n; i++)", 1024),
        ("for (int i = -n; i <= n; i++)", 1024),
        ("for (int i = 0; i < 12 && a < 3; i++)", 12),
        ("for (int i = 0; a < 3 && i < 12 && i <= 5; i++)", 6),
        ("for (int i = 0; i < (n > 3 ? 24 : 7); i += 5)", 5),
        ("for (int i = 0; min(n, 32) > i; i++)", 32),
        ("for (int i = 9; i > max(n, 2); i--)", 7),
        ("for (int i = 9; i >= clamp(n, 1, 4); i--)", 9),
        ("for (uint i = 0; i < uint(n); i++)", 1024),
        ("for (uint i = 0; i < min(uint(n), 9u); i++)", 1024),
        ("int r = n > 4 ? -1 : 4; for (int i = -r; i <= r; i++)", 9),
        ("int r = min(n, 20); for (int i = -r; i <= r; i++)", 41),
        ("int r = min(n, 20); r += 1; for (int i = -r; i <= r; i++)", 1024),
        ("int r = clamp(n, 2, 6), q = r + 3; for (int i = r; i < q; i++)", 7),
        ("int r = min(n, 5); for (int i = 0; i < r - 9; i++)", 1),
        ("int r = clamp(n, 1, 2147483647); for (int i = 0; i < r + 9; i++)", 1024),
        ("int r = min(n / 2 % 9, 4 * 5); for (int i = 0; i < r; i++)", 20),
        ("int i = 4; for (int i = 0; i < 5 - i; i++)", 1024),
        ("const int i = 4; for (int i = 0; i < i * 2; i++)", 1024),
        ("const int i = 4; for (int i = 0; i < 9 && i < i + 1; i++)", 9),
        ("int r = clamp(n, 1, 2147483647); for (int i = r + 9; i < 20; i++)", 1024),
        ("int r = min(n, 4u); for (int i = 0; i < r; i++)", 1024),
        ("int r = 7; if (a > 1) { int r = n; a += float(r); } for (int i = 0; i < r; i++)", 7),
    ];
    for (header, count) in cases {
        let source = format!("LOOM_FILL(s) {{ float a = 0; int n = int(u.time); {header} {{ a += 1; }} return half4(a); }}");
        let program = compile_shader(&source, "s").unwrap();
        let counts: Vec<_> = program
            .functions
            .last()
            .unwrap()
            .body
            .iter()
            .filter_map(|stmt| match *stmt {
                Stmt::Loop { count, .. } => Some(count),
                _ => None,
            })
            .collect();
        assert_eq!(counts, [count], "{header}");
    }
}

#[test]
fn implicit_conversions_become_explicit() {
    let program = compile_shader(
        r#"static float twice(float x) { return x * 2; }
        LOOM_FILL(s) {
            int k = 3;
            float3 c = 0;
            c += float(k) / 4;
            c.rg = max(c.rg, 0.5h);
            half4 r = half4(half3(c), 1.0h) * twice(k);
            return r;
        }"#,
        "s",
    )
    .unwrap();
    let wgsl = program.wgsl_source().unwrap();
    assert!(wgsl.contains("lf0(f32(v1))"), "{wgsl}");
    assert!(wgsl.contains("vec3<f32>(0.0f)"), "{wgsl}");
    assert!(wgsl.contains("let lt1 = max(v2.xy, vec2<f32>(0.5f));"), "{wgsl}");
    let metal = program.metal_source("s").unwrap();
    assert!(metal.contains("LOOM_FILL(s) {"), "{metal}");
    assert!(
        metal.contains("static float ls_s_f0(float v0, constant LoomUniforms &u, LoomShaderInputs inputs)"),
        "{metal}"
    );
}

#[test]
fn documents_below_app_trust_compile_loom_shaders_only() {
    let portable = r##"shader pulse """
LOOM_COLOR_EFFECT(pulse) {
    float k = 0.3 + 0.2 * sin(u.time * 3);
    return color + loom_color(u.args[0]) * half(k) * color.a;
}
"""
Text("Premium").colorEffect("pulse", "#FFD60A", animated: true)"##;
    let libs = Libraries::standard();
    for trust in [Trust::Untrusted, Trust::User, Trust::App] {
        let doc = compile(portable, &options(trust, None, &libs)).unwrap().document;
        let entries = shader_entries(&doc);
        let (_, info) = entries.first().unwrap();
        let colors: Vec<i64> = info
            .get("colors")
            .and_then(Value::as_list)
            .unwrap()
            .iter()
            .map(|v| v.as_int().unwrap())
            .collect();
        assert_eq!(colors, [0]);
        let raw_program = info.get("program").unwrap();
        let program = Program::from_value(&to_shader_value(raw_program)).unwrap();
        assert_eq!(info.get("source").and_then(Value::as_str), Some(program.metal_source("pulse").unwrap().as_str()));
    }
    let metal = portable.replace("float k = 0.3", "float k = metal::fast::sin(0.3)");
    let app_doc = compile(&metal, &options(Trust::App, None, &libs)).unwrap().document;
    assert!(shader_entries(&app_doc)[0].1.get("program").is_none());
    let err = compile(&metal, &options(Trust::User, None, &libs)).err().unwrap();
    assert_eq!(err.line, 3);
    assert!(err.message.contains("Loom shaders"), "{}", err.message);
}

#[test]
fn decoder_rejects_malformed_programs_without_crashing() {
    let mut seeds = Vec::new();
    for (name, source) in built_in_corpus() {
        if let Ok(program) = compile_shader(&source, &name) {
            seeds.push(shader::program_value(&program).unwrap());
        }
    }
    assert!(!seeds.is_empty());
    struct Rng(u64);
    impl Rng {
        fn next(&mut self, n: usize) -> usize {
            self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            ((self.0 >> 33) % (n.max(1) as u64)) as usize
        }
    }
    fn mutate(v: &Value, rng: &mut Rng) -> Value {
        match v {
            Value::List(items) if !items.is_empty() => {
                let mut items = items.to_vec();
                let i = rng.next(items.len());
                match rng.next(6) {
                    0 => items[i] = Value::Int(rng.next(40) as i64 - 4),
                    1 => {
                        items.remove(i);
                    }
                    2 => {
                        let copy = items[rng.next(items.len())].clone();
                        items.insert(i, copy);
                    }
                    3 => items[i] = Value::Double(rng.next(1000) as f64 / 7.0),
                    _ => items[i] = mutate(&items[i], rng),
                }
                Value::list(items)
            }
            Value::Record(r) => {
                let mut pairs: Vec<(std::rc::Rc<str>, Value)> = r.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
                pairs.sort_by(|a, b| a.0.cmp(&b.0));
                if !pairs.is_empty() {
                    let idx = rng.next(pairs.len());
                    pairs[idx].1 = mutate(&pairs[idx].1, rng);
                }
                Value::Record(loom_compiler::Record::from_pairs(pairs))
            }
            Value::Int(i) => Value::Int(i.wrapping_add(rng.next(7) as i64 - 3)),
            _ => Value::Int(rng.next(9) as i64),
        }
    }
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    let mut accepted = 0;
    for iteration in 0..3000 {
        let mut v = seeds[iteration % seeds.len()].clone();
        for _ in 0..=rng.next(3) {
            v = mutate(&v, &mut rng);
        }
        if let Ok(program) = Program::from_value(&to_shader_value(&v)) {
            accepted += 1;
            let _ = program.metal_source("s");
            let _ = program.wgsl_source();
        }
    }
    assert!(accepted < 3000);
}

#[cfg(target_os = "macos")]
#[test]
fn generated_metal_compiles() {
    let mut sources = Vec::new();
    for (name, source) in built_in_corpus() {
        let Ok(program) = compile_shader(&source, &name) else { continue };
        sources.push(program.metal_source(&name).unwrap());
    }
    let text = shader::metal_source("screen.loom", sources.iter().map(|s| (1, s.as_str()))).unwrap();
    let dir = std::env::temp_dir().join(format!("loom-shader-metal-{}", std::process::id()));
    use std::os::unix::fs::DirBuilderExt;
    fs::DirBuilder::new().mode(0o700).create(&dir).unwrap();
    let file = dir.join("all.metal");
    let air = dir.join("all.air");
    fs::write(&file, &text).unwrap();
    let output = std::process::Command::new("/usr/bin/xcrun")
        .args(["-sdk", "macosx", "metal", "-ffast-math", "-c"])
        .arg(&file)
        .arg("-o")
        .arg(&air)
        .output();
    let _ = fs::remove_dir_all(&dir);
    let Ok(output) = output else { return };
    let log = String::from_utf8_lossy(&output.stderr);
    if log.contains("unable to find utility") {
        return;
    }
    assert!(output.status.success(), "{log}");
}
