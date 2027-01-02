mod blocks;
mod scan;

use super::{Codegen, Result, Scope, error};
use crate::syntax::{Arg, ArgValue, Expr as Ast, Location};
use crate::{Prop, PropKey, Trust, Value};
pub(super) use blocks::Block;
use blocks::Call;

const BUILTINS: &[&str] = &[
    "atlas",
    "aurora",
    "blob",
    "glow",
    "gradient",
    "grayscale",
    "identity",
    "meshGradient",
    "mosaic",
    "noise",
    "pixellate",
    "quad",
    "ripple",
    "scatter",
    "shimmer",
    "tint",
    "wave",
];
const CLOCK: &[&str] =
    &["speed", "boost", "boostDuration", "boostCurve", "key", "name", "since", "from", "to", "duration", "curve"];

impl Codegen<'_> {
    fn check_shader_passes(&self, value: &Ast, loc: Location) -> Result<()> {
        let Ast::List(items) = value else {
            return Ok(());
        };
        let fail = |s: &str| error(s, Some(loc));
        if items.len() > 8 {
            return Err(fail("shader takes at most 8 passes"));
        }
        for item in items {
            let Ast::Record(fields) = item else { continue };
            let (mut blur, mut shader, mut edge, mut args, mut pointer) = (false, None, false, None, false);
            for (key, value) in fields {
                match key.as_str() {
                    "blur" | "scale" => {
                        blur |= key == "blur";
                        if matches!(value, Ast::List(v) if v.len()!=2) {
                            return Err(fail(&format!("a pass {key} is one number or [x, y]")));
                        }
                    }
                    "shader" => shader = Some(value),
                    "edge" => {
                        edge = true;
                        if matches!(value,Ast::Literal(Value::String(mode)) if !matches!(&**mode,"clear"|"extend")) {
                            return Err(fail("a blur edge is \"clear\" or \"extend\""));
                        }
                    }
                    "within" => {
                        edge = true;
                        if matches!(value,Ast::List(items) if items.len()!=4) {
                            return Err(fail("a blur within is [x, y, width, height] in points"));
                        }
                    }
                    "linear" => {
                        edge = true;
                        if matches!(value,Ast::Literal(v) if !matches!(v,Value::Bool(_))) {
                            return Err(fail("a blur linear is true or false"));
                        }
                    }
                    "args" => {
                        if let Ast::List(v) = value {
                            args = Some(v.len());
                        }
                    }
                    "pointer" => {
                        pointer = true;
                        if matches!(value,Ast::Literal(v) if !v.as_int().is_some_and(|n|(0..8).contains(&n))) {
                            return Err(fail("a pass pointer is an argument slot from 0 to 7"));
                        }
                    }
                    _ => {
                        return Err(fail(&format!(
                            "unknown shader pass field {key}; a pass takes blur (with edge, within and linear) or shader (with args and pointer), and scale"
                        )));
                    }
                }
            }
            if blur == shader.is_some() {
                return Err(fail("a shader pass takes exactly one of blur: or shader:"));
            }
            if blur && args.is_some() {
                return Err(fail("a blur pass takes no args"));
            }
            if edge && !blur {
                return Err(fail("edge:, within: and linear: apply to blur passes only"));
            }
            if pointer && blur {
                return Err(fail("pointer: applies to shader passes only"));
            }
            if shader.is_some() && self.trust != Trust::App {
                return Err(fail(&format!(
                    "custom shader passes need app trust; a {} document may use blur passes only",
                    self.trust.name()
                )));
            }
            if let Some(Ast::Literal(Value::String(n))) = shader
                && let Some(info) = self.shader(n)
            {
                if matches!(info.kind, "instance" | "material" | "place") {
                    return Err(fail(&format!(
                        "{n} is a LOOM_{} shader; a shader pass takes a colour, distortion, layer or fill shader",
                        info.kind.to_ascii_uppercase()
                    )));
                }
                info.arity(n, args.unwrap_or(0), loc)?;
            }
        }
        Ok(())
    }

    pub(super) fn shader_prop(
        &mut self,
        args: &[Arg],
        fill: bool,
        via: &str,
        scope: &Scope,
        loc: Location,
    ) -> Result<Prop> {
        let mut name = None;
        let mut positional = Vec::new();
        let mut fields = Vec::new();
        let mut instanced = false;
        let mut place = None;
        for arg in args {
            let at = arg.loc.unwrap_or(loc);
            let fail = |s: &str| error(s, Some(at));
            let ArgValue::Expr(e) = &arg.value else {
                return Err(fail("shader takes values, not actions"));
            };
            let Some(label) = arg.label.as_deref() else {
                if name.is_none() {
                    name = Some(e);
                } else {
                    positional.push(e.clone());
                }
                continue;
            };
            match label {
                "shader" | "name" => {
                    name = Some(e);
                    continue;
                }
                "textures" => {
                    if self.trust != Trust::App {
                        return Err(fail("independent shader textures require app trust"));
                    }
                    if matches!(e,Ast::List(v) if v.len()>2) {
                        return Err(fail("shader takes at most two independent textures"));
                    }
                    self.note_texture_sources(e);
                }
                "animated" | "animatesArgs" => {}
                "fps" => {
                    if matches!(e,Ast::Literal(v) if !v.as_double().is_some_and(|n|n>0.0 && n<=240.0)) {
                        return Err(fail("fps: takes a frame rate from 1 to 240"));
                    }
                }
                "clock" => {
                    if let Ast::Record(options) = e
                        && let Some((key, _)) = options.iter().find(|(k, _)| !CLOCK.contains(&k.as_str()))
                    {
                        return Err(fail(&format!(
                            "unknown shader clock field {key}; a clock takes speed, boost, boostDuration, boostCurve, key, name, since, from, to, duration and curve"
                        )));
                    }
                }
                "passes" => self.check_shader_passes(e, at)?,
                "still" | "instances" | "place" if !fill => {
                    return Err(fail(&format!("{label}: belongs to MetalView")));
                }
                "still" => {}
                "instances" => {
                    let limit = if self.trust == Trust::App { 16384 } else { 512 };
                    if matches!(e,Ast::List(v) if v.len()>limit)
                        || matches!(e,Ast::Literal(v) if v.as_double().is_some_and(|n|n>limit as f64))
                    {
                        return Err(fail(&format!(
                            "MetalView takes at most {limit} instances in a {} document",
                            self.trust.name()
                        )));
                    }
                    instanced = true;
                }
                "place" => place = Some((e, at)),
                "args" => {
                    let Ast::List(items) = e else {
                        return Err(fail("shader args: takes a list"));
                    };
                    positional.extend_from_slice(items);
                    continue;
                }
                _ => return Err(fail(&format!("unknown shader argument {label}"))),
            }
            fields.push((label.to_owned(), e.clone()));
        }
        let name = name.ok_or_else(|| error("shader needs a function name", Some(loc)))?;
        if positional.len() > 8 {
            return Err(error("shader takes at most 8 arguments", Some(loc)));
        }
        self.check_shader(Call { name, args: &positional, via, fill, instanced, place, loc })?;
        fields.insert(0, ("value".into(), name.clone()));
        fields.push(("args".into(), Ast::List(positional)));
        if fill {
            fields.push(("fill".into(), Ast::Literal(Value::Bool(true))));
        }
        Ok(Prop::new(PropKey::Shader, self.prop_value(&Ast::Record(fields), scope)?))
    }
}

