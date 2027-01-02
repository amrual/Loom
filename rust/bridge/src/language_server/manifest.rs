use loom_compiler::{Trust, Value, json, language::Fields, libraries::{SENSITIVE, Sensitivity, refusal}};
use loom_runtime::session::{Input, packet};

const UNKNOWN: &str = "unknown function ";
const LEVELS: [Trust; 3] = [Trust::Untrusted, Trust::User, Trust::App];

pub(super) fn invocation(input: &[u8]) -> Option<Vec<u8>> {
    use Input::{Bool, Int, List, Null, Text};
    packet::page(input, |input| {
        let List([Text(name), Int(trust), Bool(refuse), Int(count), Bool(implemented), declaration]) = input else {
            return None;
        };
        let level = |n: i64| LEVELS.get(usize::try_from(n).ok()?).copied();
        let trust = level(*trust)?;
        let List([Int(access), tag, Int(min), Int(max)]) = declaration else {
            return matches!(declaration, Null).then(|| format!("{UNKNOWN}{name}").into_bytes());
        };
        let sensitive = match tag {
            Null => None,
            Int(n) => Some(Sensitivity::named(SENSITIVE.get(usize::try_from(*n).ok()?)?)?),
            _ => return None,
        };
        let reason = if let Some(reason) = refusal(name, level(*access)?, trust, sensitive.filter(|_| *refuse)) {
            reason
        } else if !(*min..=*max).contains(count) {
            let arity = if min == max { min.to_string() } else { format!("{min}...{max}") };
            format!("{name} takes {arity} arguments, not {count}")
        } else if !implemented {
            "unimplemented".to_owned()
        } else {
            String::new()
        };
        Some(reason.into_bytes())
    })?
}

fn count(bytes: &mut Vec<u8>, n: usize) {
    bytes.extend_from_slice(&(n as u32).to_le_bytes());
}

fn text(bytes: &mut Vec<u8>, value: &Value) {
    if let Some(s) = value.as_str() {
        count(bytes, s.len());
        bytes.extend_from_slice(s.as_bytes());
    } else {
        bytes.extend_from_slice(&u32::MAX.to_le_bytes());
    }
}

fn list(bytes: &mut Vec<u8>, value: &Value, write: impl Fn(&mut Vec<u8>, &Value)) {
    if let Some(items) = value.as_list() {
        count(bytes, items.len());
        for item in items {
            write(bytes, item);
        }
    } else {
        bytes.extend_from_slice(&u32::MAX.to_le_bytes());
    }
}

pub(super) fn standard() -> Option<Vec<u8>> {
    let libraries = loom_compiler::libraries::STANDARD;
    let mut bytes = Vec::with_capacity(libraries.len());
    bytes.push(0);
    count(&mut bytes, libraries.lines().count());
    for line in libraries.lines() {
        pack(&mut bytes, &json::read(line.as_bytes(), 65_536, 24, true)?)?;
    }
    count(&mut bytes, UNKNOWN.len());
    bytes.extend_from_slice(UNKNOWN.as_bytes());
    let mut reasons = vec![String::new()];
    count(&mut bytes, LEVELS.len() * LEVELS.len() * (SENSITIVE.len() + 1));
    for trust in LEVELS {
        for access in LEVELS {
            for name in std::iter::once(None).chain(SENSITIVE.map(Some)) {
                let tag = match name {
                    None => None,
                    Some(name) => Some(Sensitivity::named(name)?),
                };
                let reason = refusal("", access, trust, tag).unwrap_or_default();
                let index = reasons.iter().position(|known| *known == reason).unwrap_or_else(|| {
                    reasons.push(reason);
                    reasons.len() - 1
                });
                bytes.push(u8::try_from(index).ok()?);
            }
        }
    }
    count(&mut bytes, reasons.len());
    for reason in reasons {
        count(&mut bytes, reason.len());
        bytes.extend_from_slice(reason.as_bytes());
    }
    Some(bytes)
}

pub(super) fn pack(bytes: &mut Vec<u8>, root: &Value) -> Option<()> {
    use loom_compiler::libraries::manifest::{function_access, function_kind};
    use loom_strings::canonical;
    let sensitivity = |value: &Value, fallback| match value {
        Value::Null => Some(fallback),
        tag => {
            let name = tag.as_str()?;
            u8::try_from(SENSITIVE.iter().position(|&s| s == name)?).ok()
        }
    };
    let root_sensitive = sensitivity(root.field("sensitive"), u8::MAX)?;
    for key in ["name", "summary", "binding"] {
        text(bytes, root.field(key));
    }
    let functions = root.field("functions").as_list()?;
    count(bytes, functions.len());
    for function in functions {
        text(bytes, function.field("name"));
        bytes.push(function_kind(function.string("kind")?)? as u8);
        bytes.push(function_access(function.string("access")?)? as u8);
        bytes.push(sensitivity(function.field("sensitive"), root_sensitive)?);
        text(bytes, function.field("summary"));
        let parameters = function.field("parameters");
        let names = parameters.as_list()?;
        let optional = usize::try_from(function.integer("optional")?).ok()?;
        if optional > names.len() {
            return None;
        }
        count(bytes, optional);
        list(bytes, parameters, text);
        let details = function.field("parameterDetails").as_list().unwrap_or_default();
        let matches = |(name, detail): (&Value, &Value)| {
            let (Some(name), Some(parameter)) = (name.as_str(), detail.string("name")) else { return false };
            name == parameter || canonical(name) == canonical(parameter)
        };
        if details.len() == names.len() && names.iter().zip(details).all(matches) {
            count(bytes, details.len());
            for detail in details {
                let kind = detail.string("type")?;
                let nullable = matches!(detail.field("nullable"), Value::Bool(true));
                count(bytes, kind.len() + usize::from(nullable));
                bytes.extend_from_slice(kind.as_bytes());
                if nullable {
                    bytes.push(b'?');
                }
            }
        } else {
            count(bytes, 0);
        }
        text(bytes, function.field("permission"));
        text(bytes, function.field("returnType"));
        text(bytes, function.field("examples").as_list().and_then(|items| items.first()).unwrap_or(&Value::Null));
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn try_pack(source: &str) -> Option<()> {
        let root = json::parse(source)?;
        let mut bytes = Vec::new();
        pack(&mut bytes, &root)
    }

    #[test]
    fn pack_validates_library_sensitivity_without_fallback() {
        let empty = |sensitive: &str| {
            format!(r#"{{"name":"shop","summary":"","sensitive":{sensitive},"functions":[]}}"#)
        };
        let overridden = |root: &str| {
            format!(
                r#"{{"name":"shop","summary":"","sensitive":{root},"functions":[{{"name":"shop.buy","parameters":[],"optional":0,"kind":"action","access":"app","summary":"","sensitive":"money"}}]}}"#
            )
        };
        assert_eq!(try_pack(&empty("null")), Some(()));
        assert_eq!(try_pack(&empty(r#""signIn""#)), Some(()));
        assert_eq!(try_pack(&overridden(r#""signIn""#)), Some(()));
        assert_eq!(try_pack(&empty(r#""bogus""#)), None);
        assert_eq!(try_pack(&empty("7")), None);
        assert_eq!(try_pack(&overridden(r#""bogus""#)), None);
        assert_eq!(try_pack(&overridden("7")), None);
    }
}
