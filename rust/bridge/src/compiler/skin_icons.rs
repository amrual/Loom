use super::documentation::Output;
use loom_runtime::session::{Input, packet};
use loom_vectors::table::{self, Entry, Scaling};
use std::collections::BTreeMap;

const IMPORTED_COUNT: usize = 64;
const IMPORTED_SOURCE_BYTES: usize = 512 << 10;
const OFFICIAL_COUNT: usize = table::MAX_ICON_SET_ENTRIES;
const OFFICIAL_SOURCE_BYTES: usize = 1536 << 10;
const MIN_SIDE: f32 = 1.0;
const MAX_SIDE: f32 = 128.0;
const FAILURE_PREFIX: &str = "icon.";

struct Layer<'a> {
    id: &'a str,
    official: bool,
    icons: Vec<(&'a str, &'a str)>,
}

struct CompiledSet {
    table: Option<Vec<u8>>,
    names: Vec<String>,
    failures: BTreeMap<String, String>,
}

fn prefix(text: &str, limit: usize) -> &str {
    let end = loom_strings::characters(text)
        .take(limit)
        .map(str::len)
        .sum();
    &text[..end]
}

fn compile_icon(source: &str) -> Result<Vec<u8>, String> {
    if source.as_bytes().contains(&0) {
        return Err("Remove binary data from the SVG.".into());
    }
    let limits = loom_svg::Limits::SKIN_ICON;
    if source.len() > limits.max_source_bytes {
        return Err(format!(
            "Keep each icon under {} KiB of SVG.",
            limits.max_source_bytes >> 10
        ));
    }
    let compiled = loom_svg::compile(source, &limits).map_err(|error| error.to_string())?;
    let (width, height) = (compiled.vector.width, compiled.vector.height);
    if !(MIN_SIDE..=MAX_SIDE).contains(&width) || !(MIN_SIDE..=MAX_SIDE).contains(&height) {
        return Err(format!(
            "Give the icon a width and height of {} to {} points.",
            MIN_SIDE as usize, MAX_SIDE as usize
        ));
    }
    Ok(compiled.vector.encoded())
}

