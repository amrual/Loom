use crate::files;
use loom_compiler::{Lexer, Token, TokenKind};
use std::{
    collections::{BTreeMap, HashSet},
    fs,
    path::{Path, PathBuf},
    process::Command,
};

pub type Page = (String, PathBuf);

fn imported_path(tokens: &[Token]) -> Option<&str> {
    let (keyword, arguments) = tokens.split_first()?;
    if !matches!(&keyword.kind, TokenKind::Ident(name) if name == "import") {
        return None;
    }
    let literal = match arguments {
        [
            Token {
                kind: TokenKind::Ident(_),
                ..
            },
            Token {
                kind: TokenKind::Ident(from),
                ..
            },
            literal,
            ..,
        ] if from == "from" => literal,
        [literal, ..] => literal,
        [] => return None,
    };
    match &literal.kind {
        TokenKind::String(path) if path.ends_with(".loom") && literal.interpolations.is_empty() => {
            Some(path)
        }
        _ => None,
    }
}

fn documents(root: &Path) -> Result<BTreeMap<String, PathBuf>, String> {
    let mut docs = BTreeMap::new();
    let mut dirs = vec![root.to_owned()];
    while let Some(base) = dirs.pop() {
        for entry in fs::read_dir(base).map_err(|e| e.to_string())?.flatten() {
            let name = entry.file_name();
            let Some(name) = name.to_str() else { continue };
            if name.starts_with('.') {
                continue;
            }
            let path = entry.path();
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_dir() {
                dirs.push(path)
            } else if kind.is_file()
                && name.ends_with(".loom")
                && !name.ends_with(".mock.loom")
                && !name.ends_with(".test.loom")
            {
                let key = path
                    .strip_prefix(root)
                    .unwrap()
                    .to_string_lossy()
                    .replace(std::path::MAIN_SEPARATOR, "/");
                docs.insert(key, path);
            }
        }
    }
    Ok(docs)
}

fn git(root: &Path, argv: &[&str]) -> Result<Vec<String>, String> {
    let output = Command::new("git")
        .current_dir(root)
        .args(argv)
        .output()
        .map_err(|e| e.to_string())?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).trim().to_string());
    }
    Ok(String::from_utf8(output.stdout)
        .map_err(|e| e.to_string())?
        .split_terminator('\0')
        .map(str::to_owned)
        .collect())
}

fn changes(
    root: &Path,
    rev: &str,
    pages: &mut BTreeMap<String, PathBuf>,
    host: bool,
) -> Result<(), String> {
    let mut paths = git(
        root,
        &[
            "diff",
            "--relative",
            "--no-renames",
            "--name-only",
            "-z",
            "--end-of-options",
            rev,
            "--",
        ],
    )?;
    paths.extend(git(root, &["ls-files", "-zo", "--exclude-standard"])?);
    if paths
        .iter()
        .any(|s| {
            s.contains("LoomTelegram/Resources/")
                || s.ends_with("/Localizable.strings")
                || (host && s == "packages/Loom")
        })
    {
        return Ok(());
    }
    let mut changed = HashSet::new();
    let mut pending = Vec::new();
    for path in paths {
        let stem = [".test.loom", ".mock.json", ".mock.loom"]
            .iter()
            .find_map(|suffix| path.strip_suffix(suffix));
        pending.push(root.join(stem.map(|s| format!("{s}.loom")).unwrap_or(path)));
    }
    let mut imports = BTreeMap::<PathBuf, Vec<&PathBuf>>::new();
    for file in pages.values() {
        let Ok(bytes) = files::bytes(file, 1 << 20, true) else {
            continue;
        };
        let source = String::from_utf8_lossy(&bytes);
        if !source.contains("import") {
            continue;
        }
        let (tokens, _) = Lexer::new(&source, 0, 1).tokens_without_invalid();
        for name in (0..tokens.len()).filter_map(|index| imported_path(&tokens[index..])) {
            let path = file.parent().unwrap().join(name);
            let target = path.canonicalize().ok().or_else(|| {
                let folder = path.parent()?.canonicalize().ok()?;
                Some(folder.join(path.file_name()?))
            });
            imports
                .entry(target.unwrap_or(path))
                .or_default()
                .push(file);
        }
    }
    while let Some(path) = pending.pop() {
        if changed.contains(&path) {
            continue;
        }
        if let Some(users) = imports.get(&path) {
            pending.extend(users.iter().copied().cloned())
        }
        changed.insert(path);
    }
    pages.retain(|_, p| changed.contains(p));
    Ok(())
}

pub fn select(
    root: &Path,
    host: bool,
    list: Option<&str>,
    changed: Option<&str>,
) -> Result<Vec<Page>, String> {
    let mut pages = if host {
        let mut pages = files::screens(root, false);
        pages.retain(|k, v| {
            !k.starts_with('.') && v.canonicalize().is_ok_and(|p| p.starts_with(root))
        });
        pages
    } else {
        documents(root)?
    };
    if let Some(list) = list {
        let mut seen = HashSet::new();
        return list
            .split(',')
            .map(str::trim)
            .filter(|n| seen.insert(*n))
            .map(|n| {
                pages
                    .remove_entry(n)
                    .ok_or_else(|| format!("unknown document {n}"))
            })
            .collect();
    }
    if let Some(rev) = changed {
        changes(root, rev, &mut pages, host)?
    }
    Ok(pages.into_iter().collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths(source: &str) -> Vec<String> {
        let (tokens, _) = Lexer::new(source, 0, 1).tokens_without_invalid();
        (0..tokens.len())
            .filter_map(|index| imported_path(&tokens[index..]).map(str::to_owned))
            .collect()
    }

    #[test]
    fn finds_only_static_local_module_arguments() {
        let source = r#"
import strings
import "./plain.loom"
   import   alias /* note */ from "../parts/aliased.loom"
import embedded from "loom:defaults"
import "\(name).loom"
Text(replace("import", "keep.loom", "text"))
"#;
        assert_eq!(paths(source), ["./plain.loom", "../parts/aliased.loom"]);
    }

    #[test]
    fn keeps_an_import_before_an_unterminated_string() {
        let source = "import alias from \"./real.loom\"\nText(\"unfinished";
        assert_eq!(paths(source), ["./real.loom"]);
    }
}
