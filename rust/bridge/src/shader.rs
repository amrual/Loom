#![forbid(unsafe_code)]

use crate::{LoomBridgeAnswer, bytes, find, keep};
use loom_shader_program::{Kind, Program, Value};
use std::borrow::Cow;
use std::sync::{Arc, Mutex, Weak};

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(crate) struct LoomGlyphMeasure {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    advance: f64,
    ascent: f64,
    descent: f64,
    has_ink: usize,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(crate) struct LoomGlyphCell {
    source: usize,
    x: usize,
    y: usize,
    rect: [f64; 4],
    uv: [f32; 4],
    size: [f32; 2],
    offset: [f32; 2],
}

#[repr(C)]
#[derive(Default)]
pub(crate) struct LoomGlyphGrid {
    count: usize,
    columns: usize,
    cell_width: usize,
    cell_height: usize,
    width: usize,
    height: usize,
    scale: f64,
}

pub(crate) fn glyph_plan(
    input: &[LoomGlyphMeasure],
    outlines: bool,
    scale: f64,
    output: &mut [LoomGlyphCell],
) -> Option<LoomGlyphGrid> {
    use loom_render::glyph_atlas::{Measurement, Plan};
    let items = input.iter().map(|m| Measurement {
        ink: (m.has_ink != 0).then_some([m.x, m.y, m.width, m.height]),
        advance: m.advance,
        ascent: m.ascent,
        descent: m.descent,
    });
    let plan = Plan::new(scale, outlines, items.enumerate())?;
    for (i, dst) in output.get_mut(..plan.entries.len())?.iter_mut().enumerate() {
        let entry = &plan.entries[i];
        let [x, y] = plan.position(i);
        let cell = plan.atlas_cell(i);
        *dst = LoomGlyphCell {
            source: entry.value,
            x: x + plan.origin[0],
            y: y + plan.origin[1],
            rect: entry.outline.unwrap_or_default(),
            uv: cell.uv,
            size: cell.size,
            offset: cell.offset,
        };
    }
    Some(LoomGlyphGrid {
        count: plan.entries.len(),
        columns: plan.columns,
        cell_width: plan.cell[0],
        cell_height: plan.cell[1],
        width: plan.width(),
        height: plan.height(),
        scale: plan.scale,
    })
}

#[repr(C)]
#[derive(Default)]
pub(crate) struct Grid {
    columns: usize,
    rows: usize,
    block: f64,
}

impl Grid {
    pub(crate) fn new(width: f64, height: f64, block: f64, limit: usize) -> Self {
        let (columns, rows, block) =
            loom_runtime::display::scatter_dimensions(width, height, block, limit)
                .unwrap_or_default();
        Self {
            columns,
            rows,
            block,
        }
    }
}

pub(crate) fn metal_source(build: u64, input: &[u8]) -> LoomBridgeAnswer {
    use loom_compiler::shader;
    use loom_runtime::session::{Input, packet};
    bytes(|| {
        packet::unpacked(input, 1 << 20, |request| {
            let Input::List([Input::Text(file), Input::List(items)]) = request else {
                return None;
            };
            let blocks = items
                .iter()
                .map(|item| match item {
                    Input::List([Input::Int(line), Input::Text(source)]) => {
                        Some(Some((*line, Cow::Borrowed(*source))))
                    }
                    Input::List([Input::Int(line), Input::Int(program), Input::Text(name)]) => Some(
                        u64::try_from(*program)
                            .ok()
                            .and_then(find::<Shader>)
                            .and_then(|shader| shader.metal_source(name).ok())
                            .map(|source| (*line, Cow::Owned(source))),
                    ),
                    _ => None,
                })
                .collect::<Option<Vec<_>>>()?;
            let blocks = blocks.iter().flatten().map(|(line, source)| (*line, source.as_ref()));
            let text = shader::metal_source(file, blocks)?;
            match build {
                0 => Some(text.into_bytes()),
                1 => {
                    let (tag, mut data) = match shader::build_metal(&text, file) {
                        Ok(bytes) => (1, bytes),
                        Err(reason) => (0, reason.into_bytes()),
                    };
                    data.push(tag);
                    Some(data)
                }
                _ => None,
            }
        })?
    })
}

pub(crate) fn metal_diagnostic(length: u64, input: &[u8]) -> LoomBridgeAnswer {
    bytes(|| {
        let (file, log) = str::from_utf8(input)
            .ok()?
            .split_at_checked(length.try_into().ok()?)?;
        let (line, column, message) = loom_compiler::shader::diagnostic(log, file)?;
        Some(format!("{line}\n{column}\n{message}").into_bytes())
    })
}

type Shader = Arc<Program>;

const MAX_WORDS: usize = 2 << 20;

struct Words<'a>(&'a [u64]);