impl Codegen<'_> {
    pub(super) fn sprites(&self, args: &[Arg], loc: Location) -> Result<Ast> {
        let usage = "Sprites3D takes a LOOM_INSTANCE shader name and its arguments, then instances:, place: and depth:";
        let mut name = None;
        let mut positional = Vec::new();
        let mut fields = Vec::new();
        let mut place = None;
        let mut instanced = false;
        for arg in args {
            let at = arg.loc.unwrap_or(loc);
            let ArgValue::Expr(e) = &arg.value else { return Err(error(usage, Some(at))) };
            match arg.label.as_deref() {
                None if name.is_none() => {
                    let Ast::Literal(Value::String(n)) = e else {
                        return Err(error("Sprites3D names its LOOM_INSTANCE shader with a string", Some(at)));
                    };
                    name = Some((n, e));
                }
                None => positional.push(e.clone()),
                Some("instances") => {
                    let cap = if self.trust == Trust::App { 16384 } else { 512 };
                    if matches!(e,Ast::Literal(v) if !v.as_double().is_some_and(|n|n>=0.0 && n<=cap as f64)) {
                        return Err(error(
                            format!("Sprites3D(instances:) is 0…{cap} in a {} document", self.trust.name()),
                            Some(at),
                        ));
                    }
                    instanced = true;
                    fields.push(("instances".into(), e.clone()));
                }
                Some("place") => {
                    place = Some((e, at));
                    fields.push(("place".into(), e.clone()));
                }
                Some("depth") => {
                    let Ast::EnumCase(d) = e else {
                        return Err(error("Sprites3D(depth:) is .back or .front", Some(at)));
                    };
                    if !matches!(&**d, "back" | "front") {
                        return Err(error("Sprites3D(depth:) is .back or .front", Some(at)));
                    }
                    fields.push(("depth".into(), Ast::Literal(Value::string(d))));
                }
                _ => return Err(error(usage, Some(at))),
            }
        }
        let Some((n, name)) = name else { return Err(error(usage, Some(loc))) };
        let Some((placement, _)) = place else {
            return Err(error(
                "Sprites3D needs place: the LOOM_PLACE shader that puts each instance on the screen",
                Some(loc),
            ));
        };
        if !instanced {
            return Err(error("Sprites3D needs instances: how many sprites to place", Some(loc)));
        }
        if positional.len() > 8 {
            return Err(error("Sprites3D takes at most 8 shader arguments", Some(loc)));
        }
        if !self.shader_info.contains_key(n.as_ref()) {
            return Err(error(format!("Sprites3D names {n}, which is not a shader block of this document"), Some(loc)));
        }
        if self.trust != Trust::App
            && !(self.is_portable_shader(n)
                && matches!(placement,Ast::Literal(Value::String(p)) if self.is_portable_shader(p)))
        {
            return Err(error(
                format!(
                    "Sprites3D below app trust draws Loom shader blocks of this document; custom Metal needs app trust, and this document is {}",
                    self.trust.name()
                ),
                Some(loc),
            ));
        }
        self.check_shader(Call { name, args: &positional, via: "shader", fill: true, instanced: true, place, loc })?;
        fields.insert(0, ("name".into(), name.clone()));
        fields.push(("args".into(), Ast::List(positional)));
        Ok(Ast::Record(fields))
    }
}

