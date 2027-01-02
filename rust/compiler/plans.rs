use loom_compiler::{Document, Options, Trust, compile_with_source_map, libraries::Libraries};

pub const NAMES: [&str; 13] = [
    "AttributedText",
    "ChromeLayout",
    "CodeEditor",
    "DrawerLayout",
    "FloatingLayout",
    "MagnifyLayout",
    "ModalLayout",
    "MorphLayout",
    "NavigationLayout",
    "Notice",
    "SectionsLayout",
    "SplitLayout",
    "TextPicture",
];

pub fn document(name: &str, source: &str) -> Result<Document, String> {
    let options = Options {
        trust: Trust::App,
        prelude: None,
        libraries: &Libraries::standard(),
        resolver: None,
        source_id: Some(name),
        lints: false,
        pixels: false,
    };
    let compiled = compile_with_source_map(source, &options, None, false);
    let (plan, _) = compiled.map_err(|error| error.to_string())?;
    Ok(plan.document)
}

pub fn compile(name: &str, source: &str) -> Result<Vec<u8>, String> {
    document(name, source)?.encoded().map_err(|error| error.to_string())
}