impl Words<'_> {
    fn take(&mut self) -> Option<u64> {
        let (word, tail) = self.0.split_first()?;
        self.0 = tail;
        Some(*word)
    }

    fn value(&mut self, depth: usize) -> Option<Value<'static>> {
        if depth > 264 {
            return None;
        }
        let tag = self.take()?;
        Some(match tag {
            0..=0xffff_ffff => Value::Int(tag as i64),
            0x1_0000_0000..=0x1_0010_0000 => {
                let n = tag as u32 as usize;
                if n > self.0.len() {
                    return None;
                }
                let mut list = Vec::with_capacity(n.min(1024));
                for _ in 0..n {
                    list.push(self.value(depth + 1)?);
                }
                Value::List(list)
            }
            0x2_0000_0000 => Value::Int(self.take()? as i64),
            0x2_0000_0001 => Value::Double(f64::from_bits(self.take()?)),
            0x2_0000_0002 => Value::Bool(false),
            0x2_0000_0003 => Value::Bool(true),
            0x2_0000_0004 => Value::Null,
            0x2_0000_0005 if depth == 1 => Value::Record(vec![
                ("p", self.value(2)?),
                ("l", self.value(2)?),
                ("r", self.value(2)?),
                ("b", self.value(2)?),
            ]),
            _ => return None,
        })
    }

    fn program(&mut self) -> Option<Value<'static>> {
        let name = Kind::ALL.get(usize::try_from(self.take()?).ok()?)?.name();
        let value = Value::Record(vec![
            ("v", Value::Int(Program::VERSION)),
            ("kind", Value::String(name)),
            ("g", self.value(0)?),
            ("gv", self.value(0)?),
            ("f", self.value(0)?),
        ]);
        self.0.is_empty().then_some(value)
    }
}

struct Entry {
    words: Box<[u64]>,
    shader: Weak<Program>,
}

fn share(words: &[u64], new: Option<Shader>) -> Option<Shader> {
    static RECENT: Mutex<Vec<Entry>> = Mutex::new(Vec::new());
    if words.len() > 4096 {
        return new;
    }
    let mut recent = RECENT.lock().unwrap_or_else(|e| e.into_inner());
    recent.retain(|e| e.shader.strong_count() != 0);
    for entry in recent.iter().rev() {
        if entry.words.as_ref() == words
            && let Some(shader) = entry.shader.upgrade()
        {
            return Some(shader);
        }
    }
    new.inspect(|shader| {
        if recent.len() == 8 {
            recent.remove(0);
        }
        recent.push(Entry {
            words: words.into(),
            shader: Arc::downgrade(shader),
        });
    })
}

pub(crate) fn program(words: Option<&[u64]>) -> LoomBridgeAnswer {
    let Some(words) = words.filter(|w| w.len() <= MAX_WORDS) else {
        return bytes(|| None);
    };
    if let Some(shader) = share(words, None) {
        return keep(|_| 0, || Some(shader));
    }
    let Some(value) = Words(words).program() else {
        return bytes(|| None);
    };
    match Program::from_value(&value) {
        Ok(program) => keep(|_| 0, || share(words, Some(Arc::new(program)))),
        Err(reason) => bytes(|| Some(reason.into_bytes())),
    }
}

