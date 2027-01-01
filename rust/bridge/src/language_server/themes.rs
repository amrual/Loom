use super::theme_export;
use loom_compiler::{Record, Value, json, language::Fields};
use std::{cell::Cell, path::Path};

fn object<const N: usize>(fields: [(&str, Value); N]) -> Value {
    Value::Record(Record::from_pairs(
        fields.into_iter().map(|(key, value)| (key.into(), value)),
    ))
}

fn written(value: &Value) -> String {
    let mut out = String::new();
    json::write_value(value, &mut out);
    out
}

fn themes(request: &Value) -> Result<Value, String> {
    let themes = match request.string("directory") {
        Some(directory) => theme_export::themes(Path::new(directory)),
        None => theme_export::decode(
            request
                .field("exported")
                .as_record()
                .ok_or("missing exported")?,
        )
        .map(|theme| (String::new(), theme))
        .into_iter()
        .collect(),
    };
    let theme = |(name, theme): (String, theme_export::Decoded)| {
        let colors = theme.colors.iter().map(|(name, &(rgb, alpha))| {
            let packed = rgb << 8 | (alpha * 255.).round() as u32;
            (name.as_str().into(), Value::Int(packed.into()))
        });
        let fonts = theme.fonts.map_or(Value::Null, |fonts| {
            let font = |(name, (size, weight)): (&String, &(f64, String))| {
                let font = [
                    ("size", Value::Double(*size)),
                    ("weight", Value::string(weight)),
                ];
                (name.as_str().into(), object(font))
            };
            Value::Record(Record::from_pairs(fonts.iter().map(font)))
        });
        object([
            ("name", Value::string(&name)),
            ("colors", Value::Record(Record::from_pairs(colors))),
            ("fonts", fonts),
            ("isDark", Value::Bool(theme.is_dark)),
        ])
    };
    Ok(Value::list(themes.into_iter().map(theme).collect()))
}

fn export(request: &Value, directory: &Path) -> Result<String, String> {
    let themes = request
        .field("themes")
        .as_list()
        .ok_or("missing themes")?
        .iter()
        .map(|theme| match theme.as_list() {
            Some([name, payload]) => {
                Some((name.as_str()?.to_owned(), payload.as_record()?.clone()))
            }
            _ => None,
        })
        .collect::<Option<Vec<_>>>()
        .ok_or("invalid themes")?;
    let images = request
        .field("images")
        .as_list()
        .ok_or("missing images")?
        .iter()
        .map(|name| name.as_str().map(str::to_owned))
        .collect::<Option<Vec<_>>>()
        .ok_or("invalid images")?;
    let changed = Cell::new(false);
    let picture = |_: &str| {
        changed.set(true);
        None
    };
    theme_export::export(&themes, directory, &images, Some(&picture));
    Ok(changed.get().to_string())
}

pub(super) fn call(request: &Value) -> Option<Result<String, String>> {
    Some(match request.string("operation")? {
        "themes" => themes(request).map(|themes| written(&themes)),
        "themeExport" => request
            .string("directory")
            .ok_or_else(|| "missing directory".to_owned())
            .and_then(|directory| export(request, Path::new(directory))),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_theme_folder_is_written_and_read() {
        let folder = std::env::temp_dir().join(format!("loom-themes-{}", std::process::id()));
        let ask = |operation: &str, rest: &str| {
            let request = format!(
                r#"{{"operation":"{operation}","directory":{}{rest}}}"#,
                written(&Value::string(&folder.display().to_string()))
            );
            call(&json::read(request.as_bytes(), 65_536, 24, true).unwrap())
                .unwrap()
                .unwrap()
        };
        let day = r##","themes":[["day",{"colors":{"veil":"#00000080"},"fonts":{"body":[13.5,"medium"]},"isDark":false}]],"images":["icon"]"##;
        assert_eq!(ask("themeExport", day), "true");
        std::fs::write(folder.join("images/icon.png"), [1]).unwrap();
        assert_eq!(ask("themeExport", day), "false");
        let read = ask("themes", "");
        for part in [
            r#""name":"day""#,
            r#""veil":128"#,
            r#""size":13.5"#,
            r#""isDark":false"#,
        ] {
            assert!(read.contains(part), "{read}");
        }
        std::fs::remove_dir_all(folder).unwrap();
    }
}