fn compile_layers(layers: &[Layer<'_>]) -> Result<CompiledSet, String> {
    for layer in layers {
        let (max_count, max_source_bytes) = if layer.official {
            (OFFICIAL_COUNT, OFFICIAL_SOURCE_BYTES)
        } else {
            (IMPORTED_COUNT, IMPORTED_SOURCE_BYTES)
        };
        if layer.icons.len() > max_count {
            return Err(format!(
                "Use at most {max_count} icons in {}.",
                prefix(layer.id, 64)
            ));
        }
        let total_bytes = layer
            .icons
            .iter()
            .fold(0usize, |sum, &(_, source)| sum.saturating_add(source.len()));
        if total_bytes > max_source_bytes {
            return Err(format!(
                "Keep the icons of {} under {} KiB of SVG.",
                prefix(layer.id, 64),
                max_source_bytes >> 10
            ));
        }
        if let Some(&(name, _)) = layer
            .icons
            .iter()
            .find(|&&(name, _)| !table::is_valid_name(name))
        {
            return Err(format!(
                "Rename icon {} to an app icon name: letters, digits, _, - and . only.",
                prefix(name, 64)
            ));
        }
    }
    let mut vectors: BTreeMap<&str, Vec<u8>> = BTreeMap::new();
    let mut failures: BTreeMap<String, String> = BTreeMap::new();
    for layer in layers.iter().rev() {
        for &(name, source) in &layer.icons {
            if vectors.contains_key(name) {
                continue;
            }
            match compile_icon(source) {
                Ok(encoded) => {
                    vectors.insert(name, encoded);
                }
                Err(message) => {
                    failures
                        .entry(format!("{FAILURE_PREFIX}{name}"))
                        .or_insert_with(|| prefix(&message, 512).to_owned());
                }
            }
        }
    }
    if vectors.is_empty() {
        return Ok(CompiledSet {
            table: None,
            names: Vec::new(),
            failures,
        });
    }
    if vectors.len() > table::MAX_ICON_SET_ENTRIES {
        return Err(format!(
            "Use at most {} icons in the skin and its parents together.",
            table::MAX_ICON_SET_ENTRIES
        ));
    }
    let entries: Vec<_> = vectors
        .iter()
        .map(|(&name, picture)| Entry {
            name,
            picture: picture.as_slice(),
            scaling: Scaling::Vector,
        })
        .collect();
    let encoded = table::encode(&entries)?;
    if encoded.len() > table::MAX_ICON_SET_BYTES {
        return Err(format!(
            "Simplify the icons: their vectors exceed {} MiB.",
            table::MAX_ICON_SET_BYTES >> 20
        ));
    }
    let names = vectors.keys().map(|&name| name.to_owned()).collect();
    Ok(CompiledSet {
        table: Some(encoded),
        names,
        failures,
    })
}

pub(super) fn compile(input: &[u8]) -> Option<Vec<u8>> {
    packet::host_text(input, |root| {
        let Input::List(raw_layers) = root else {
            return None;
        };
        let mut layers = Vec::with_capacity(raw_layers.len());
        for item in raw_layers {
            let Input::List([Input::Text(id), Input::Bool(official), Input::List(raw_icons)]) = item
            else {
                return None;
            };
            if raw_icons.len() % 2 != 0 {
                return None;
            }
            let mut icons = Vec::with_capacity(raw_icons.len() / 2);
            for pair in raw_icons.chunks_exact(2) {
                let [Input::Text(name), Input::Text(source)] = pair else {
                    return None;
                };
                icons.push((*name, *source));
            }
            layers.push(Layer {
                id,
                official: *official,
                icons,
            });
        }
        let mut out = Output::default();
        match compile_layers(&layers) {
            Ok(result) => {
                out.0.push(0);
                match &result.table {
                    Some(bytes) => {
                        out.0.push(1);
                        out.count(bytes.len());
                        out.0.extend_from_slice(bytes);
                    }
                    None => out.0.push(0),
                }
                out.list(&result.names, |out, name| out.text(name));
                out.count(result.failures.len());
                for (key, value) in &result.failures {
                    out.text(key);
                    out.text(value);
                }
            }
            Err(message) => {
                out.0.push(1);
                out.text(&message);
            }
        }
        Some(out.0)
    })?
}

pub(super) fn vector(input: &[u8]) -> Option<Vec<u8>> {
    let source = str::from_utf8(input).ok()?;
    let mut out = Output::default();
    match compile_icon(source) {
        Ok(encoded) => {
            out.0.push(0);
            out.count(encoded.len());
            out.0.extend_from_slice(&encoded);
        }
        Err(message) => {
            out.0.push(1);
            out.text(&message);
        }
    }
    Some(out.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compiler::request;
    use crate::find;

    const SQUARE: &str = "<svg width='16' height='16'><rect width='16' height='16'/></svg>";
    const WIDE: &str = "<svg width='32' height='16'><rect width='32' height='16'/></svg>";

    #[test]
    fn invalid_skin_icon_names_keep_the_whole_last_character() {
        for last in ["e\u{301}", "👍🏽"] {
            let trimmed = format!("{}{last}", "a".repeat(63));
            let invalid = format!("{trimmed}!");
            let layer = Layer {
                id: "test",
                official: false,
                icons: vec![(&invalid, "<svg/>")],
            };
            let error = compile_layers(&[layer]).err().unwrap();
            let expected = format!(
                "Rename icon {trimmed} to an app icon name: letters, digits, _, - and . only."
            );
            assert_eq!(error.as_bytes(), expected.as_bytes());
        }
    }

    #[test]
    fn skin_icons_keep_the_last_good_drawing_and_the_latest_failure() {
        let layers = [
            Layer {
                id: "base",
                official: true,
                icons: vec![("a", SQUARE), ("b", SQUARE)],
            },
            Layer {
                id: "middle",
                official: false,
                icons: vec![("a", "<svg"), ("b", "<svg")],
            },
            Layer {
                id: "child",
                official: false,
                icons: vec![("a", "\0"), ("b", WIDE)],
            },
        ];
        let result = compile_layers(&layers).unwrap();
        assert_eq!(
            result.failures,
            BTreeMap::from([("icon.a".into(), "Remove binary data from the SVG.".into())])
        );
        let a = compile_icon(SQUARE).unwrap();
        let b = compile_icon(WIDE).unwrap();
        let expected = table::encode(&[
            Entry {
                name: "a",
                picture: &a,
                scaling: Scaling::Vector,
            },
            Entry {
                name: "b",
                picture: &b,
                scaling: Scaling::Vector,
            },
        ])
        .unwrap();
        assert_eq!(result.table, Some(expected));
        assert_eq!(result.names, vec!["a", "b"]);
    }

    #[test]
    fn skin_icons_enforce_layer_and_combined_limits_and_side_bounds() {
        let many_names: Vec<_> = (0..=IMPORTED_COUNT).map(|i| format!("icon{i}")).collect();
        let many: Vec<_> = many_names.iter().map(|n| (n.as_str(), SQUARE)).collect();
        assert_eq!(
            compile_layers(&[Layer {
                id: "imported",
                official: false,
                icons: many.clone(),
            }])
            .err()
            .as_deref(),
            Some("Use at most 64 icons in imported.")
        );
        assert!(
            compile_layers(&[Layer {
                id: "official",
                official: true,
                icons: many,
            }])
            .is_ok()
        );

        let oversized_layer_svg = format!("<svg width='16' height='16'>{}</svg>", " ".repeat(IMPORTED_SOURCE_BYTES));
        assert_eq!(
            compile_layers(&[Layer {
                id: "big",
                official: false,
                icons: vec![("a", &oversized_layer_svg)],
            }])
            .err()
            .as_deref(),
            Some("Keep the icons of big under 512 KiB of SVG.")
        );

        let oversized_icon = format!("<svg width='16' height='16'>{}</svg>", " ".repeat(32 << 10));
        assert_eq!(
            compile_icon(&oversized_icon).err().as_deref(),
            Some("Keep each icon under 32 KiB of SVG.")
        );

        let tall = "<svg width='16' height='129'><rect width='16' height='129'/></svg>";
        assert_eq!(
            compile_icon(tall).err().as_deref(),
            Some("Give the icon a width and height of 1 to 128 points.")
        );

        let empty = compile_layers(&[Layer {
            id: "empty",
            official: false,
            icons: vec![],
        }])
        .unwrap();
        assert!(empty.table.is_none());
        assert!(empty.names.is_empty());
        assert!(empty.failures.is_empty());

        let max_names: Vec<_> = (0..table::MAX_ICON_SET_ENTRIES)
            .map(|i| format!("icon{i}"))
            .collect();
        let parent_icons: Vec<_> = max_names.iter().map(|n| (n.as_str(), SQUARE)).collect();
        assert_eq!(
            compile_layers(&[
                Layer {
                    id: "parent",
                    official: true,
                    icons: parent_icons,
                },
                Layer {
                    id: "child",
                    official: false,
                    icons: vec![("one-more", SQUARE)],
                },
            ])
            .err()
            .as_deref(),
            Some("Use at most 512 icons in the skin and its parents together.")
        );
    }

    #[test]
    fn skin_icon_vector_routes_through_compiler_request() {
        let call = |source: &[u8]| {
            let answer = request(br#"{"operation":"skinIconVector"}"#, &|kind, _| {
                (kind == 3).then(|| source.to_vec())
            });
            assert_eq!(answer.state, crate::DONE);
            let data = find::<Vec<u8>>(answer.id).unwrap();
            assert!(crate::free(answer.id));
            (*data).clone()
        };
        let ok = call(SQUARE.as_bytes());
        assert_eq!(ok[0], 0);
        let len = u32::from_le_bytes(ok[1..5].try_into().unwrap()) as usize;
        assert_eq!(&ok[5..5 + len], compile_icon(SQUARE).unwrap().as_slice());

        let err = call(b"\0");
        assert_eq!(err[0], 1);
        let len = u32::from_le_bytes(err[1..5].try_into().unwrap()) as usize;
        assert_eq!(&err[5..5 + len], b"Remove binary data from the SVG.");
    }
}