pub(crate) fn words(id: u64) -> LoomBridgeAnswer {
    bytes(|| {
        let words = find::<Shader>(id)?.words();
        let words = words.unwrap_or_else(|reason| {
            std::iter::once(0)
                .chain(reason.bytes().map(u32::from))
                .collect()
        });
        Some(words.into_iter().flat_map(u32::to_le_bytes).collect())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::free;

    #[test]
    fn glyph_plan_returns_original_indices_after_skipping_empty_paths() {
        use crate::border::loom_shader_glyph_plan;
        let mut output = [LoomGlyphCell::default(); 2];
        let input = [
            LoomGlyphMeasure::default(),
            LoomGlyphMeasure {
                x: -1.25,
                y: -3.25,
                width: 2.25,
                height: 3.75,
                has_ink: 1,
                ..Default::default()
            },
        ];
        let grid = loom_shader_glyph_plan(input.as_ptr(), 2, true, 2., output.as_mut_ptr(), 2);
        assert_eq!([grid.count, grid.columns], [1, 1]);
        assert_eq!([grid.width, grid.height], [12, 15]);
        let cell = &output[0];
        assert_eq!([cell.source, cell.x, cell.y], [1, 1, 1]);
        assert_eq!(cell.rect, [-2.5, -4.5, 5., 6.5]);
        assert_eq!(cell.uv, [1. / 12., 1. / 15., 10. / 12., 13. / 15.]);
        assert_eq!(cell.size, [5., 6.5]);
        assert_eq!(cell.offset, [0., -1.25]);

        let grid = loom_shader_glyph_plan(input.as_ptr(), 2, false, 1., output.as_mut_ptr(), 2);
        assert_eq!(grid.count, 2);
        assert_eq!([grid.cell_width, grid.cell_height], [5, 7]);
        assert_eq!([output[1].source, output[1].x, output[1].y], [1, 8, 2]);
        let out = output.as_mut_ptr();
        assert_eq!(
            loom_shader_glyph_plan(input.as_ptr(), 2, true, 2., out, 1).count,
            0
        );
        assert_eq!(
            loom_shader_glyph_plan(std::ptr::null(), 2, true, 2., out, 2).count,
            0
        );
        assert_eq!(
            loom_shader_glyph_plan(out.cast(), 2, true, 2., out, 2).count,
            0
        );
    }

    #[test]
    fn identical_live_records_share_code_but_never_own_the_last_reference() {
        const L: u64 = 1 << 32;
        let words = [
            3,
            L,
            L,
            L + 1,
            2 * L + 5,
            0,
            L,
            48,
            L + 1,
            L + 2,
            3,
            L + 3,
            13,
            48,
            L + 2,
            0,
            22,
        ];
        let first = program(Some(&words));
        let second = program(Some(&words));
        let a = find::<Shader>(first.id).unwrap();
        let b = find::<Shader>(second.id).unwrap();
        assert!(Arc::ptr_eq(a.as_ref(), b.as_ref()));
        let weak = Arc::downgrade(a.as_ref());
        drop((a, b));
        assert!(free(first.id));
        assert!(weak.upgrade().is_some());
        assert!(free(second.id));
        assert!(weak.upgrade().is_none());
    }

    #[test]
    fn shader_metadata_with_unrepresentable_numbers_falls_back_to_defaults() {
        use loom_compiler::{Options, Trust, compile, libraries::Libraries};
        use loom_runtime::{
            binary::DecodeProfile,
            document::decode,
            model::{Trust as RuntimeTrust, Value as RuntimeValue},
            session::Session,
        };
        let libs = Libraries::standard();
        let options = Options {
            trust: Trust::Untrusted,
            prelude: None,
            libraries: &libs,
            resolver: None,
            source_id: None,
            lints: false,
            pixels: false,
        };
        for number in ["99999999999999999999.0", "\"-1e300\"", "\"inf\"", "\"nan\""] {
            let source = format!(
                "meta shaders = [\"tint\": [\"source\": \"s\", \"kind\": \"fill\", \"args\": {number}, \"colors\": [{number}, 2], \"line\": {number}]]\nText(\"a\")"
            );
            let bytes = compile(&source, &options).unwrap().document.encoded().unwrap();
            let doc = decode(&bytes, DecodeProfile::Standard).unwrap();
            let session = Session::open(doc, RuntimeTrust::App).unwrap();
            let values = session.values();
            let field = |record: RuntimeValue, target: &str| {
                let RuntimeValue::Record(id) = record else { return None };
                let (keys, vals) = values.record(id).ok()?;
                keys.iter()
                    .zip(vals)
                    .find_map(|(&k, &v)| (values.string(k).ok()? == target).then_some(v))
            };
            let shaders = field(session.document().meta.unwrap(), "shaders").unwrap();
            let tint = field(shaders, "tint").unwrap();
            assert_eq!(values.text(field(tint, "source").unwrap()).unwrap(), "s", "{number}");
            assert_eq!(values.text(field(tint, "kind").unwrap()).unwrap(), "fill", "{number}");
            assert_eq!(values.integer(field(tint, "args").unwrap()).unwrap_or(0), 0, "{number}");
            let RuntimeValue::List(range) = field(tint, "colors").unwrap() else { panic!() };
            let colors: Vec<i64> = values.list(range).unwrap().iter().map(|&v| values.integer(v).unwrap_or(0)).collect();
            assert_eq!(colors, [0, 2], "{number}");
            assert_eq!(values.integer(field(tint, "line").unwrap()).unwrap_or(1), 1, "{number}");
        }
    }
}