#[derive(Default)]
pub(super) struct TextureSources {
    ids: std::collections::HashSet<std::rc::Rc<str>>,
    dynamic: bool,
}

impl TextureSources {
    fn add(&mut self, expr: &Ast) {
        if let Ast::Literal(Value::String(id)) = expr {
            self.ids.insert(id.clone());
        } else {
            self.dynamic = true;
        }
    }

    pub(super) fn layers(&self, nodes: &[crate::Node], meta: &mut crate::Record) {
        if !self.dynamic && self.ids.is_empty() {
            return;
        }
        let mut indices = Vec::new();
        for (index, node) in nodes.iter().enumerate() {
            if node.props.iter().any(|prop| {
                prop.key == PropKey::Id
                    && (self.dynamic
                        || match &prop.value {
                            crate::PropValue::Constant(Value::String(id)) => self.ids.contains(id),
                            _ => true,
                        })
            }) {
                indices.push(Value::Int(index as i64))
            }
        }
        meta.set("shaderTextureLayers", Value::list(indices));
    }
}

impl Codegen<'_> {
    pub(super) fn note_texture_sources(&mut self, expr: &Ast) {
        match expr {
            Ast::List(items) => {
                for item in items {
                    self.note_texture_sources(item)
                }
            }
            Ast::Ternary(_, yes, no) => {
                self.note_texture_sources(yes);
                self.note_texture_sources(no);
            }
            Ast::Record(fields) => {
                for (key, value) in fields {
                    if key == "element" {
                        self.textures.add(value)
                    }
                }
            }
            _ => self.textures.dynamic = true,
        }
    }

    pub(super) fn snapshot_source(&mut self, args: &[Arg], scope: &Scope, loc: Location) -> Result<Prop> {
        let mut fields = Vec::new();
        for (i, arg) in args.iter().enumerate() {
            let at = arg.loc.unwrap_or(loc);
            let ArgValue::Expr(expr) = &arg.value else {
                return Err(error("snapshotSource takes values, not actions", Some(at)));
            };
            let label = arg.label.as_deref().unwrap_or(if i == 0 { "ids" } else { "" });
            match label {
                "ids" => {
                    if let Ast::List(items) = expr {
                        if items.len() > 8 {
                            return Err(error("snapshotSource takes at most 8 ids", Some(at)));
                        }
                        for item in items {
                            self.textures.add(item)
                        }
                    } else {
                        self.textures.add(expr)
                    }
                }
                "padding" => {}
                _ => return Err(error("snapshotSource takes ids and padding:", Some(at))),
            }
            fields.push((label.to_owned(), expr.clone()));
        }
        if !fields.iter().any(|(label, _)| label == "ids") {
            return Err(error("snapshotSource needs the ids of the elements to capture", Some(loc)));
        }
        Ok(Prop::new(PropKey::SnapshotSource, self.prop_value(&Ast::Record(fields), scope)?))
    }
}
