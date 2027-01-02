use super::runs::field;
use loom_compiler::{Record, Value, changes::record::base64, language::Fields};
use loom_tools::{
    profile::{self, Profile},
    protocol::{encode, object},
};
use std::path::Path;

fn host_profile(path: &Path) -> Result<Value, String> {
    let mut libraries = Vec::new();
    let mut keep = |_: &_, manifest: &Value| libraries.push(manifest.clone());
    let profile = Profile::load_with(path, &mut keep, &mut |_| {})?;
    let text = |text: Option<String>| text.map_or(Value::Null, |text| Value::string(&text));
    let docs = profile.docs.iter().map(|(topic, page)| (topic.as_str().into(), Value::string(page)));
    let contracts = profile.contracts.into_iter().map(|(name, contract)| (name.as_str().into(), contract));
    Ok(object([
        ("name", Value::string(&profile.name)),
        ("prelude", text(profile.prelude)),
        ("preludeDocs", text(profile.prelude_docs)),
        ("referencePrelude", text(profile.reference_prelude)),
        ("docs", Value::Record(Record::from_pairs(docs))),
        ("libraries", Value::list(libraries)),
        ("icons", text(profile.icons.map(|icons| base64(icons.bytes())))),
        ("contracts", Value::Record(Record::from_pairs(contracts))),
    ]))
}

pub(super) fn packed(request: &Value, operation: &str) -> Result<Vec<u8>, String> {
    let path = Path::new(field(request, "path")?);
    let mut bytes = vec![0];
    let invalid = "invalid library declaration";
    if operation == "library" {
        let (_, manifest) = profile::manifest(path)?;
        bytes.extend_from_slice(&1u32.to_le_bytes());
        super::manifest::pack(&mut bytes, &manifest).ok_or(invalid)?;
    } else {
        let mut profile = host_profile(path)?;
        let libraries = profile.field("libraries").as_list().ok_or(invalid)?;
        bytes.extend_from_slice(&u32::try_from(libraries.len()).map_err(|_| invalid)?.to_le_bytes());
        for library in libraries {
            super::manifest::pack(&mut bytes, library).ok_or(invalid)?;
        }
        if let Value::Record(fields) = &mut profile {
            fields.remove("libraries");
        }
        let rest = encode(&profile);
        bytes.extend_from_slice(&u32::try_from(rest.len()).map_err(|_| invalid)?.to_le_bytes());
        bytes.extend_from_slice(rest.as_bytes());
    }
    Ok(bytes)
}

pub(super) fn call(request: &Value) -> Option<Result<String, String>> {
    let operation = request.string("operation")?;
    if operation == "hostProfileWrite" {
        return Some(
            field(request, "path")
                .and_then(|path| loom_tools::export::write_profile(Path::new(path), request))
                .map(|()| "true".into()),
        );
    }
    let read = match operation {
        "hostProfile" => host_profile,
        "library" => |path: &Path| profile::manifest(path).map(|(_, manifest)| manifest),
        _ => return None,
    };
    Some(field(request, "path").and_then(|path| read(Path::new(path))).map(|value| encode(&value)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use loom_compiler::json;

    fn ask(operation: &str, path: &Path) -> Result<Value, String> {
        let request = object([
            ("operation", Value::string(operation)),
            ("path", Value::string(path.to_str().unwrap())),
        ]);
        call(&request).unwrap().map(|answer| json::parse(&answer).unwrap())
    }

    #[test]
    fn a_profile_arrives_whole_and_nothing_outside_its_folder_is_read() {
        let folder = super::super::support::Folder::new();
        let library = r#"{"name":"shop","summary":"S","functions":[]}"#;
        std::fs::write(folder.join("shop.json"), library).unwrap();
        std::fs::write(folder.join("a.md"), "Page").unwrap();
        let profile = |prelude: &str| {
            let source = format!(
                r#"{{"name":"Shop","prelude":"{prelude}","docs":{{"a":"a.md"}},"libraries":["shop.json"]}}"#
            );
            std::fs::write(folder.join("profile.json"), source).unwrap();
            ask("hostProfile", &folder.join(""))
        };
        let read = profile("a.md").unwrap();
        assert_eq!(read.string("name"), Some("Shop"));
        assert_eq!(read.string("prelude"), Some("Page"));
        assert_eq!(read.field("docs").string("a"), Some("Page"));
        assert_eq!(read.field("icons"), &Value::Null);
        assert_eq!(read.field("libraries").as_list().unwrap()[0], json::parse(library).unwrap());
        assert_eq!(ask("library", &folder.join("shop.json")), json::parse(library).ok_or_else(String::new));
        assert_eq!(profile("../a.md").unwrap_err(), "../a.md is outside the profile");
    }

    #[test]
    fn a_written_profile_loads_back_with_docs_libraries_contracts_and_reference() {
        let folder = super::super::support::Folder::new();
        let mut docs = Record::empty();
        docs.set("shop-guide", Value::string("# Shop"));
        docs.set("../escape", Value::string("ignored"));
        let contracts = json::parse(
            r#"{"Btn":{"name":"RealBtn","family":"test","version":1,"summary":"","parameters":[],"events":{},"ids":[],"roles":[],"sizes":{},"protected":false,"variants":[],"sample":""}}"#,
        )
        .unwrap();
        let lib = json::parse(
            r#"{"name":"shop","summary":"Shop","functions":[{"name":"shop.price","parameters":["item"],"parameterDetails":[{"name":"item","type":"string","nullable":false}],"optional":0,"kind":"pure","access":"public","summary":"Price"}]}"#,
        )
        .unwrap();
        let std_lib = json::parse(r#"{"name":"time","summary":"Time","functions":[]}"#).unwrap();
        let request = object([
            ("operation", Value::string("hostProfileWrite")),
            ("path", Value::string(folder.join("").to_str().unwrap())),
            ("name", Value::string("Shop")),
            ("prelude", Value::string("component Price() { Text(\"1\") }")),
            ("preludeDocs", Value::string("# Prelude")),
            ("referencePrelude", Value::string("component Ref() { Text(\"r\") }")),
            ("docs", Value::Record(docs)),
            ("libraries", Value::list(vec![lib, std_lib])),
            ("contracts", contracts),
        ]);
        assert_eq!(call(&request).unwrap().unwrap(), "true");
        assert!(!folder.join("docs/../escape.md").exists());
        assert!(!folder.join("libraries/time.json").exists());
        let loaded = ask("hostProfile", &folder.join("")).unwrap();
        assert_eq!(loaded.string("name"), Some("Shop"));
        assert_eq!(loaded.string("prelude"), Some("component Price() { Text(\"1\") }"));
        assert_eq!(loaded.string("preludeDocs"), Some("# Prelude"));
        assert_eq!(loaded.string("referencePrelude"), Some("component Ref() { Text(\"r\") }"));
        assert_eq!(loaded.field("docs").string("shop-guide"), Some("# Shop"));
        assert_eq!(loaded.field("docs").string("../escape"), None);
        assert_eq!(loaded.field("libraries").as_list().unwrap().len(), 1);
        assert_eq!(
            loaded.field("libraries").as_list().unwrap()[0].string("name"),
            Some("shop")
        );
        assert_eq!(
            loaded.field("contracts").field("Btn").string("name"),
            Some("RealBtn")
        );
    }
}
