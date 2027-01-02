#![allow(unsafe_code)]

use crate::audio;
use crate::mac_display::fits::{self, PictureFit};
use crate::vectors::LoomVectorPoint;
use loom_vectors::geometry::Rect as LoomVectorRect;
use crate::{
    DONE, FAILED, FAILED_ANSWER, LoomBridgeAnswer, REFUSED, REFUSED_ANSWER,
    asset_values::{self, LoomAssetLimits},
    bytes, clock, find, free, gltf,
    pixels, read, shader, signatures, spelling, split, text_tools,
    wire_bytes,
};
use loom_asset_values::document::{Limits, read as read_document};
use loom_physics_2d::Kernels;
#[cfg(target_os = "macos")]
use crate::core_text;
#[cfg(target_os = "macos")]
use std::ffi::c_void;
use std::{
    mem::forget,
    panic::{AssertUnwindSafe, catch_unwind},
    ptr::NonNull,
    slice,
};

const LONGEST_INPUT: usize = 64 * 1024 * 1024;

trait Number: Copy {}

macro_rules! numbers {
    ($($number:ty)*) => { $(impl Number for $number {})* };
}

numbers!(usize u8 u16 u32 u64 i8 i16 i32 i64 f32 f64);

use crate::reels::{self, LoomReel, LoomReelAsk, ReelFrame};
impl Number for ReelFrame {}

fn guard<R>(failed: R, work: impl FnOnce() -> R) -> R {
    catch_unwind(AssertUnwindSafe(work)).unwrap_or_else(|payload| {
        forget(payload);
        failed
    })
}

fn is_whole<T>(data: *const T, length: usize) -> bool {
    !data.is_null() && data.is_aligned() && length <= isize::MAX as usize / size_of::<T>()
}

fn lend<T: Number, R>(data: *const T, length: usize, work: impl FnOnce(Option<&[T]>) -> R) -> R {
    if length == 0 {
        work((!data.is_null()).then_some(&[]))
    } else {
        work(is_whole(data, length).then(|| unsafe { slice::from_raw_parts(data, length) }))
    }
}

fn lend_mut<T: Number, R>(
    data: *mut T,
    length: usize,
    work: impl FnOnce(Option<&mut [T]>) -> R,
) -> R {
    if length != 0 && is_whole(data, length) {
        unsafe { data.write_bytes(0, length) };
    }
    lend_written(data, length, work)
}

fn lend_written<T: Number, R>(
    data: *mut T,
    length: usize,
    work: impl FnOnce(Option<&mut [T]>) -> R,
) -> R {
    if length == 0 {
        work((!data.is_null()).then_some(&mut []))
    } else {
        work(is_whole(data, length).then(|| unsafe { slice::from_raw_parts_mut(data, length) }))
    }
}

fn overlaps<I, O>(input: *const I, count: usize, output: *mut O, length: usize) -> bool {
    let end = |start: usize, count: usize, size| start.saturating_add(count.saturating_mul(size));
    let ends =
        end(input.addr(), count, size_of::<I>()).min(end(output.addr(), length, size_of::<O>()));
    input.addr().max(output.addr()) < ends
}

fn fill<I: Number, O: Number>(
    input: *const I,
    count: usize,
    output: *mut O,
    length: usize,
    work: impl FnOnce(&[I], &mut [O]) -> bool,
) -> u32 {
    fill_from_two(
        (input, count),
        (no_input(), 0),
        (output, length),
        |input, _, output| work(input, output),
    )
}

fn no_input() -> *const u8 {
    NonNull::dangling().as_ptr()
}

fn fill_from_two<I: Number, J: Number, O: Number>(
    first: (*const I, usize),
    second: (*const J, usize),
    output: (*mut O, usize),
    work: impl FnOnce(&[I], &[J], &mut [O]) -> bool,
) -> u32 {
    pass(first, second, (no_input(), 0), output, true, |first, second, _: &[u8], output| work(first, second, output))
}

fn change<I: Number, J: Number, K: Number, O: Number>(
    first: (*const I, usize),
    second: (*const J, usize),
    third: (*const K, usize),
    output: (*mut O, usize),
    work: impl FnOnce(&[I], &[J], &[K], &mut [O]) -> bool,
) -> u32 {
    pass(first, second, third, output, false, work)
}

fn pass<I: Number, J: Number, K: Number, O: Number>(
    (first, count): (*const I, usize),
    (second, second_count): (*const J, usize),
    (third, third_count): (*const K, usize),
    (output, length): (*mut O, usize),
    empties: bool,
    work: impl FnOnce(&[I], &[J], &[K], &mut [O]) -> bool,
) -> u32 {
    guard(FAILED, || {
        if overlaps(first, count, output, length)
            || overlaps(second, second_count, output, length)
            || overlaps(third, third_count, output, length)
        {
            return REFUSED;
        }
        lend(first, count, |first| {
            lend(second, second_count, |second| {
                lend(third, third_count, |third| {
                    let (Some(first), Some(second), Some(third)) = (first, second, third) else {
                        return REFUSED;
                    };
                    let finish = |output: Option<&mut [O]>| {
                        let is_done =
                            output.is_some_and(|output| work(first, second, third, output));
                        if is_done { DONE } else { REFUSED }
                    };
                    if empties {
                        lend_mut(output, length, finish)
                    } else {
                        lend_written(output, length, finish)
                    }
                })
            })
        })
    })
}

fn short_answer(data: Option<Vec<u8>>, out: *mut u8, capacity: usize) -> LoomBridgeAnswer {
    let Some(data) = data else { return REFUSED_ANSWER };
    let length = data.len();
    if length > capacity { return crate::bytes(|| Some(data)) }
    lend_mut(out, capacity, |out| {
        let Some(dest) = out.and_then(|v| v.get_mut(..length)) else { return FAILED_ANSWER };
        dest.copy_from_slice(&data);
        LoomBridgeAnswer { length, ..LoomBridgeAnswer::empty(DONE) }
    })
}

fn lend_short<R>(data: *const u8, length: usize, work: impl FnOnce(Option<&[u8]>) -> R) -> R {
    match length {
        0 => work(Some(&[])),
        1..=LONGEST_INPUT => lend(data, length, work),
        _ => work(None),
    }
}

#[macro_export]
macro_rules! border {
    ($(answer $name:ident = $work:expr;)*) => {
        $(#[unsafe(no_mangle)]
        extern "C" fn $name(id: u64, input: *const u8, count: usize) -> $crate::LoomBridgeAnswer {
            unsafe { $crate::answer(id, (input, count), $work) }
        })*
    };
    ($(fill $name:ident = $work:expr;)*) => {
        $(#[unsafe(no_mangle)]
        extern "C" fn $name(
            id: u64,
            input: *const u8,
            count: usize,
            output: *mut u8,
            length: usize,
        ) -> u32 {
            unsafe { $crate::answer_into(id, (input, count), (output, length), $work) }
        })*
    };
}

#[doc(hidden)]
pub unsafe fn answer(
    id: u64,
    (input, count): (*const u8, usize),
    work: impl FnOnce(u64, &[u8]) -> LoomBridgeAnswer,
) -> LoomBridgeAnswer {
    guard(FAILED_ANSWER, || {
        lend(input, count, |input| {
            input.map_or(REFUSED_ANSWER, |input| work(id, input))
        })
    })
}

#[doc(hidden)]
pub unsafe fn answer_into(
    id: u64,
    (input, count): (*const u8, usize),
    (output, length): (*mut u8, usize),
    work: impl FnOnce(u64, &[u8], &mut [u8]) -> bool,
) -> u32 {
    fill(input, count, output, length, |input, output| {
        work(id, input, output)
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn loom_bridge_read(id: u64, buffer: *mut u8, length: usize) -> bool {
    guard(false, || {
        let copy = |bytes: &[u8]| {
            bytes.len() == length && fill(bytes.as_ptr(), bytes.len(), buffer, length, read) == DONE
        };
        if crate::page::host::is_fast_id(id) {
            return crate::page::host::with_fast_request(id, copy).unwrap_or(false);
        }
        crate::with::<Vec<u8>, _>(id, |bytes| copy(bytes))
            .unwrap_or_else(|| crate::picture_layer::read(id, copy))
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn loom_bridge_free(id: u64) -> bool {
    guard(false, || free(id))
}

crate::border! {
    fill loom_markdown_parse = crate::markdown::parse;
}

crate::border! {
    answer loom_page_fill = crate::page::fill;
    answer loom_cli_request = crate::language_server::request;
    answer loom_shader_source = crate::shader::metal_source;
    answer loom_page_compile_plan = crate::page::compile_plan;
    answer loom_color_transform = crate::page::color::transform;
    answer loom_markdown_rich = crate::markdown::rich;
    answer loom_spans_parse = crate::page::spans::parse;
    answer loom_text_question = crate::page::fonts::question;
}

#[unsafe(no_mangle)]
extern "C" fn loom_compiler_run(call: Option<crate::page::host::Call>) -> LoomBridgeAnswer {
    guard(FAILED_ANSWER, || {
        let Some(call) = call else { return REFUSED_ANSWER };
        let host = crate::page::host::Asker::new(0, call);
        let ask = |kind, mut request: Vec<u8>| {
            host.ask_with(kind, &mut request, |bytes| Some(bytes.to_vec()))
        };
        ask(0, Vec::new()).map_or(REFUSED_ANSWER, |input| crate::compiler::request(&input, &ask))
    })
}

crate::border! {
    answer loom_editor_open = crate::text_editor::open;
    answer loom_editor_lay = crate::text_editor::lay;
    answer loom_editor_frames = crate::text_editor::frames;
}

use loom_wire_bytes::sha256;

#[unsafe(no_mangle)]
extern "C" fn loom_wire_sha256_digest(
    bytes: *const u8,
    count: usize,
    output: *mut u8,
    length: usize,
) -> u32 {
    fill(bytes, count, output, length, |bytes, output| {
        wire_bytes::write_digest(output, || sha256::digest(bytes))
    })
}

#[unsafe(no_mangle)]
extern "C" fn loom_wire_bytes_unpack_into(
    kind: u32,
    input: *const u8,
    count: usize,
    output: *mut u8,
    length: usize,
) -> u32 {
    fill(input, count, output, length, |input, output| {
        wire_bytes::unpack_into(kind, input, output)
    })
}

#[unsafe(no_mangle)]
extern "C" fn loom_wire_bytes_json(
    input: *const u8,
    count: usize,
    nodes: usize,
    depth: usize,
    unique_keys: bool,
    is_strict: bool,
) -> LoomBridgeAnswer {
    guard(FAILED_ANSWER, || {
        let limits = Limits { nodes, depth, unique_keys, is_strict };
        lend(input, count, |input| bytes(|| read_document(input?, limits)))
    })
}

#[unsafe(no_mangle)]
extern "C" fn loom_asset_values_json(
    input: *const u8,
    length: usize,
    limits: LoomAssetLimits,
    requires_record: bool,
    unique_keys: bool,
) -> LoomBridgeAnswer {
    guard(FAILED_ANSWER, || {
        lend(input, length, |input| {
            asset_values::json(input, limits, requires_record, unique_keys)
        })
    })
}

#[unsafe(no_mangle)]
extern "C" fn loom_asset_answer(message: *const u8, length: usize) -> LoomBridgeAnswer {
    guard(FAILED_ANSWER, || {
        lend(message, length, asset_values::answer)
    })
}

#[unsafe(no_mangle)]
extern "C" fn loom_asset_values_check(
    payload: *const u8,
    length: usize,
    limits: LoomAssetLimits,
) -> bool {
    guard(false, || {
        lend(payload, length, |payload| {
            asset_values::check(payload, limits)
        })
    })
}

fn state(done: Option<()>) -> u32 {
    done.map_or(REFUSED, |()| DONE)
}

#[unsafe(no_mangle)]
extern "C" fn loom_mixer_clip(ticket: u64, bytes: *const u8, count: usize) -> bool {
    guard(false, || {
        lend(bytes, count, |bytes| {
            crate::sounds::deliver(ticket, bytes.unwrap_or_default())
        })
    })
}

#[unsafe(no_mangle)]
extern "C" fn loom_mixer_sources(places: *mut f32, count: usize) -> usize {
    guard(0, || {
        lend_mut(places, count, |places| {
            crate::sounds::sources(places.unwrap_or_default())
        })
    })
}

#[unsafe(no_mangle)]
extern "C" fn loom_mixer_render(source: usize, samples: *mut f32, count: usize) -> bool {
    guard(false, || {
        lend_mut(samples, count, |samples| {
            samples.is_some_and(|samples| crate::sounds::render(source, samples))
        })
    })
}

use crate::vectors::LoomVectorPlan;
use loom_vectors::text_path::{self, Cluster, Glyph, Layout, Pen, TextBox, TextPath};

numbers!(Cluster Glyph Layout Pen);

#[unsafe(no_mangle)]
extern "C" fn loom_vector_table_open(bytes: *const u8, length: usize) -> LoomBridgeAnswer {
    guard(FAILED_ANSWER, || {
        lend(bytes, length, crate::vectors::table_open)
    })
}

#[unsafe(no_mangle)]
extern "C" fn loom_vector_plan(
    path: TextPath,
    animate: bool,
    carried: f64,
    text: TextBox,
    pens: *const Pen,
    pen_count: usize,
    glyphs: *const Glyph,
    count: usize,
    tracking: f64,
    retained: *const Cluster,
    retained_count: usize,
    output: *mut Layout,
    length: usize,
) -> LoomVectorPlan {
    guard(LoomVectorPlan { state: FAILED, ..Default::default() }, || {
        let mut result = LoomVectorPlan::default();
        let state = pass(
            (pens, pen_count),
            (glyphs, count),
            (retained, retained_count),
            (output, length),
            true,
            |pens, glyphs, retained, out| {
                if out.len() != glyphs.len() || !(1..=8).contains(&path.copies) || !glyphs.is_empty() && !retained.is_empty() {
                    return false;
                }
                let layouts = text_path::layouts(&text, pens, glyphs, 1, tracking);
                let mut measured = Vec::new();
                let clusters = if layouts.is_empty() {
                    retained
                } else {
                    measured.reserve_exact(layouts.len() * path.copies as usize);
                    for copy in 0..path.copies {
                        measured.extend(layouts.iter().map(|item| Cluster { distance: item.distance, copy }));
                    }
                    out[..layouts.len()].copy_from_slice(&layouts);
                    &measured
                };
                result = crate::vectors::plan(path, clusters, animate, carried);
                result.layouts = layouts.len();
                true
            },
        );
        if state != DONE { result.state = state }
        result
    })
}

numbers!(LoomVectorPoint LoomVectorRect);

use crate::vectors::LoomVectorRead;
use loom_vectors::vector::Limits as LoomVectorLimits;

#[unsafe(no_mangle)]
extern "C" fn loom_vector_open(
    bytes: *const u8,
    length: usize,
    start: usize,
    limits: LoomVectorLimits,
    is_checked: bool,
) -> LoomVectorRead {
    guard(LoomVectorRead::failed(), || {
        lend_optional(bytes, length, |bytes| {
            bytes.map_or_else(LoomVectorRead::failed, |bytes| crate::vectors::open(bytes, start, &limits, is_checked))
        })
    })
}

use loom_render::text::{paint, placement as text_placement};

impl Number for paint::Range {}

impl Number for paint::Line {}
impl Number for paint::LinePaint {}

#[unsafe(no_mangle)]
extern "C" fn loom_text_steps(
    plan: paint::Paint, output: *mut u32, capacity: usize, lines: *const paint::Line, count: usize,
    colors: *const paint::Range, inks: usize, ops: *mut paint::LinePaint,
) -> usize {
    guard(0, || {
        let mixed = overlaps(lines, count, ops, count) || overlaps(colors, inks, ops, count)
            || overlaps(lines, count, output, capacity) || overlaps(colors, inks, output, capacity)
            || overlaps(ops.cast_const(), count, output, capacity);
        if mixed { return 0 }
        lend(lines, count, |lines| lend(colors, inks, |colors| lend_mut(ops, count, |ops| lend_mut(output, capacity, |out| {
            let lines = if count == 0 { &[] } else { lines? };
            let colors = if inks == 0 { &[] } else { colors? };
            let out = out?;
            let mut used = 0;
            plan.walk(|step| {
                if let Some(slot) = out.get_mut(used) { *slot = step as u32; }
                used += 1;
            });
            if used > capacity { return None }
            if count != 0 {
                for (op, line) in ops?.iter_mut().zip(lines) { *op = line.paint(colors); }
            }
            Some(used)
        })))).unwrap_or(0)
    })
}

#[test]
fn text_paint_plans_the_steps_and_every_line_in_one_call() {
    let plan = paint::Paint { strikes: true, underlined: true, ..Default::default() };
    let mut expected = Vec::new();
    plan.walk(|step| expected.push(step as u32));
    let line = |top: f64, drifts| paint::Line {
        span: paint::Range { start: 0, length: 4 },
        top,
        bottom: top + 10.,
        min_y: 0.,
        max_y: 50.,
        drifts,
        ..Default::default()
    };
    let lines = [line(-20., false), line(5., false), line(5., true), line(60., false)];
    let colors = [paint::Range { start: 0, length: 4 }];
    let mut steps = [0; 12];
    let mut ops = [paint::LinePaint { mode: paint::Mode::Split, index: 7, save: true }; 4];
    let used = loom_text_steps(plan, steps.as_mut_ptr(), steps.len(), lines.as_ptr(), lines.len(), colors.as_ptr(), colors.len(), ops.as_mut_ptr());
    assert_eq!(used, expected.len());
    assert_eq!(&steps[..used], expected);
    assert_eq!(ops, lines.map(|line| line.paint(&colors)));
    assert_eq!((ops[0].mode, ops[3].mode), (paint::Mode::Skip, paint::Mode::Skip));
    assert!(ops[1].save && !ops[2].save);
    let used = loom_text_steps(plan, steps.as_mut_ptr(), steps.len(), lines.as_ptr(), lines.len(), std::ptr::null(), 0, ops.as_mut_ptr());
    assert_eq!(used, expected.len());
    assert_eq!(ops.map(|op| op.mode), [paint::Mode::Skip, paint::Mode::Line, paint::Mode::Runs, paint::Mode::Skip]);
    let hosted = paint::Paint { hosted: true, ..Default::default() };
    assert_eq!(loom_text_steps(hosted, steps.as_mut_ptr(), steps.len(), std::ptr::null(), 0, std::ptr::null(), 0, std::ptr::null_mut()), 4);
    assert_eq!(loom_text_steps(plan, steps.as_mut_ptr(), 2, lines.as_ptr(), lines.len(), colors.as_ptr(), colors.len(), ops.as_mut_ptr()), 0);
    assert_eq!(loom_text_steps(plan, steps.as_mut_ptr(), steps.len(), std::ptr::null(), 4, colors.as_ptr(), colors.len(), ops.as_mut_ptr()), 0);
    assert_eq!(loom_text_steps(plan, steps.as_mut_ptr(), steps.len(), lines.as_ptr(), lines.len(), colors.as_ptr(), colors.len(), std::ptr::null_mut()), 0);
    assert_eq!(loom_text_steps(plan, steps.as_mut_ptr(), steps.len(), ops.as_ptr().cast(), 1, colors.as_ptr(), colors.len(), ops.as_mut_ptr()), 0);
}

#[unsafe(no_mangle)]
extern "C" fn loom_text_image_place(request: text_placement::Placement) -> text_placement::Image {
    guard(Default::default(), || request.place())
}

impl Number for text_tools::LoomPieceGlyph {}
impl Number for text_tools::LoomPieceSpan {}

#[unsafe(no_mangle)]
extern "C" fn loom_text_piece_spans(
    glyphs: *const text_tools::LoomPieceGlyph,
    count: usize,
    start: i64,
    end: i64,
    slabs: bool,
    token: bool,
    edge: f64,
    spans: *mut text_tools::LoomPieceSpan,
) -> usize {
    guard(0, || {
        let mut used = 0;
        let state = fill(glyphs, count, spans, count, |glyphs, spans| {
            used = text_tools::piece(glyphs, start..end, slabs, token, edge, spans);
            true
        });
        if state == DONE { used } else { 0 }
    })
}

#[unsafe(no_mangle)]
extern "C" fn loom_text_piece_clip(
    left: f64, right: f64, edge: f64, origin: f64, scale: f64, offset: f64,
    inverse: f64, underline: bool, y: f64, height: f64,
) -> text_tools::LoomPieceClip {
    guard(text_tools::LoomPieceClip::default(), || {
        text_tools::piece_clip(left, right, edge, origin, scale, offset, inverse, underline, y, height)
    })
}

use crate::text_morph::{
    self, LoomTextMorphCell, LoomTextMorphChange, LoomTextMorphEdit, LoomTextMorphFill,
    LoomTextMorphLayer, LoomTextMorphLetter, LoomTextMorphLine, LoomTextMorphPlan,
    LoomTextMorphRaster, LoomTextMorphRequest, LoomTextMorphSize,
};

numbers!(LoomTextMorphLine LoomTextMorphLetter LoomTextMorphCell LoomTextMorphFill LoomTextMorphLayer);

#[unsafe(no_mangle)]
extern "C" fn loom_text_morph_edit(
    units: *const u16,
    count: usize,
    lines: *const LoomTextMorphLine,
    line_count: usize,
    size: LoomTextMorphSize,
    request: LoomTextMorphRequest,
    atlas: *mut LoomTextMorphCell,
    cells: usize,
    side: usize,
    scale: f64,
    smooth: bool,
) -> LoomTextMorphEdit {
    guard(LoomTextMorphEdit::default(), || {
        if cells != 0 {
            return lend_written(atlas, cells, |atlas| {
                let [width, height] = loom_render::glyph_atlas::text_grid(atlas?, side, scale, smooth)?;
                let mut edit = LoomTextMorphEdit::default();
                edit.atlas_width = width;
                edit.atlas_height = height;
                Some(edit)
            }).unwrap_or_default();
        }
        if units.is_null() && lines.is_null() && count == 0 && line_count == 0 { return request.plan(); }
        lend(units, count, |units| {
            lend(lines, line_count, |lines| text_morph::edit(units?, lines?, size))
        })
        .unwrap_or_default()
    })
}

#[unsafe(no_mangle)]
extern "C" fn loom_text_morph_tracks(
    units: *const u16,
    count: usize,
    lines: *const LoomTextMorphLine,
    line_count: usize,
    carets: *const f64,
    caret_count: usize,
    size: LoomTextMorphSize,
    old: LoomTextMorphRaster,
    new: LoomTextMorphRaster,
    old_letters: *const LoomTextMorphLetter,
    old_letter_count: usize,
    old_cells: *const LoomTextMorphCell,
    old_cell_count: usize,
    new_letters: *const LoomTextMorphLetter,
    new_letter_count: usize,
    new_cells: *const LoomTextMorphCell,
    new_cell_count: usize,
    fills: *const LoomTextMorphFill,
    fill_count: usize,
    old_is_hosted: bool,
    motion: LoomTextMorphChange,
    output: *mut LoomTextMorphLayer,
    capacity: usize,
) -> LoomTextMorphPlan {
    guard(LoomTextMorphPlan::default(), || {
        lend(units, count, |units| {
            lend(lines, line_count, |lines| {
                lend(carets, caret_count, |carets| {
                    lend(old_letters, old_letter_count, |before| {
                        lend(old_cells, old_cell_count, |prior| {
                            lend(new_letters, new_letter_count, |after| {
                                lend(new_cells, new_cell_count, |next| {
                                    lend(fills, fill_count, |fills| {
                                        lend_mut(output, capacity, |output| {
                                            let texts = text_morph::Texts {
                                                units: units?,
                                                lines: lines?,
                                                carets: carets?,
                                                size,
                                                rasters: [old, new],
                                                letters: [before?, after?],
                                                cells: [prior?, next?],
                                                fills: fills?,
                                                old_is_hosted,
                                            };
                                            text_morph::layers(&texts, motion, output?)
                                        })
                                    })
                                })
                            })
                        })
                    })
                })
            })
        })
        .unwrap_or_default()
    })
}

fn lend_optional<T: Number, R>(
    data: *const T,
    length: usize,
    work: impl FnOnce(Option<&[T]>) -> R,
) -> R {
    if length == 0 {
        work(Some(&[]))
    } else {
        lend(data, length, work)
    }
}

#[unsafe(no_mangle)]
extern "C" fn loom_field_text_runs(
    text: *const u8,
    length: usize,
    starts: *const i64,
    count: usize,
    backwards: *const i64,
    backwards_count: usize,
) -> LoomBridgeAnswer {
    guard(FAILED_ANSWER, || {
        crate::bytes(|| {
            lend_optional(text, length, |text| {
                lend_optional(starts, count, |starts| {
                    lend_optional(backwards, backwards_count, |backwards| {
                        text_tools::field_runs(text?, starts?, backwards?)
                    })
                })
            })
        })
    })
}

#[unsafe(no_mangle)]
extern "C" fn loom_text_link_batch(
    text: *const u8,
    length: usize,
    kinds: u32,
    system: *const u32,
    known: usize,
    answer: *mut u32,
    count: usize,
) -> usize {
    guard(0, || {
        if overlaps(text, length, answer, count) || overlaps(system, known, answer, count) {
            return 0;
        }
        lend(text, length, |text| {
            let Some(text) = text else { return 0 };
            lend(system, known, |system| {
                lend_mut(answer, count, |answer| {
                    answer.map_or(0, |answer| {
                        text_tools::link_batch(text, kinds, system, answer)
                    })
                })
            })
        })
    })
}

#[unsafe(no_mangle)]
extern "C" fn loom_signatures_verify(
    signature: *const u8,
    signature_length: usize,
    digest: *const u8,
    digest_length: usize,
    certificate: *const u8,
    certificate_length: usize,
) -> bool {
    guard(false, || {
        lend(signature, signature_length, |signature| {
            lend(digest, digest_length, |digest| {
                lend(certificate, certificate_length, |certificate| {
                    signatures::verify(signature, digest, certificate)
                })
            })
        })
    })
}

#[unsafe(no_mangle)]
extern "C" fn loom_signatures_record(message: *const u8, length: usize) -> LoomBridgeAnswer {
    guard(FAILED_ANSWER, || lend(message, length, signatures::record))
}

pub fn loom_page_open(
    document: *const u8,
    length: usize,
    trust: u32,
    config: *const u8,
    config_length: usize,
) -> LoomBridgeAnswer {
    guard(FAILED_ANSWER, || {
        lend(document, length, |doc| {
            lend(config, config_length, |settings| {
                crate::page::open(doc, trust, settings)
            })
        })
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn loom_page_open_hosted(
    document: *const u8,
    length: usize,
    trust: u32,
    config: *const u8,
    config_length: usize,
    host: u64,
    call: Option<extern "C" fn(u64, u32, u64, usize)>,
) -> crate::LoomPageOpening {
    guard(crate::LoomPageOpening::without_page(FAILED_ANSWER), || {
        let Some(call) = call else {
            return crate::LoomPageOpening::without_page(REFUSED_ANSWER);
        };
        let asker = crate::page::host::Asker::new(host, call);
        lend(document, length, |doc| {
            lend(config, config_length, |settings| {
                crate::page::open_with_facts(doc, trust, settings, asker)
            })
        })
    })
}

#[unsafe(no_mangle)]
extern "C" fn loom_expression_evaluate(
    program: *const u8,
    program_length: usize,
    expr: u32,
    app: bool,
    input: *const u8,
    length: usize,
    call: Option<extern "C" fn(u64, u32, u64, usize)>,
) -> LoomBridgeAnswer {
    guard(FAILED_ANSWER, || {
        let Some(call) = call else { return REFUSED_ANSWER; };
        lend(program, program_length, |code| {
            lend(input, length, |args| {
                crate::page::expression::evaluate(
                    code,
                    expr,
                    app,
                    args,
                    crate::page::host::Asker::new(0, call),
                )
            })
        })
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn loom_page_answer(request: u64, answer: *const u8, length: usize) -> bool {
    guard(false, || {
        lend(answer, length, |bytes| {
            crate::page::host::answer(request, bytes)
        })
    })
}

#[unsafe(no_mangle)]
extern "C" fn loom_page_element_into(
    id: u64,
    instance: u32,
    buffer: *mut u8,
    capacity: usize,
) -> LoomBridgeAnswer {
    guard(FAILED_ANSWER, || {
        lend_written(buffer, capacity, |dst| {
            dst.map_or(REFUSED_ANSWER, |dst| crate::page::element_into(id, instance, dst))
        })
    })
}

#[unsafe(no_mangle)]
extern "C" fn loom_ca_scene_asset(id: u64, width: usize, height: usize, input: *const u8, count: usize) -> bool {
    guard(false, || count <= 128 << 20 && lend(input, count, |data| {
        data.is_some_and(|data| crate::scene_files::deliver(id, width, height, data)
            || crate::mac_display::panels::deliver(id, width, height, data)
            || id == crate::mac_display::scene_letters::FONT && crate::mac_display::scene_letters::deliver(width, height, data))
    }))
}

#[unsafe(no_mangle)]
pub(crate) extern "C" fn loom_ca_present(
    slot: &std::cell::Cell<u64>, page: u64, scale: f64, raises: bool, context: usize,
    sink: Option<crate::mac_display::Sink>, now: f64, routes: *const u64, count: usize,
) -> u32 {
    guard(FAILED, || {
        use crate::page::host::DISPLAY_TICK;
        let Some(sink) = sink else { return FAILED };
        let present = |routes: Option<&[u64]>| {
            crate::mac_display::present_raised(slot.get(), page, scale, raises, context, sink, routes).unwrap_or(FAILED)
        };
        if now == 0. {
            if slot.get() == 0 { slot.set(crate::mac_display::open_with_controls(true).id) }
            if count == 0 { return present(Some(&[])) }
            return lend(routes, count.min(crate::mac_display::MOST_ROUTES), |ids| match ids {
                Some(ids) => present(Some(ids)),
                None => FAILED,
            });
        }
        if !now.is_finite() || now < 0. || !scale.is_finite() || scale <= 0. || DISPLAY_TICK.replace(true) { return FAILED }
        let result = guard(FAILED, || {
            match crate::page::advance_display(page, now) {
                Some(true) => present(None),
                Some(false) => 8,
                None => FAILED,
            }
        });
        DISPLAY_TICK.set(false);
        result
    })
}

#[unsafe(no_mangle)]
extern "C" fn loom_ca_picture_fit(page: u64, style: Option<&crate::mac_display::Style>, width: usize, height: usize) -> PictureFit {
    guard(PictureFit::default(), || style.and_then(|style| fits::picture_fit(page, style, [width, height])).unwrap_or_default())
}

#[unsafe(no_mangle)]
pub extern "C" fn loom_page_motion(id: u64) -> LoomBridgeAnswer {
    guard(FAILED_ANSWER, || crate::page::motion(id))
}

#[unsafe(no_mangle)]
extern "C" fn loom_ca_inside(handle: u64, page: u64, node: u32, ordinal: u32, context: usize, sink: Option<crate::mac_display::Sink>) -> bool {
    guard(false, || sink.and_then(|sink| crate::mac_display::inside(handle, page, node, ordinal, context, sink)).is_some())
}

#[unsafe(no_mangle)]
pub extern "C" fn loom_page_accessibility_action(
    id: u64,
    revision: u64,
    row: u32,
    action: u32,
    data: *const u8,
    length: usize,
) -> LoomBridgeAnswer {
    guard(FAILED_ANSWER, || {
        lend(data, length, |input| {
            crate::page::interaction::accessibility_action(id, revision, row, action, input)
        })
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn loom_page_observe(id: u64, request: *const u8, length: usize) -> LoomBridgeAnswer {
    guard(FAILED_ANSWER, || {
        lend(request, length, |data| crate::page::observe(id, data))
    })
}

fn loom_page_accessibility(id: u64) -> LoomBridgeAnswer {
    guard(FAILED_ANSWER, || crate::page::accessibility(id))
}

#[unsafe(no_mangle)]
pub extern "C" fn loom_page_input(id: u64, commands: *const u8, length: usize) -> LoomBridgeAnswer {
    guard(FAILED_ANSWER, || {
        lend(commands, length, |data| {
            crate::page::interaction::dispatch(id, data)
        })
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn loom_page_advance(id: u64, commands: *const u8, length: usize) -> LoomBridgeAnswer {
    guard(FAILED_ANSWER, || {
        lend(commands, length, |data| {
            crate::page::step(id, data, crate::page::Output::Advance)
        })
    })
}

#[cfg(target_arch = "x86_64")]
pub fn physics_2d_kernels() -> Kernels {
    if is_x86_feature_detected!("avx2") && is_x86_feature_detected!("fma") {
        unsafe { Kernels::fused() }
    } else {
        Kernels::default()
    }
}

#[cfg(not(target_arch = "x86_64"))]
pub fn physics_2d_kernels() -> Kernels {
    Kernels::default()
}

pub fn physics_kernels() -> loom_physics::Kernels {
    #[cfg(target_arch = "x86_64")]
    if is_x86_feature_detected!("avx") && is_x86_feature_detected!("fma") {
        return unsafe { loom_physics::Kernels::fused() };
    }
    loom_physics::Kernels::default()
}

#[unsafe(no_mangle)]
extern "C" fn loom_pixels_draw(
    program: *const f64,
    count: usize,
    images: *const u8,
    image_length: usize,
    pixels: *mut u8,
    length: usize,
) -> u32 {
    change(
        (program, count),
        (images, image_length),
        (no_input(), 0),
        (pixels, length),
        |program, images, _, pixels| pixels::draw(program, images, pixels),
    )
}

numbers!(pixels::LoomPixelBlur);

#[unsafe(no_mangle)]
pub(super) extern "C" fn loom_pixels_blur(
    pixels: *mut u8,
    length: usize,
    size: Option<&mut pixels::LoomPixelSize>,
    stride: usize,
    passes: *const pixels::LoomPixelBlur,
    count: usize,
) -> u32 {
    let Some(size) = size else { return REFUSED };
    change(
        (passes, count),
        (no_input(), 0),
        (no_input(), 0),
        (pixels, length),
        |passes, _, _, pixels| pixels::blur(pixels, size, stride, passes),
    )
}

use crate::shader::{LoomGlyphCell, LoomGlyphGrid, LoomGlyphMeasure};

numbers!(LoomGlyphMeasure LoomGlyphCell);

#[unsafe(no_mangle)]
pub(super) extern "C" fn loom_shader_glyph_plan(
    input: *const LoomGlyphMeasure,
    count: usize,
    outlines: bool,
    scale: f64,
    output: *mut LoomGlyphCell,
    capacity: usize,
) -> LoomGlyphGrid {
    guard(LoomGlyphGrid::default(), || {
        if count > 256 || capacity != count {
            return LoomGlyphGrid::default();
        }
        let mut grid = None;
        fill(input, count, output, capacity, |input, output| {
            grid = shader::glyph_plan(input, outlines, scale, output);
            grid.is_some()
        });
        grid.unwrap_or_default()
    })
}

fn edit<I: Number, O: Number>(
    input: *const I,
    count: usize,
    output: *mut O,
    length: usize,
    work: impl FnOnce(&[I], &mut [O]) -> bool,
) -> u32 {
    edit_from_two(
        (input, count),
        (no_input(), 0),
        (output, length),
        |input, _, out| work(input, out),
    )
}

fn edit_from_two<I: Number, J: Number, O: Number>(
    first: (*const I, usize),
    second: (*const J, usize),
    output: (*mut O, usize),
    work: impl FnOnce(&[I], &[J], &mut [O]) -> bool,
) -> u32 {
    if output.1 == 0 {
        return REFUSED;
    }
    change(first, second, (no_input(), 0), output, |a, b, _, out| {
        work(a, b, out)
    })
}

#[cfg(target_os = "macos")]
numbers!(core_text::Found core_text::Row label::Wanted);

#[cfg(target_os = "macos")]
#[unsafe(no_mangle)]
unsafe extern "C" fn loom_label_stacked(
    text: *const c_void,
    typesetter: *const c_void,
    filler: *const c_void,
    mark: *const c_void,
    known: *const c_void,
    spans: *const label::Wanted,
    count: usize,
    ask: core_text::Ask,
    options: *const block_layout::Options,
    described: usize,
    blocks: *const block_layout::Block,
    total: usize,
    rows: *mut core_text::Row,
    row_room: usize,
    boxes: *mut block_layout::Backdrop,
    box_room: usize,
    found: *mut core_text::Found,
) -> *const c_void {
    guard(std::ptr::null(), || {
        let given = [span(spans, count), span(options, described), span(blocks, total)];
        if !apart(&given, &[span(rows, row_room), span(boxes, box_room), span(found, 1)]) {
            return std::ptr::null();
        }
        fn held<'a, K>(object: &'a *const c_void) -> Option<&'a system::Object<K>> {
            unsafe { system::Object::lent(object) }
        }
        let shown = lend_optional(spans, count, |spans| lend_optional(options, described, |options| lend_optional(blocks, total, |blocks| {
            lend_optional_written(rows, row_room, |rows| lend_optional_written(boxes, box_room, |boxes| lend_written(found, 1, |found| {
                let text = held(&text)?;
                let given = core_text::Given {
                    text,
                    setter: system::Setter::of(held(&typesetter)?, text.len().saturating_sub(ask.first)),
                    filler: held(&filler)?,
                    mark: held(&mark),
                    known: held(&known).zip(spans).map(|(lines, spans)| core_text::Known { lines, spans }),
                };
                let (lines, answer) = core_text::lay(&given, ask, options?.first(), blocks?, rows?, boxes?)?;
                *found?.first_mut()? = answer;
                Some(lines.into_raw())
            })))
        })));
        shown.unwrap_or(std::ptr::null())
    })
}

#[cfg(target_os = "macos")]
pub(crate) mod system {
    use std::{ffi::c_void, marker::PhantomData, ptr};

    type Raw = *const c_void;
    const FLOAT64: isize = 6;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Span {
        location: isize,
        length: isize,
    }

    #[repr(C)]
    struct ArrayCallbacks {
        version: isize,
        retain: Raw,
        release: Raw,
        description: Raw,
        equal: Raw,
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        static kCFTypeArrayCallBacks: ArrayCallbacks;
        fn CFRetain(object: Raw) -> Raw;
        fn CFRelease(object: Raw);
        fn CFAttributedStringGetLength(text: Raw) -> isize;
        fn CFAttributedStringGetString(text: Raw) -> Raw;
        fn CFAttributedStringCreateWithSubstring(allocator: Raw, text: Raw, span: Span) -> Raw;
        fn CFAttributedStringCreateMutableCopy(allocator: Raw, longest: isize, text: Raw) -> Raw;
        fn CFAttributedStringReplaceString(text: Raw, span: Span, replacement: Raw);
        fn CFAttributedStringSetAttribute(text: Raw, span: Span, key: Raw, value: Raw);
        fn CFStringGetCharacters(string: Raw, span: Span, into: *mut u16);
        fn CFStringGetLineBounds(
            string: Raw,
            span: Span,
            begin: *mut isize,
            end: *mut isize,
            contents_end: *mut isize,
        );
        fn CFStringGetRangeOfComposedCharactersAtIndex(string: Raw, at: isize) -> Span;
        fn CFNumberCreate(allocator: Raw, kind: isize, value: Raw) -> Raw;
        fn CFArrayCreate(
            allocator: Raw,
            values: *const Raw,
            count: isize,
            callbacks: *const ArrayCallbacks,
        ) -> Raw;
        fn CFArrayGetCount(array: Raw) -> isize;
        fn CFArrayGetValueAtIndex(array: Raw, at: isize) -> Raw;
    }

    #[link(name = "CoreText", kind = "framework")]
    unsafe extern "C" {
        static kCTKernAttributeName: Raw;
        fn CTTypesetterCreateWithAttributedString(text: Raw) -> Raw;
        fn CTTypesetterSuggestLineBreak(typesetter: Raw, start: isize, width: f64) -> isize;
        fn CTTypesetterSuggestClusterBreak(typesetter: Raw, start: isize, width: f64) -> isize;
        fn CTTypesetterCreateLineWithOffset(typesetter: Raw, span: Span, offset: f64) -> Raw;
        fn CTLineCreateTruncatedLine(line: Raw, width: f64, kind: u32, token: Raw) -> Raw;
        fn CTLineGetTypographicBounds(
            line: Raw,
            ascent: *mut f64,
            descent: *mut f64,
            leading: *mut f64,
        ) -> f64;
        fn CTLineGetTrailingWhitespaceWidth(line: Raw) -> f64;
        fn CTLineGetGlyphRuns(line: Raw) -> Raw;
        fn CTRunGetStatus(run: Raw) -> u32;
    }

    pub enum Text {}
    pub enum Chars {}
    pub enum Value {}
    pub enum List {}
    pub enum Typesetter {}
    pub enum Line {}

    #[repr(transparent)]
    pub struct Object<K>(ptr::NonNull<c_void>, PhantomData<K>);

    impl<K> Object<K> {
        fn created(object: Raw) -> Option<Self> {
            ptr::NonNull::new(object.cast_mut()).map(|held| Self(held, PhantomData))
        }

        pub(super) unsafe fn retained(object: Raw) -> Option<Self> {
            (!object.is_null()).then(|| unsafe { CFRetain(object) }).and_then(Self::created)
        }

        pub(super) unsafe fn lent(object: &Raw) -> Option<&Self> {
            (!object.is_null()).then(|| unsafe { &*ptr::from_ref(object).cast() })
        }

        fn raw(&self) -> Raw {
            self.0.as_ptr()
        }

        pub(super) fn into_raw(self) -> Raw {
            std::mem::ManuallyDrop::new(self).raw()
        }
    }

    impl<K> Clone for Object<K> {
        fn clone(&self) -> Self {
            unsafe { CFRetain(self.raw()) };
            Self(self.0, PhantomData)
        }
    }

    impl<K> Drop for Object<K> {
        fn drop(&mut self) {
            unsafe { CFRelease(self.raw()) }
        }
    }

    impl Object<Text> {
        pub fn len(&self) -> isize {
            unsafe { CFAttributedStringGetLength(self.raw()) }
        }

        pub fn characters(&self, start: isize, into: &mut [u16]) -> bool {
            let length = into.len() as isize;
            if start < 0 || length > self.len() - start {
                return false;
            }
            let span = Span { location: start, length };
            unsafe {
                CFStringGetCharacters(
                    CFAttributedStringGetString(self.raw()),
                    span,
                    into.as_mut_ptr(),
                )
            };
            true
        }

        pub fn composed_length(&self, at: isize) -> Option<isize> {
            (0..self.len()).contains(&at).then(|| unsafe {
                let string = CFAttributedStringGetString(self.raw());
                CFStringGetRangeOfComposedCharactersAtIndex(string, at).length
            })
        }

        pub fn line_bounds(&self, at: isize) -> Option<(isize, isize)> {
            (0..self.len()).contains(&at).then(|| {
                let (mut end, mut contents_end) = (0, 0);
                let span = Span { location: at, length: 0 };
                unsafe {
                    CFStringGetLineBounds(
                        CFAttributedStringGetString(self.raw()),
                        span,
                        ptr::null_mut(),
                        &mut end,
                        &mut contents_end,
                    )
                };
                (contents_end, end)
            })
        }

        pub fn filled_prefix(&self, at: isize, filler: &Object<Chars>, kern: f64) -> Option<Self> {
            if !(0..self.len()).contains(&at) {
                return None;
            }
            let prefix = Span { location: 0, length: at + 1 };
            let kept = Self::created(unsafe {
                CFAttributedStringCreateWithSubstring(ptr::null(), self.raw(), prefix)
            })?;
            let copy = Self::created(unsafe {
                CFAttributedStringCreateMutableCopy(ptr::null(), 0, kept.raw())
            })?;
            let number = Object::<Value>::created(unsafe {
                CFNumberCreate(ptr::null(), FLOAT64, (&raw const kern).cast())
            })?;
            let line_break = Span { location: at, length: 1 };
            unsafe { CFAttributedStringReplaceString(copy.raw(), line_break, filler.raw()) };
            let tail = Span { location: at, length: copy.len() - at };
            unsafe { CFAttributedStringSetAttribute(copy.raw(), tail, kCTKernAttributeName, number.raw()) };
            Some(copy)
        }
    }

    impl Object<List> {
        pub fn of<'a>(lines: impl Iterator<Item = &'a Object<Line>>) -> Option<Self> {
            let values: Vec<Raw> = lines.map(Object::raw).collect();
            Self::created(unsafe {
                CFArrayCreate(
                    ptr::null(),
                    values.as_ptr(),
                    values.len() as isize,
                    &raw const kCFTypeArrayCallBacks,
                )
            })
        }

        pub fn line(&self, at: usize) -> Option<Object<Line>> {
            let at = isize::try_from(at).ok()?;
            if at >= unsafe { CFArrayGetCount(self.raw()) } {
                return None;
            }
            unsafe { Object::retained(CFArrayGetValueAtIndex(self.raw(), at)) }
        }
    }

    impl Object<Typesetter> {
        pub fn new(text: &Object<Text>) -> Option<Self> {
            Self::created(unsafe { CTTypesetterCreateWithAttributedString(text.raw()) })
        }
    }

    pub struct Setter<'a> {
        held: &'a Object<Typesetter>,
        length: isize,
    }

    impl<'a> Setter<'a> {
        pub fn of(held: &'a Object<Typesetter>, length: isize) -> Self {
            Self { held, length }
        }

        pub fn suggest_line(&self, start: isize, width: f64) -> Option<isize> {
            (0..self.length)
                .contains(&start)
                .then(|| unsafe { CTTypesetterSuggestLineBreak(self.held.raw(), start, width) })
        }

        pub fn suggest_cluster(&self, start: isize, width: f64) -> Option<isize> {
            (0..self.length)
                .contains(&start)
                .then(|| unsafe { CTTypesetterSuggestClusterBreak(self.held.raw(), start, width) })
        }

        pub fn line(&self, start: isize, count: isize, offset: f64) -> Option<Object<Line>> {
            if start < 0 || count <= 0 || count > self.length - start {
                return None;
            }
            let span = Span { location: start, length: count };
            Object::created(unsafe {
                CTTypesetterCreateLineWithOffset(self.held.raw(), span, offset)
            })
        }
    }

    impl Object<Line> {
        pub fn truncated(&self, width: f64, kind: u32, mark: &Self) -> Option<Self> {
            Self::created(unsafe { CTLineCreateTruncatedLine(self.raw(), width, kind, mark.raw()) })
        }

        pub fn width(&self) -> f64 {
            let none = ptr::null_mut();
            unsafe { CTLineGetTypographicBounds(self.raw(), none, none, none) }
        }

        pub fn trailing(&self) -> f64 {
            unsafe { CTLineGetTrailingWhitespaceWidth(self.raw()) }
        }

        pub fn contains_rtl(&self) -> bool {
            let runs = unsafe { CTLineGetGlyphRuns(self.raw()) };
            !runs.is_null() && (0..unsafe { CFArrayGetCount(runs) }).any(|index| {
                let run = unsafe { CFArrayGetValueAtIndex(runs, index) };
                !run.is_null() && unsafe { CTRunGetStatus(run) } & 1 != 0
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{bytes, keep};
    use std::{
        panic::panic_any,
        ptr::{null, null_mut, without_provenance},
    };

    #[test]
    fn routing_before_the_first_frame_uses_the_same_presenter() {
        use crate::mac_display::slide_tests::accept;
        let page = crate::page::motion_tests::test_page("Rect().fill(\"#ff0000\").frame(width: 20, height: 10)");
        let display = std::cell::Cell::new(0);
        let target = crate::with_page_snapshot(page, |s| s.session.instances()[0].identity.0).unwrap();
        let show = |ids: &[u64]| loom_ca_present(&display, page, 2., false, 0, Some(accept), 0., ids.as_ptr(), ids.len());
        assert_eq!(show(&[target]), 1);
        let id = display.get();
        assert_ne!(id, 0);
        assert_eq!(show(&[target]), 0);
        let mut many = [u64::MAX; crate::mac_display::MOST_ROUTES + 1];
        many[crate::mac_display::MOST_ROUTES - 1] = target;
        assert_eq!(show(&many), 1);
        assert_eq!(show(&many[..crate::mac_display::MOST_ROUTES]), 0);
        many.swap(0, crate::mac_display::MOST_ROUTES - 1);
        assert_eq!(show(&many), 1);
        assert_eq!(loom_ca_present(&display, page, 2., false, 0, Some(accept), 0., null(), 1), FAILED);
        assert_eq!(display.get(), id);
        assert_eq!(show(&[]), 1);
        assert_eq!(show(&[]), 0);
        assert_eq!(display.get(), id);
        assert!(free(id) && free(page));
    }

    #[test]
    fn scroll_offsets_and_end_anchors() {
        use loom_runtime::layout::request::Anchor;
        let offset = |value, content: f64, viewport: f64| loom_motion::clamped(value, (content - viewport).max(0.));
        assert_eq!(offset(-10., 200., 100.), 0.);
        assert_eq!(offset(150., 200., 100.), 100.);
        assert_eq!(offset(10., 50., 100.), 0.);
        for name in ["bottom", "trailing", "end"] {
            assert_eq!(Anchor::named(name), Anchor::End, "{name}");
        }
        assert_ne!(Anchor::named("leading"), Anchor::End);
    }

    #[test]
    fn a_finished_scroll_flight_has_no_time_left() {
        assert_eq!(scroll::displayed(0., 0., 0., 10., 12.).remaining, 0.);
    }

    #[test]
    fn a_pager_keeps_the_leading_offset_in_a_right_to_left_strip() {
        use loom_runtime::{layout::{box_model::Size, request::{Anchor, Seen, element_offset}, tree::Point}, model::Frame};
        let cell = Frame { x: 150., y: 0., width: 40., height: 20. };
        let view = Seen {
            viewport: Frame { x: 0., y: 0., width: 100., height: 50. },
            size: Size { width: 100., height: 50. },
            offset: Point { x: 20., y: 0. },
            insets: [0., 0.],
        };
        let target = |pager: bool| element_offset(cell, view, true, !pager, Anchor::named("leading"), 8.).unwrap();
        assert_eq!(target(false), 102.);
        assert_eq!(target(true), 178.);
    }

    #[test]
    fn span_plan_rejects_aliasing_short_buffers_and_invalid_lengths() {
        let mark = SpanFields { start: 1, length: 1, slots: [1, 2, 3, 4, 5, 6] };
        let mut output = [mark; 4];
        let ptr = output.as_mut_ptr();
        assert_eq!(loom_span_plan(3, ptr, 1, ptr, 3), 0);
        assert_eq!(loom_span_plan(3, &mark, 1, ptr, 2), 0);
        assert_eq!(loom_span_plan(3, &mark, usize::MAX, ptr, 3), 0);
        assert_eq!(loom_span_plan(3, &mark, 1, ptr, usize::MAX), 0);
        assert_eq!(loom_span_plan(3, &mark, 1, null_mut(), 3), 0);
        assert_eq!(loom_span_plan(3, null(), 1, ptr, 3), 0);
        assert_eq!(loom_span_plan(3, &mark, 0, ptr, 1), 1);
        assert_eq!(output[0], SpanFields { length: 3, ..Default::default() });
        assert_eq!(loom_span_plan(3, &mark, 1, ptr, 3), 3);
        assert_eq!(output[1], mark);
        assert_eq!(output[3], mark);
    }

    #[test]
    fn reel_calls_leave_refused_buffers_untouched() {
        let mut output = [17u64, 42];
        let numbers = output.as_mut_ptr();
        let bytes = numbers.cast::<u8>().wrapping_add(3);
        assert_eq!(loom_reel_show(1, bytes, 8, reels::visible(4), numbers.cast(), 1).count, 0);
        assert_eq!(output, [17, 42]);
        assert!(!loom_reel_delivered(1, 4, bytes, 8, numbers, 2));
        assert_eq!(output, [17, 42]);
    }

    #[test]
    fn editing_an_initialized_buffer_keeps_the_background_and_checks_both_ranges() {
        let mut out = [4u32, 9];
        let at = out.as_mut_ptr();
        let blend = |a: &[u32], b: &mut [u32]| {
            b[0] += a[0];
            true
        };
        let src = [2u32];
        assert_eq!(edit(at, 1, at, 2, blend), REFUSED);
        assert_eq!(edit(null(), 1, at, 2, blend), REFUSED);
        assert_eq!(edit(src.as_ptr(), 1, null_mut(), 2, blend), REFUSED);
        assert_eq!(
            edit(src.as_ptr(), 1, at.wrapping_byte_add(1), 1, blend),
            REFUSED
        );
        assert_eq!(edit(src.as_ptr(), 1, at, usize::MAX, blend), REFUSED);
        assert_eq!(edit(src.as_ptr(), 1, at, 2, |_, _| panic!("test")), FAILED);
        assert_eq!(edit(src.as_ptr(), 1, at, 2, blend), DONE);
        assert_eq!(out, [6, 9]);
    }

    #[test]
    fn measured_and_retained_letters_follow_the_same_path() {
        let rect = LoomVectorRect { x: 0., y: 0., width: 100., height: 100. };
        let path = TextPath { rect, radius: 12., offset: -8., speed: 16., inset: 1., copies: 2 };
        let text = TextBox { lines: 1, height: 10., origin: [0.; 2], is_centered: true };
        let pens = [Pen { line: 0, location: 1, x: 12., advance: 8., line_start: 0. }];
        let glyph = Glyph { line: 0, location: 1, frame: rect, origin: [0.; 2] };
        let glyphs = [Glyph { location: 0, ..glyph }, glyph];
        let mut out = [Layout { glyph: 0, copy: 0, center: [0.; 2], anchor: [0.; 2], distance: 0. }; 2];
        let plan = |glyphs: &[Glyph], kept: &[Cluster], out: &mut [Layout]| {
            loom_vector_plan(path, true, 30., text, pens.as_ptr(), pens.len(), glyphs.as_ptr(), glyphs.len(), 4.,
                             kept.as_ptr(), kept.len(), out.as_mut_ptr(), out.len())
        };
        let first = plan(&glyphs, &[], &mut out);
        assert_eq!((first.state, first.layouts, out[0].glyph, out[0].distance), (DONE, 1, 1, 18.));
        let kept = [0, 1].map(|copy| Cluster { distance: 18., copy });
        let next = plan(&[], &kept, &mut []);
        assert_eq!((next.state, next.layouts, next.frames), (DONE, 0, first.frames));
        assert_eq!((first.duration, first.carried), (next.duration, next.carried));
        assert_eq!(find::<Vec<u8>>(first.samples.id).unwrap(), find::<Vec<u8>>(next.samples.id).unwrap());
        assert!(free(first.samples.id) && free(next.samples.id));
        assert_eq!(plan(&glyphs, &[], &mut out[..1]).state, REFUSED);
        assert_eq!(plan(&glyphs, &kept, &mut out).state, REFUSED);
    }

    #[test]
    fn path_data_returns_the_exact_prefix_and_required_space() {
        let text = b"M-0 0.9007199254740993 2 3 A0 5 0 014 5L6";
        let mut output = [0.; 9];
        let parse = |values: &mut [f64]| loom_path_data(text.as_ptr(), text.len(), Default::default(), values.as_mut_ptr(), values.len());
        let size = parse(&mut output[..8]);
        assert_eq!((size.length, size.whole), (9, false));
        assert!(!parse(&mut output).whole);
        assert_eq!(output.map(f64::to_bits), [0., -0., 0.9007199254740993, 1., 2., 3., 1., 4., 5.].map(f64::to_bits));
        let out = output.as_mut_ptr();
        assert_eq!(loom_path_data(out.cast(), 8, Default::default(), out, 9).length, 0);
    }

    #[test]
    fn path_data_produces_layer_curves_and_placed_mask_commands() {
        let text = b"M0 0 Q3 6 6 0 Z";
        let read = |target, values: &mut [f64]| loom_path_data(text.as_ptr(), text.len(), target, values.as_mut_ptr(), values.len());
        let mut out = [0.; 13];
        let target = PathTarget { kind: 1, ..Default::default() };
        let size = read(target, &mut out);
        assert_eq!((size.whole, size.length), (true, 11));
        assert_eq!(&out[..11], &[0., 0., 0., 3., 2., 4., 4., 4., 6., 0., 4.]);
        let target = PathTarget { kind: 2, x: 1., y: 20., width: 12., height: 12., box_width: 6., box_height: 6. };
        assert_eq!(read(target, &mut out[..4]).length, 13);
        assert!(read(target, &mut out).whole);
        assert_eq!(out, [0., 3., 0., 1., 20., 2., 5., 12., 9., 12., 13., 20., 3.]);
        assert!(loom_pixels::bounds(&out).unwrap().is_some());
        assert!(!read(PathTarget { box_width: 0., ..target }, &mut out).whole);
    }

    #[test]
    fn path_data_limits_the_whole_string_instead_of_one_coordinate() {
        let mut text = format!("M1.{} 1", "0".repeat(loom_vectors::path::MAX_BYTES - 5));
        let mut values = [0.; 3];
        let mut parse = |s: &str| loom_path_data(s.as_ptr(), s.len(), Default::default(), values.as_mut_ptr(), values.len());
        assert!(parse(&text).whole);
        text.push(' ');
        assert_eq!(parse(&text).length, 0);
        assert_eq!(values, [0., 1., 1.]);
    }

    #[test]
    fn path_data_keeps_finished_commands_and_reads_numbers_as_their_text() {
        let mut values = vec![0.; 100_000];
        let mut parse = |s: &str| {
            let size = loom_path_data(s.as_ptr(), s.len(), Default::default(), values.as_mut_ptr(), values.len());
            (size.whole, values[..size.length].to_vec())
        };
        for tail in ["!", " L7", " A1 2 0 0", " C1 2 3 4 5", "\0L7 8"] {
            let (whole, found) = parse(&format!("M-0 1 2 3 A0 5 0 014 5{tail}"));
            assert!(!whole, "{tail:?}");
            assert_eq!(found, [0., -0., 1., 1., 2., 3., 1., 4., 5.], "{tail:?}");
            assert_eq!(found[1].to_bits(), (-0f64).to_bits());
        }
        let (whole, found) = parse(&format!("M0 0{}", "h1".repeat(32_766)));
        assert!(whole && found.len() == 3 * 32_767);
        assert_eq!(found[found.len() - 2..], [32_766., 0.]);
        let mut seed = 7u64;
        let mut next = |limit: u64| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            (seed >> 33) % limit
        };
        let mut numbers: Vec<String> = ["0", "-0", "+0", "-0.0", "00012.50", "5.", ".5", "-.25", "+7", "0.1", "53.3888407", "1000000000",
            "999999999.999999", "123456789.123456", "123456789.1234567", "0.000000000000001", "0.12345678901234567890",
            "000000000000000000001", "900719.9254740992", "900719.9254740993", "0.9007199254740993", "0.0000000000000000001",
            "0.00000000000000000001", "1e3", "9E-1", "9.5", "91", "-2.5E-3", "1e-320"].map(String::from).into();
        for _ in 0..4_000 {
            let mut number = ["", "-", "+"][next(3) as usize].to_string();
            for _ in 0..1 + next(9) { number += &next(10).to_string(); }
            if next(2) == 0 {
                number.push('.');
                for _ in 0..next(19) { number += &next(10).to_string(); }
            }
            if next(8) == 0 { number += &format!("e-{}", next(100)); }
            numbers.push(number);
        }
        for number in &numbers {
            let expected: f64 = number.parse().unwrap();
            assert_eq!(parse(&format!("M{number} 1")).1[1].to_bits(), expected.to_bits(), "{number}");
        }
        for number in ["1000000001", "-1000000000.01", "999999999999999", "1e10", "1000000000000000000000", "-", ".", "1e400"] {
            assert!(!parse(&format!("M{number} 1")).0, "{number}");
        }
    }

    #[test]
    fn shader_source_validates_portable_blocks_and_refuses_bad_packets() {
        let text = |s: &str| [&[5], &(s.len() as u32).to_le_bytes()[..], s.as_bytes()].concat();
        let key = |s: &str| [&(s.len() as u32).to_le_bytes()[..], s.as_bytes()].concat();
        let int = |n: u64| [&[3], &n.to_le_bytes()[..]].concat();
        let list = |items: &[Vec<u8>]| {
            [&[6], &(items.len() as u32).to_le_bytes()[..], &items.concat()].concat()
        };
        let record = |fields: &[(&str, Vec<u8>)]| {
            let mut body = Vec::new();
            for (k, v) in fields {
                body.extend(key(k));
                body.extend(v);
            }
            [&[7], &(fields.len() as u32).to_le_bytes()[..], &body].concat()
        };
        let body = list(&[list(&[
            int(3),
            list(&[int(13), int(48), list(&[int(0), int(1)])]),
        ])]);
        let func = record(&[("p", int(0)), ("l", list(&[])), ("r", int(48)), ("b", body)]);
        let fill = record(&[
            ("v", int(1)),
            ("kind", text("fill")),
            ("g", list(&[])),
            ("gv", list(&[])),
            ("f", list(&[func])),
        ]);
        assert_eq!(loom_shader_source(0, null(), 1).state, REFUSED);
        let library = |blocks: &[Vec<u8>]| {
            let input = [b"LPI1".to_vec(), list(&[text("a.loom"), list(blocks)])].concat();
            let answer = loom_shader_source(0, input.as_ptr(), input.len());
            let bytes = find::<Vec<u8>>(answer.id).unwrap().to_vec();
            assert!(free(answer.id));
            bytes
        };
        let block = |name: &str, kind: &str, prog: Vec<u8>| {
            list(&[int(3), text(name), text(kind), prog])
        };
        let empty = library(&[]);
        let made = library(&[block("s", "fill", fill.clone())]);
        let line = b"#line 3 \"a.loom\"\n";
        assert!(made[empty.len()..].starts_with(line));
        let source = str::from_utf8(&made[empty.len() + line.len()..]).unwrap();
        assert!(source.starts_with("LOOM_FILL(s)"));
        let given = list(&[int(3), text(source.strip_suffix('\n').unwrap())]);
        assert_eq!(library(&[given]), made);
        for bad_name in ["", "1s", "a b"] {
            assert_eq!(library(&[block(bad_name, "fill", fill.clone())]), empty);
        }
        assert_eq!(library(&[block("s", "color", fill)]), empty);
        assert_eq!(library(&[block("s", "fill", vec![0])]), empty);
    }

    #[test]
    fn a_pointer_between_two_elements_is_refused() {
        let (text, numbers) = ([0x61, 0x62], [1.0, 2.0]);
        for shift in 0..=8 {
            let number = numbers.as_ptr().wrapping_byte_add(shift);
            let first = lend::<f64, _>(number, 1, |numbers| numbers.map(|numbers| numbers[0]));
            assert_eq!(first.is_some(), shift % 8 == 0);
        }
    }

    #[test]
    fn digest_requires_an_exact_output_buffer() {
        let mut output = [0; 33];
        for length in [31, 33, 32] {
            let status = loom_wire_sha256_digest(b"abc".as_ptr(), 3, output.as_mut_ptr(), length);
            assert_eq!(status, if length == 32 { DONE } else { REFUSED });
            if length != 32 {
                assert_eq!(output, [0; 33]);
            }
        }
        assert_eq!(output[..32], sha256::digest(b"abc"));
        assert_eq!(output[32], 0);
    }

    #[test]
    fn a_call_writes_straight_into_a_buffer() {
        let double = |input: &[u16], output: &mut [f32]| {
            assert!(input != [0], "a panic on purpose");
            let is_whole = input.len() == output.len();
            for (place, &number) in output.iter_mut().zip(input).filter(|_| is_whole) {
                *place = f32::from(number) * 2.0;
            }
            is_whole
        };
        let (input, mut output) = ([1, 2, 3], [7.0; 3]);
        let place = output.as_mut_ptr();
        assert_eq!(fill(input.as_ptr(), 3, place, usize::MAX, double), REFUSED);
        assert_eq!(fill(null(), 3, place, 3, double), REFUSED);
        assert_eq!(fill(input.as_ptr(), 3, null_mut(), 3, double), REFUSED);
        assert_eq!(output, [7.0; 3]);
        let place = output.as_mut_ptr();
        assert_eq!(fill([0].as_ptr(), 1, place, 1, double), FAILED);
        assert_eq!(output, [0.0, 7.0, 7.0]);
        assert_eq!(
            fill(input.as_ptr(), 2, output.as_mut_ptr(), 3, double),
            REFUSED
        );
        assert_eq!(output, [0.0; 3]);
        assert_eq!(
            fill(input.as_ptr(), 3, output.as_mut_ptr(), 3, double),
            DONE
        );
        assert_eq!(output, [2.0, 4.0, 6.0]);
    }

    #[test]
    fn an_input_and_an_output_that_overlap_are_refused() {
        let mut shared = [1u32, 2, 3, 4];
        let start = shared.as_mut_ptr();
        for (shift, count, expected) in
            [(0, 2, REFUSED), (2, 1, REFUSED), (4, 2, DONE), (0, 0, DONE)]
        {
            let input = start.cast::<u16>().wrapping_add(shift);
            assert_eq!(fill(input, count, start, 2, |_, _| true), expected);
        }
        let input = start.cast::<u16>().wrapping_add(3);
        assert_eq!(
            fill(input, 2, start.wrapping_add(2), 2, |_, _| true),
            REFUSED
        );
        assert_eq!(fill(input, 1, start.wrapping_add(2), 2, |_, _| true), DONE);
        assert_eq!(shared, [0; 4]);
    }

    #[test]
    fn a_buffer_that_was_never_written_is_filled_before_the_call() {
        let mut buffer = Box::<[u32; 4]>::new_uninit();
        let sum = |_: &[u8], output: &mut [u32]| {
            output[0] = output.iter().sum::<u32>() + 1;
            true
        };
        assert_eq!(
            fill([1].as_ptr(), 1, buffer.as_mut_ptr().cast(), 4, sum),
            DONE
        );
        assert_eq!(*unsafe { buffer.assume_init() }, [1, 0, 0, 0]);
    }

    #[test]
    fn a_document_is_refused_without_its_bytes_and_past_its_limits() {
        let text = b"{\"b\":[1],\"a\":\"\\n\"}";
        let read = |text, count, nodes| {
            let answer = loom_wire_bytes_json(text, count, nodes, 2, true, false);
            assert!(answer.state == REFUSED || free(answer.id));
            (answer.state, answer.length)
        };
        assert_eq!(read(null(), text.len(), 9), (REFUSED, 0));
        assert_eq!(read(text.as_ptr(), text.len() - 1, 9), (REFUSED, 0));
        assert_eq!(read(text.as_ptr(), text.len(), 3), (REFUSED, 0));
        assert_eq!(read(text.as_ptr(), text.len(), 4), (DONE, 47));
    }

    #[test]
    fn each_of_two_inputs_is_checked() {
        let (words, mut shared) = ([1u16, 2], [3u32, 4, 5, 6]);
        let (start, free) = (shared.as_mut_ptr(), (words.as_ptr(), 2));
        let add = |words: &[u16], numbers: &[u32], output: &mut [u32]| {
            output[0] = u32::from(words[1]) + numbers[1];
            true
        };
        let ask = |first, second| fill_from_two(first, second, (start, 2), add);
        assert_eq!(ask(free, (start.wrapping_add(1).cast_const(), 2)), REFUSED);
        assert_eq!(
            ask((start.cast_const().cast(), 2), (start.wrapping_add(2), 2)),
            REFUSED
        );
        assert_eq!(ask(free, (null(), 2)), REFUSED);
        assert_eq!(
            ask(free, (start.wrapping_add(2).wrapping_byte_add(1), 1)),
            REFUSED
        );
        assert_eq!(ask(free, (start.wrapping_add(2), usize::MAX)), REFUSED);
        assert_eq!(shared, [3, 4, 5, 6]);
        let start = shared.as_mut_ptr();
        let second = (start.wrapping_add(2).cast_const(), 2);
        assert_eq!(fill_from_two(free, second, (start, 2), add), DONE);
        assert_eq!(shared, [8, 0, 5, 6]);
    }

    #[test]
    fn values_of_assets_need_a_whole_input_and_known_limits() {
        let limits = |nodes| LoomAssetLimits {
            input_bytes: 64 << 10,
            nodes,
            depth: 24,
        };
        let request =
            b"\0\0\0\x02LAS1\0\x01\x01\0\0\0\0\x03\0\0\0\0\0\0\0\x01\0\0\0\0\0\0\0\x01\0\0\0\0[]";
        let states = |input, length| {
            [
                loom_asset_values_json(input, length, limits(8192), false, false),
                loom_asset_answer(input, length),
            ]
            .map(|answer| {
                assert_eq!(loom_bridge_free(answer.id), answer.state == DONE);
                answer.state
            })
        };
        assert_eq!(states(request.as_ptr(), request.len()), [REFUSED, DONE]);
        assert_eq!(states(b"[]".as_ptr(), 2), [DONE, REFUSED]);
        let answer = loom_asset_values_json(b"[]".as_ptr(), 2, limits(8191), false, false);
        assert_eq!(answer.state, REFUSED);
        for (input, length) in [
            (null(), 0),
            (null(), 2),
            (without_provenance(1), 0),
            (request.as_ptr(), usize::MAX),
        ] {
            assert_eq!(states(input, length), [REFUSED; 2]);
            assert!(!loom_asset_values_check(input, length, limits(8192)));
        }
        let answer = loom_asset_values_json(b"[]".as_ptr(), 2, limits(8192), false, false);
        let reply = find::<Vec<u8>>(answer.id).unwrap();
        assert!(loom_bridge_free(answer.id));
        let check = |nodes| loom_asset_values_check(reply.as_ptr(), reply.len(), limits(nodes));
        assert!(check(8192));
        assert!(!check(8193));
    }

    #[test]
    fn a_change_keeps_the_numbers_in_the_buffer() {
        let (words, bytes, floats, mut shared) = ([1u16, 2], [3u8, 4], [0.5f32], [5u32, 6, 7]);
        let start = shared.as_mut_ptr();
        let add = |words: &[u16], bytes: &[u8], floats: &[f32], output: &mut [u32]| {
            assert_ne!(bytes[0], 0, "a panic on purpose");
            output[0] += u32::from(words[1]) + u32::from(bytes[1]);
            output[0] = (output[0] as f32 * floats[0]) as u32;
            floats.len() == 1
        };
        let (first, second, third) = (
            (words.as_ptr(), 2),
            (bytes.as_ptr(), 2),
            (floats.as_ptr(), 1),
        );
        let output = (start, 2);
        let overlap = start.cast_const().wrapping_add(1);
        assert_eq!(
            change((overlap.cast(), 2), second, third, output, add),
            REFUSED
        );
        assert_eq!(
            change(first, (overlap.cast(), 2), third, output, add),
            REFUSED
        );
        assert_eq!(
            change(first, second, (overlap.cast(), 1), output, add),
            REFUSED
        );
        assert_eq!(change(first, second, (null(), 1), output, add), REFUSED);
        assert_eq!(change(first, second, third, (null_mut(), 2), add), REFUSED);
        assert_eq!(change(first, ([0].as_ptr(), 1), third, output, add), FAILED);
        assert_eq!(shared, [5, 6, 7]);
        let output = (shared.as_mut_ptr(), 2);
        assert_eq!(change(first, second, third, output, add), DONE);
        assert_eq!(shared, [5, 6, 7]);
        let output = (shared.as_mut_ptr(), 2);
        assert_eq!(
            change(first, second, ([1.0].as_ptr(), 1), output, add),
            DONE
        );
        assert_eq!(shared, [11, 6, 7]);
    }

    #[test]
    fn each_part_of_a_signature_is_checked() {
        let (bytes, free) = ([0x30u8, 0], without_provenance(1));
        let check = |first, second, third| loom_signatures_verify(first, 2, second, 2, third, 2);
        for part in [bytes.as_ptr(), null()] {
            assert!(!check(part, bytes.as_ptr(), bytes.as_ptr()));
            assert!(!check(bytes.as_ptr(), part, bytes.as_ptr()));
            assert!(!check(bytes.as_ptr(), bytes.as_ptr(), part));
        }
        assert!(!loom_signatures_verify(free, 0, free, 0, free, 0));
        for (message, length) in [
            (bytes.as_ptr(), 2),
            (null(), 2),
            (free, 0),
            (free, usize::MAX),
        ] {
            assert_eq!(loom_signatures_record(message, length).state, REFUSED);
        }
    }

    #[test]
    fn a_length_of_0_never_reads_the_pointer() {
        let empty = bytes(|| Some(Vec::new()));
        assert_eq!((empty.length, empty.state), (0, DONE));
        assert!(!loom_bridge_read(empty.id, null_mut(), 0));
        assert!(loom_bridge_read(empty.id, std::ptr::dangling_mut(), 0));
        assert!(loom_bridge_free(empty.id));
    }

    #[test]
    fn short_inputs_reject_null_and_oversized_buffers() {
        assert!(lend_optional(null::<f64>(), 2, |input| input.is_none()));
        assert!(lend_optional(null::<u8>(), 4, |input| input.is_none()));
        assert!(lend_optional(null::<u8>(), 0, |input| input == Some(&[][..])));
        assert!(lend_short(null(), 1, |input| input.is_none()));
        assert!(lend_short(null(), LONGEST_INPUT + 1, |input| input.is_none()));
        let data = [0u8; 1];
        assert!(lend_short(data.as_ptr(), LONGEST_INPUT + 1, |input| input.is_none()));
    }

    #[test]
    fn an_empty_first_input_does_not_hide_an_overlap() {
        let mut result = [7_f32; 4];
        let out = result.as_mut_ptr();
        assert_eq!(
            fill_from_two((no_input(), 0), (out.cast_const(), 1), (out, 4), |_, _, _| true),
            REFUSED
        );
        assert_eq!(result, [7.; 4]);
    }

    #[test]
    fn an_answer_goes_only_into_a_whole_buffer_until_it_is_freed() {
        let answer = bytes(|| Some(vec![0, 0, 0, 0, 2, 0, 0, 0]));
        let mut buffer = [7; 9];
        assert_eq!(answer.length, 8);
        assert!(!loom_bridge_read(answer.id, null_mut(), 8));
        for length in [0, 7, 9, isize::MAX as usize + 1, usize::MAX] {
            assert!(!loom_bridge_read(answer.id, buffer.as_mut_ptr(), length));
        }
        assert_eq!(buffer, [7; 9]);
        assert!(loom_bridge_read(answer.id, buffer.as_mut_ptr(), 8));
        assert_eq!(buffer, [0, 0, 0, 0, 2, 0, 0, 0, 7]);
        assert!(loom_bridge_free(answer.id));
        assert!(!loom_bridge_free(answer.id));
        assert!(!loom_bridge_read(answer.id, buffer.as_mut_ptr(), 8));
    }

    #[test]
    fn a_buffer_that_overlaps_the_answer_is_refused() {
        let answer = bytes(|| Some(vec![1, 2, 3, 4]));
        let kept = find::<Vec<u8>>(answer.id).unwrap();
        let start = kept.as_ptr().cast_mut();
        assert!(!loom_bridge_read(answer.id, start, 4));
        assert!(loom_bridge_free(answer.id));
    }

    #[test]
    fn a_panic_becomes_an_error() {
        struct Fragile;
        impl Drop for Fragile {
            fn drop(&mut self) {
                panic!("a panic on purpose");
            }
        }
        let failed = guard(FAILED_ANSWER, || bytes(|| panic!("a panic on purpose")));
        assert_eq!(failed, FAILED_ANSWER);
        assert_eq!(guard(FAILED, || panic_any(Fragile)), FAILED);
        let fragile = keep(|_| 0, || Some(Fragile));
        assert!(!loom_bridge_free(fragile.id));
        assert!(find::<Fragile>(fragile.id).is_none());
        assert_eq!(bytes(|| Some(vec![1, 2])).state, DONE);
    }

    #[test]
    fn a_panic_leaves_zeros_in_the_output() {
        let mut output = [9u8; 4];
        let failed = pass(
            ([1u32].as_ptr(), 1),
            ([1f32].as_ptr(), 1),
            (no_input(), 0),
            (output.as_mut_ptr(), 4),
            true,
            |_, _, _, _| panic!("a panic on purpose"),
        );
        assert_eq!((failed, output), (FAILED, [0; 4]));
    }
}

#[cfg(test)]
mod page_tests {
    use super::*;

    fn document() -> Vec<u8> {
        let hex = "4c4f4f4d040004000473697a6507236666303030300467726f770001010328000201010003010000030a06000101000001011100030a01000b00031411000502000001030000000700";
        (0..hex.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
            .collect()
    }

    fn list(items: &[Vec<u8>]) -> Vec<u8> {
        let mut bytes = vec![6];
        bytes.extend_from_slice(&(items.len() as u32).to_le_bytes());
        for item in items {
            bytes.extend_from_slice(item);
        }
        bytes
    }

    fn int(n: i64) -> Vec<u8> {
        let mut b = vec![3];
        b.extend_from_slice(&n.to_le_bytes());
        b
    }
    fn packet(events: Vec<u8>, slots: Vec<u8>) -> Vec<u8> {
        let surface = list(&[
            int(100),
            int(80),
            int(0),
            int(1),
            int(1),
            int(0),
            vec![0],
            int(0),
        ]);
        let mut bytes = b"LPI1".to_vec();
        bytes.extend(list(&[surface, list(&[]), events, slots]));
        bytes
    }
    fn read(answer: LoomBridgeAnswer) -> Vec<u8> {
        assert_eq!(answer.state, DONE);
        let mut bytes = vec![0; answer.length];
        assert!(loom_bridge_read(answer.id, bytes.as_mut_ptr(), bytes.len()));
        assert!(loom_bridge_free(answer.id));
        bytes
    }
    fn frame(answer: LoomBridgeAnswer) -> Vec<u8> {
        let bytes = read(answer);
        assert!(bytes.starts_with(b"LPF1"));
        bytes
    }

    fn packed(fields: &[Vec<u8>]) -> Vec<u8> {
        [b"LPI1".to_vec(), list(fields)].concat()
    }

    mod selection;
    mod code_field;
    mod direct_key_entry;
    mod people;
    mod key_entry;
    mod search_field;
    mod search_focus;
    mod seated;
    mod time_picker;

    #[test]
    fn glass_press_answers_include_the_pressed_pane_and_its_frame() {
        let id = crate::page::motion_tests::test_page(r##"state taps = 0
        ZStack {
            if true { Rect().frame(width: 40, height: 30).glass(interactive: true, ancestorPress: true) }
        }.frame(width: 90, height: 60).ripple("#00000000").onTap { taps += 1 }.onLongPress { taps += 10 }"##);
        let send = |event, time| {
            let input = packed(&[b"\x05\x12\0\0\0pointerWithRipples".to_vec(), event, int(170), int(680), int(0), int(time), vec![2], int(3), int(0)]);
            let packet = [b"LPS1".to_vec(), input].concat();
            read(crate::page::step(id, Some(&packet), crate::page::Output::Advance))
        };
        let down = || list(&[int(0), int(170), int(680), int(1)]);
        let up = || list(&[int(1), int(170), int(680), vec![0], vec![1]]);
        let answer = send(down(), 1);
        let pane = &answer[answer.len() - 41..];
        assert_eq!(pane[0], 1);
        for (i, expected) in [190., 665., 40., 30.].into_iter().enumerate() {
            let at = 9 + i * 8;
            assert_eq!(f64::from_le_bytes(pane[at..at + 8].try_into().unwrap()), expected);
        }
        let changed = |reply: Vec<u8>| u32::from_le_bytes(reply[12..16].try_into().unwrap());
        send(list(&[int(7)]), 1);
        assert_eq!(changed(send(up(), 1)), 0);
        send(down(), 2);
        assert_eq!(changed(send(list(&[int(12), int(170), int(680)]), 3)), 1);
        assert_eq!(changed(send(up(), 3)), 0);
        send(down(), 4);
        assert_eq!(changed(send(up(), 4)), 1);
        assert!(crate::free(id));
    }

    #[test]
    fn a_notice_of_the_host_is_read_back_until_its_time_is_over() {
        let doc = document();
        let surface = list(&[int(100), int(80), int(0), int(1), int(1), int(8), vec![0], int(0)]);
        let config = packed(&[surface, list(&[]), list(&[]), list(&[])]);
        let page = loom_page_open(doc.as_ptr(), doc.len(), 2, config.as_ptr(), config.len());
        assert_eq!(page.state, DONE);
        let silent = b"LPA1\0\0\0\0\0".to_vec();
        assert_eq!(read(crate::page::speech(page.id, 1, 1., false)), silent);
        assert!(crate::page::announce(page.id, "Sent").is_some());
        let told = [b"LPA1\x01\0\0\0\xfe\xff\xff\xff\x04\0\0\0Sent\x01".as_slice(), &4f64.to_le_bytes()].concat();
        assert_eq!(read(crate::page::speech(page.id, 2, 2., false)), told);
        assert_eq!(read(crate::page::speech(page.id, 3, 4., false)), silent);
        assert!(loom_bridge_free(page.id));
        assert_ne!(crate::page::speech(page.id, 4, 5., false).state, DONE);
        assert!(!crate::page::announce(page.id, "Late").is_some());
    }

    #[test]
    fn accessibility_rejects_held_rows_after_a_sibling_reorders_or_removes_them() {
        use loom_runtime::session::{Input, packet::page};
        let doc = crate::page::motion_tests::test_document(r#"
            state rows = [1,2]
            state count = 0
            VStack(spacing: 0) {
                for row in rows key row {
                    Text("Same").frame(width: 100, height: 40).accessibilityAction(["Swap", "Hide", "Choose"]) {
                        if action == 0 { rows = [2,1] } else if action == 1 { rows = [1] } else { count += row }
                    }
                }
                Text("private").accessibility(role: "sensitive")
                Spacer()
            }"#);
        let id = crate::page::host::tests::hosted_document(&doc, 1);
        let access_in = |sensitive, height| {
            let mut name = vec![5];
            name.extend_from_slice(&8u32.to_le_bytes());
            name.extend_from_slice(b"accessIn");
            let query = packed(&[name, vec![1 + u8::from(sensitive)], int(0), int(0), int(200), int(height), list(&[])]);
            read(loom_page_observe(id, query.as_ptr(), query.len()))
        };
        let exposes = |sensitive| access_in(sensitive, 100).windows(7).any(|s| s == b"private");
        assert!(exposes(true));
        assert!(!exposes(false));
        let rows = || {
            let data = access_in(false, 54);
            let revision = u64::from_le_bytes(data[..8].try_into().unwrap());
            let items = page(&data[12..], |packet| {
                let Input::List(rows) = packet else { panic!() };
                rows.iter().filter_map(|&row| {
                    let Input::List(fields) = row else { panic!() };
                    let (Input::Int(id), Input::Int(0), Input::Double(height), Input::Text("Same")) =
                        (fields[0], fields[1], fields[10], fields[12]) else { return None };
                    Some((id, height))
                }).collect::<Vec<_>>()
            }).unwrap();
            (revision, items)
        };
        let press = |revision, identity, command| {
            let query = packed(&[int(identity), vec![1], int(command)]);
            loom_page_accessibility_action(id, revision, 0, 15, query.as_ptr(), query.len())
        };
        let (first, original) = rows();
        let [(a, 40.), (b, 14.)] = original[..] else { panic!("{original:?}") };
        assert_ne!(a, b);
        read(press(first, a, 0));
        let stale = press(first, b, 2);
        assert_eq!((stale.state, stale.reason), (REFUSED, 3));
        let (next, swapped) = rows();
        assert_eq!(swapped, [(b, 40.), (a, 14.)]);
        read(press(next, a, 1));
        assert_eq!(press(next, b, 2).reason, 3);
        let (last, remaining) = rows();
        assert_eq!(remaining, [(a, 40.)]);
        read(press(last, a, 2));
        assert_eq!(crate::with_page_snapshot(id, |s| s.session.state()[1]), Some(loom_runtime::model::Value::Int(1)));
        assert!(loom_bridge_free(id));
    }

    #[test]
    fn native_pointer_key_and_accessibility_share_the_live_page() {
        let doc = [
            76, 79, 79, 77, 4, 0, 4, 0, 4, 116, 97, 112, 115, 8, 80, 114, 101, 115, 115, 32, 109,
            101, 3, 104, 105, 116, 0, 1, 1, 3, 0, 0, 1, 3, 1, 0, 0, 3, 2, 6, 0, 1, 1, 0, 0, 0, 1,
            17, 0, 5, 10, 0, 3, 160, 1, 11, 0, 3, 140, 1, 35, 3, 0, 49, 0, 5, 2, 48, 0, 5, 3, 0, 0,
            0, 0, 7, 0,
        ];
        let surface = list(&[
            int(350),
            int(660),
            int(0),
            int(1),
            int(1),
            int(8),
            int(4),
            int(0),
        ]);
        let cfg = packed(&[surface.clone(), list(&[]), list(&[]), list(&[])]);
        let page = loom_page_open(doc.as_ptr(), doc.len(), 2, cfg.as_ptr(), cfg.len());
        assert_eq!(page.state, DONE);
        let ax = read(loom_page_accessibility(page.id));
        assert_eq!(&ax[..4], b"LPX1");
        assert_eq!(&ax[20..24], &1u32.to_le_bytes());
        assert!(ax.windows(8).any(|s| s == b"Press me"));
        let send = |events: &[Vec<u8>]| {
            let cfg = packed(&[
                surface.clone(),
                list(&[]),
                list(&[int(40), int(35), int(0)]),
                list(events),
            ]);
            loom_page_input(page.id, cfg.as_ptr(), cfg.len())
        };
        let count = || crate::with_page_snapshot(page.id, |s| s.session.state()[0]).unwrap();
        let event = |entries: &[i64]| list(&entries.iter().copied().map(int).collect::<Vec<_>>());
        assert_eq!(
            send(&[event(&[0, 40, 35, 1]), event(&[200])]).state,
            REFUSED
        );
        let down = event(&[0, 40, 35, 1]);
        let up = list(&[int(1), int(40), int(35), vec![0], vec![1]]);
        let hover = list(&[int(2), int(40), int(35), vec![0], vec![1]]);
        assert!(read(send(&[hover, down, up])).starts_with(b"LPU1"));
        assert_eq!(count(), loom_runtime::model::Value::Int(1));
        let mut key = vec![5, 6, 0, 0, 0];
        key.extend(b"return");
        read(send(&[list(&[int(5), vec![2]]), list(&[int(4), key])]));
        assert_eq!(count(), loom_runtime::model::Value::Int(2));
        read(send(&[list(&[
            int(3),
            int(40),
            int(35),
            int(0),
            int(-1),
            int(4),
            int(0),
            vec![2],
            int(0),
            vec![1],
        ])]));
        let coords = packed(&[int(40), int(35), int(40), int(35)]);
        let revision = crate::with_page_snapshot(page.id, |s| s.revision).unwrap();
        let activate =
            |rev| loom_page_accessibility_action(page.id, rev, 0, 0, coords.as_ptr(), coords.len());
        let stale = activate(revision - 1);
        assert_eq!(stale.state, REFUSED);
        assert_eq!(stale.reason, 3);
        assert_eq!(count(), loom_runtime::model::Value::Int(2));
        assert!(read(activate(revision)).starts_with(b"LPF1"));
        assert_eq!(count(), loom_runtime::model::Value::Int(3));
        assert!(loom_bridge_free(page.id));
        assert_eq!(loom_page_accessibility(page.id).state, REFUSED);
    }

    #[test]
    fn a_sign_is_drawn_by_the_next_step_and_a_wrong_one_is_refused() {
        use loom_runtime::display::{Effect, Step};
        let hex = include_str!("../../runtime/tests/fixtures/press-answers.txt").trim();
        let doc: Vec<_> = (0..hex.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
            .collect();
        let packed = |fields: &[Vec<u8>]| [b"LPI1".to_vec(), list(fields)].concat();
        let surface = list(&[100, 280, 0, 1, 1, 8, 4, 0].map(int));
        let cfg = packed(&[surface, list(&[]), list(&[]), list(&[])]);
        let page = loom_page_open(doc.as_ptr(), doc.len(), 2, cfg.as_ptr(), cfg.len());
        assert_eq!(page.state, DONE);
        let text = |s: &str| [&[5], &(s.len() as u32).to_le_bytes()[..], s.as_bytes()].concat();
        let ask = |signs: &[Vec<u8>]| {
            let time = [&[4][..], &0.5f64.to_le_bytes()].concat();
            let data = packed(&[time, list(signs)]);
            let answer = loom_page_advance(page.id, data.as_ptr(), data.len());
            assert_eq!((answer.id, answer.length), (0, 0));
            answer.state
        };
        let shown = || {
            let motion = loom_page_motion(page.id);
            let mut bytes = vec![0; motion.length];
            assert!(loom_bridge_read(motion.id, bytes.as_mut_ptr(), bytes.len()));
            assert!(loom_bridge_free(motion.id));
            let faded = crate::with_page_snapshot(page.id, |s| {
                let commands = &s.display.drawing().unwrap().commands;
                commands.iter().filter(|c| matches!(c.step, Step::Group { effect: Effect::Opacity(_), .. })).count()
            });
            let due = f64::from_le_bytes(bytes[1..9].try_into().unwrap());
            (bytes[0] == 1, due.is_finite(), faded.unwrap())
        };
        let advance = |time: f64| {
            let idle = [&b"LPI0"[..], &time.to_le_bytes()].concat();
            assert_eq!(loom_page_advance(page.id, idle.as_ptr(), idle.len()).state, DONE);
        };
        let gone = || text("gone");
        for wrong in [
            vec![],
            vec![list(&[int(0), gone(), text("now")])],
            vec![list(&[int(1), gone(), int(1)])],
            vec![list(&[int(2), int(1), int(1)])],
            vec![list(&[int(3), gone()]), list(&[int(4), gone()])],
            vec![list(&[int(3), gone()]); 33],
        ] {
            assert_eq!(ask(&wrong), REFUSED);
        }
        assert_eq!(shown(), (false, false, 0));
        let signs = [
            list(&[int(0), gone(), int(0)]),
            list(&[int(1), text("nobody"), vec![2]]),
            list(&[int(2), gone(), int(0)]),
            list(&[int(3), gone()]),
        ];
        assert_eq!(ask(&signs), DONE);
        assert_eq!(shown(), (false, true, 1));
        advance(0.5);
        assert_eq!(shown(), (false, true, 1));
        advance(1.);
        assert_eq!(shown(), (false, false, 0));
        assert!(loom_bridge_free(page.id));
        assert_eq!(ask(&signs), REFUSED);
    }

    #[test]
    fn named_actions_are_told_and_performed_by_their_place() {
        let hex = include_str!("../../runtime/tests/fixtures/named-actions.txt").trim();
        let doc: Vec<_> = (0..hex.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
            .collect();
        let packed = |fields: &[Vec<u8>]| [b"LPI1".to_vec(), list(fields)].concat();
        let read = |answer: LoomBridgeAnswer| {
            assert_eq!(answer.state, DONE);
            let mut bytes = vec![0; answer.length];
            assert!(loom_bridge_read(answer.id, bytes.as_mut_ptr(), bytes.len()));
            assert!(loom_bridge_free(answer.id));
            bytes
        };
        let surface = list(&[350, 660, 0, 1, 1, 8, 4, 0].map(int));
        let cfg = packed(&[surface, list(&[]), list(&[]), list(&[])]);
        let page = loom_page_open(doc.as_ptr(), doc.len(), 2, cfg.as_ptr(), cfg.len());
        assert_eq!(page.state, DONE);
        let tree = read(loom_page_accessibility(page.id));
        let told = |actions: &[(u32, &str)]| {
            let mut bytes = (actions.len() as u32).to_le_bytes().to_vec();
            for (index, name) in actions {
                bytes.push(3);
                bytes.extend(index.to_le_bytes());
                bytes.extend((name.len() as u32).to_le_bytes());
                bytes.extend(name.as_bytes());
            }
            tree.windows(bytes.len()).any(|part| part == bytes)
        };
        assert!(told(&[(1, "Ann")]) && told(&[(0, "Reset")]) && told(&[(1, "Second")]));
        assert!(told(&[(0, "Call"), (1, "Write")]) && !told(&[(0, ""), (1, "Ann")]));
        let perform = |action, fields: &[Vec<u8>]| {
            let data = packed(fields);
            let revision = crate::with_page_snapshot(page.id, |s| s.revision).unwrap();
            loom_page_accessibility_action(page.id, revision, 0, action, data.as_ptr(), data.len())
        };
        let chosen = || {
            crate::with_page_snapshot(page.id, |s| s.session.values().text(s.session.state()[0]))
                .unwrap()
                .unwrap()
        };
        for (action, fields) in [
            (3, vec![int(0)]),
            (3, vec![int(2)]),
            (3, vec![int(-1)]),
            (3, vec![int(1); 4]),
            (3, vec![]),
            (0, vec![int(1)]),
            (4, vec![int(1)]),
            (5, vec![int(0)]),
            (5, vec![int(2)]),
            (6, vec![int(0)]),
        ] {
            assert_eq!(perform(action, &fields).state, REFUSED);
        }
        assert_eq!(chosen(), "");
        assert!(read(perform(3, &[int(1)])).starts_with(b"LPF1"));
        assert_eq!(chosen(), "card 1");
        assert!(loom_bridge_free(page.id));
    }

    #[test]
    fn moves_swipes_and_names_are_told_in_their_order_and_performed() {
        let hex = include_str!("../../runtime/tests/fixtures/row-actions.txt").trim();
        let doc: Vec<_> = (0..hex.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
            .collect();
        let packed = |fields: &[Vec<u8>]| [b"LPI1".to_vec(), list(fields)].concat();
        let read = |answer: LoomBridgeAnswer| {
            assert_eq!(answer.state, DONE);
            let mut bytes = vec![0; answer.length];
            assert!(loom_bridge_read(answer.id, bytes.as_mut_ptr(), bytes.len()));
            assert!(loom_bridge_free(answer.id));
            bytes
        };
        let surface = list(&[350, 660, 0, 1, 1, 8, 4, 0].map(int));
        let cfg = packed(&[surface, list(&[]), list(&[]), list(&[])]);
        let page = loom_page_open(doc.as_ptr(), doc.len(), 2, cfg.as_ptr(), cfg.len());
        assert_eq!(page.state, DONE);
        let tree = read(loom_page_accessibility(page.id));
        let mut told = 4u32.to_le_bytes().to_vec();
        for (action, index, name) in [(5, 1u32, "Move Down"), (4, 0, "Pin"), (4, 2, "Delete"), (3, 1, "Open")] {
            told.push(action);
            told.extend(index.to_le_bytes());
            told.extend((name.len() as u32).to_le_bytes());
            told.extend(name.as_bytes());
        }
        assert!(tree.windows(told.len()).any(|part| part == told));
        let perform = |action, index| {
            let data = packed(&[int(index)]);
            let revision = crate::with_page_snapshot(page.id, |s| s.revision).unwrap();
            loom_page_accessibility_action(page.id, revision, 0, action, data.as_ptr(), data.len())
        };
        for (action, index) in [(3, 0), (4, 1), (4, 3), (5, 0)] {
            assert_eq!(perform(action, index).state, REFUSED);
        }
        for (action, index, log) in [(3, 1, "named 1"), (4, 2, "delete"), (5, 1, "0 1")] {
            assert!(read(perform(action, index)).starts_with(b"LPF1"));
            let shown = crate::with_page_snapshot(page.id, |s| s.session.values().text(s.session.state()[0]));
            assert_eq!(shown.unwrap().unwrap(), log);
        }
        assert!(loom_bridge_free(page.id));
    }

    #[test]
    fn the_links_of_a_text_are_told_and_opened() {
        let hex = include_str!("../../runtime/tests/fixtures/text-links.txt").trim();
        let doc: Vec<_> = (0..hex.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
            .collect();
        let packed = |fields: &[Vec<u8>]| [b"LPI1".to_vec(), list(fields)].concat();
        let read = |answer: LoomBridgeAnswer| {
            assert_eq!(answer.state, DONE);
            let mut bytes = vec![0; answer.length];
            assert!(loom_bridge_read(answer.id, bytes.as_mut_ptr(), bytes.len()));
            assert!(loom_bridge_free(answer.id));
            bytes
        };
        let surface = list(&[350, 660, 0, 1, 1, 8, 4, 0].map(int));
        let text = |words: &str| [&[5][..], &(words.len() as u32).to_le_bytes(), words.as_bytes()].concat();
        let texts = [(1, "See [the **rules**](rules) or [help](help)"), (2, "[Site](site)")];
        let measured = [350, 90].map(|width| {
            texts.map(|(instance, words)| {
                list(&[int(0), int(instance), text(words), int(0), int(width), int(90), int(16), vec![2]])
            })
        });
        let cfg = packed(&[surface, list(&measured.concat()), list(&[]), list(&[])]);
        let page = loom_page_open(doc.as_ptr(), doc.len(), 2, cfg.as_ptr(), cfg.len());
        assert_eq!(page.state, DONE);
        let tree = read(loom_page_accessibility(page.id));
        let told = |links: &[(u32, &str, &str)], is_answered: u8| {
            let mut bytes = (links.len() as u32).to_le_bytes().to_vec();
            for (start, text, target) in links {
                bytes.extend(start.to_le_bytes());
                bytes.extend((text.len() as u32).to_le_bytes());
                for part in [text, target] {
                    bytes.extend((part.len() as u32).to_le_bytes());
                    bytes.extend(part.as_bytes());
                }
                bytes.push(is_answered);
            }
            tree.windows(bytes.len()).any(|part| part == bytes)
        };
        assert!(told(&[(4, "the rules", "rules"), (17, "help", "help")], 1));
        assert!(told(&[(0, "Site", "site")], 0));
        let perform = |row, action, fields: &[Vec<u8>]| {
            let data = packed(fields);
            let revision = crate::with_page_snapshot(page.id, |s| s.revision).unwrap();
            loom_page_accessibility_action(page.id, revision, row, action, data.as_ptr(), data.len())
        };
        let at = [0; 4].map(int);
        for (row, action, fields) in [(0, 6, &[int(2)][..]), (1, 6, &[int(0)]), (1, 0, &at), (0, 6, &at)] {
            assert_eq!(perform(row, action, fields).state, REFUSED);
        }
        for (index, target) in [(1, "help"), (0, "rules")] {
            assert!(read(perform(0, 6, &[int(index)])).starts_with(b"LPF1"));
            let shown = crate::with_page_snapshot(page.id, |s| s.session.values().text(s.session.state()[0]));
            assert_eq!(shown.unwrap().unwrap(), target);
        }
        assert!(loom_bridge_free(page.id));
    }

    #[test]
    fn the_segments_of_a_row_are_told_and_selected() {
        let hex = "4c4f4f4d0400040003746162014101420001010300000000011a000341000602050205032502000a00039003000000000700";
        let doc: Vec<_> = (0..hex.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
            .collect();
        let packed = |fields: &[Vec<u8>]| [b"LPI1".to_vec(), list(fields)].concat();
        let read = |answer: LoomBridgeAnswer| {
            assert_eq!(answer.state, DONE);
            let mut bytes = vec![0; answer.length];
            assert!(loom_bridge_read(answer.id, bytes.as_mut_ptr(), bytes.len()));
            assert!(loom_bridge_free(answer.id));
            bytes
        };
        let surface = list(&[350, 660, 0, 1, 1, 8, 4, 0].map(int));
        let cfg = packed(&[surface, list(&[]), list(&[]), list(&[])]);
        let page = loom_page_open(doc.as_ptr(), doc.len(), 2, cfg.as_ptr(), cfg.len());
        assert_eq!(page.state, DONE);
        let tells = |selected: usize| {
            let mut told = (1u32 << 5 | 1 << 12).to_le_bytes().to_vec();
            told.extend(2u32.to_le_bytes());
            for (index, title) in [b'A', b'B'].into_iter().enumerate() {
                told.extend(1u32.to_le_bytes());
                told.extend([title, u8::from(index == selected), 0]);
            }
            assert!(read(loom_page_accessibility(page.id)).ends_with(&told));
        };
        let select = |index| {
            let data = packed(&[int(index)]);
            let revision = crate::with_page_snapshot(page.id, |s| s.revision).unwrap();
            loom_page_accessibility_action(page.id, revision, 0, 7, data.as_ptr(), data.len())
        };
        tells(0);
        assert_eq!(select(2).state, REFUSED);
        assert!(read(select(1)).starts_with(b"LPF1"));
        tells(1);
        assert!(loom_bridge_free(page.id));
    }

    #[test]
    fn host_palette_reaches_the_open_page_and_refreshes_in_place() {
        let doc = document();
        let palette = |red| {
            let mut record = vec![7, 1, 0, 0, 0, 7, 0, 0, 0];
            record.extend(b"surface");
            record.extend(list(&[int(red), int(0), int(1), int(1)]));
            let mut bytes = packet(list(&[]), list(&[]));
            bytes[5..9].copy_from_slice(&5u32.to_le_bytes());
            bytes.extend(record);
            bytes
        };
        let open = palette(0);
        let page = loom_page_open(doc.as_ptr(), doc.len(), 2, open.as_ptr(), open.len());
        assert_eq!(page.state, DONE);
        let colors = || {
            crate::with_page_snapshot(page.id, |s| {
                (
                    s.resources,
                    s.layout.theme.token("surface"),
                    s.layout.theme.token("background"),
                )
            })
            .unwrap()
        };
        let (revision, first, background) = colors();
        assert_eq!(first, [0., 0., 1., 1.]);
        assert_eq!(background, [1.; 4]);
        let invalid = palette(2);
        assert_eq!(
            crate::page::refresh_environment(page.id, Some(&invalid)).state,
            REFUSED
        );
        assert_eq!(colors().0, revision);
        let refresh = palette(1);
        frame(crate::page::refresh_environment(page.id, Some(&refresh)));
        assert_eq!(colors(), (revision + 1, [1., 0., 1., 1.], background));
        assert!(loom_bridge_free(page.id));
    }

    #[test]
    fn opening_source_answers_follow_arguments_and_notify_the_document() {
        let doc = [
            76, 79, 79, 77, 4, 0, 6, 0, 6, 112, 101, 114, 105, 111, 100, 5, 116, 105, 99, 107, 115,
            4, 115, 101, 101, 110, 8, 116, 105, 109, 101, 46, 110, 111, 119, 6, 99, 104, 97, 110,
            103, 101, 0, 3, 1, 3, 2, 2, 3, 0, 3, 3, 0, 1, 4, 3, 1, 1, 0, 3, 2, 0, 0, 5, 2, 6, 5, 1,
            1, 1, 1, 1, 7, 1, 1, 0, 2, 2, 0, 1, 17, 0, 2, 10, 0, 3, 60, 11, 0, 3, 60, 0, 0, 1, 5,
            1, 0, 1, 1, 0, 1, 0, 7, 0,
        ];
        let name = |s: &str| {
            let mut bytes = vec![5];
            bytes.extend((s.len() as u32).to_le_bytes());
            bytes.extend(s.as_bytes());
            bytes
        };
        let binding = list(&[name("time.now"), int(2), int(0), int(0), int(1)]);
        let answer = |period, value| {
            list(&[
                name("source"),
                name("time.now"),
                list(&[int(period)]),
                int(value),
            ])
        };
        let cfg = packet(list(&[binding]), list(&[answer(2, 32), answer(1, 19)]));
        let page = loom_page_open(doc.as_ptr(), doc.len(), 2, cfg.as_ptr(), cfg.len());
        assert_eq!(page.state, DONE);
        let state = || crate::with_page_snapshot(page.id, |s| s.session.state().to_vec()).unwrap();
        let turn = |event| {
            let batch = packet(list(&[event]), list(&[]));
            frame(crate::page::step(page.id, Some(&batch), crate::page::Output::Display));
        };
        use loom_runtime::model::Value::Int;
        assert_eq!(state(), [Int(1), Int(19), Int(19)]);
        turn(list(&[int(0), int(0), int(2)]));
        assert_eq!(state(), [Int(2), Int(19), Int(19)]);
        turn(list(&[int(4), int(1), int(2), int(42)]));
        assert_eq!(state(), [Int(2), Int(42), Int(42)]);
        assert!(loom_bridge_free(page.id));
    }

    #[test]
    fn list_deltas_and_source_handlers_cross_the_same_page_turn() {
        let doc = [
            76, 79, 79, 77, 6, 0, 6, 0, 4, 114, 111, 119, 115, 4, 114, 101, 115, 116, 4, 116, 105,
            99, 107, 8, 116, 105, 109, 101, 46, 110, 111, 119, 8, 114, 101, 99, 101, 105, 118, 101,
            100, 1, 1, 2, 0, 2, 1, 8, 0, 6, 0, 3, 3, 0, 1, 4, 1, 1, 2, 0, 1, 1, 4, 5, 1, 0, 1, 17,
            0, 2, 10, 0, 3, 60, 11, 0, 3, 60, 0, 0, 1, 5, 1, 0, 1, 1, 0, 0, 7, 0, 0,
        ];
        let string = |s: &str| {
            let mut v = vec![5];
            v.extend((s.len() as u32).to_le_bytes());
            v.extend(s.as_bytes());
            v
        };
        let binding = list(&[string("time.now"), int(2), int(0), int(0), int(2)]);
        let cfg = packet(list(&[binding]), list(&[]));
        let page = loom_page_open(doc.as_ptr(), doc.len(), 2, cfg.as_ptr(), cfg.len());
        let generation = crate::with_page_snapshot(page.id, |s| match s.session.effects()[0] {
            loom_runtime::host::Effect::Subscribe { generation, .. } => generation as i64,
            _ => panic!("expected subscription"),
        })
        .unwrap();
        let delta = |ops: &[Vec<u8>]| list(&[int(7), int(0), string("rest"), vec![0], list(ops)]);
        let handler = |n| list(&[int(8), int(1), int(n), string("received"), list(&[int(42)])]);
        let send = |events: &[Vec<u8>]| {
            let commands = packet(list(events), list(&[]));
            crate::page::step(page.id, Some(&commands), crate::page::Output::Display)
        };
        let insert = list(&[int(0), int(0), string("row")]);
        let invalid = list(&[int(2), string("row"), int(0), vec![0]]);
        assert_eq!(send(&[delta(&[insert.clone(), invalid])]).state, REFUSED);
        let result = frame(send(&[delta(&[insert]), handler(generation)]));
        assert!(result.windows(8).any(|s| s == b"received"));
        let state = crate::with_page_snapshot(page.id, |s| {
            let values = s.session.values();
            let loom_runtime::model::Value::Record(id) = s.session.state()[0] else {
                panic!()
            };
            let (_, fields) = values.record(id).unwrap();
            let loom_runtime::model::Value::List(rows) = fields[0] else {
                panic!()
            };
            values
                .list(rows)
                .unwrap()
                .iter()
                .map(|&v| values.text(v).unwrap())
                .collect::<Vec<_>>()
        })
        .unwrap();
        assert_eq!(state, ["row"]);
        let stale = send(&[handler(generation + 1)]);
        assert_eq!((stale.id, stale.state), (0, DONE));
        let packet = [b"LPS1".to_vec(), packed(&[string("send"), int(1), handler(generation + 1)])].concat();
        let stale = crate::page::step(page.id, Some(&packet), crate::page::Output::Advance);
        assert_eq!((stale.id, stale.state, stale.reason), (0, REFUSED, 3));
        assert!(loom_bridge_free(page.id));
    }

    #[test]
    fn a_host_turn_returns_only_scheduling_and_effects_and_reuses_an_idle_frame() {
        let doc = [
            76, 79, 79, 77, 4, 0, 4, 0, 5, 99, 111, 117, 110, 116, 12, 115, 99, 114, 101, 101, 110,
            82, 101, 115, 117, 108, 116, 4, 115, 105, 122, 101, 0, 1, 1, 3, 40, 0, 2, 1, 1, 0, 1,
            2, 0, 1, 2, 0, 0, 1, 4, 2, 1, 0, 1, 17, 0, 2, 10, 1, 0, 11, 0, 3, 40, 0, 0, 1, 3, 1, 0,
            0, 7, 0,
        ];
        let cfg = packet(list(&[]), list(&[]));
        let page = loom_page_open(doc.as_ptr(), doc.len(), 2, cfg.as_ptr(), cfg.len());
        let read = |answer: LoomBridgeAnswer| {
            assert_eq!(answer.state, DONE);
            let mut bytes = vec![0; answer.length];
            assert!(loom_bridge_read(answer.id, bytes.as_mut_ptr(), bytes.len()));
            assert!(loom_bridge_free(answer.id));
            bytes
        };
        let initial = read(crate::page::step(page.id, Some(&[]), crate::page::Output::Host));
        assert!(initial.starts_with(b"LPH1"));
        assert_eq!(&initial[28..], &[0; 6]);
        let mut handler = vec![5, 4, 0, 0, 0];
        handler.extend(b"size");
        let turn = packet(
            list(&[list(&[int(1), handler, list(&[int(52)])])]),
            list(&[]),
        );
        let next = read(crate::page::step(page.id, Some(&turn), crate::page::Output::Host));
        let mut effects = vec![1, 0, 0, 0, 3, 12, 0, 0, 0];
        effects.extend(b"screenResult");
        effects.extend(1u32.to_le_bytes());
        effects.extend(int(52));
        assert_eq!(&next[30..], effects);
        let display = frame(crate::page::frame(page.id));
        assert_eq!(&display[4..30], &next[4..30]);
        let mut idle = b"LPI0".to_vec();
        idle.extend(0f64.to_le_bytes());
        let idle = crate::page::step(page.id, Some(&idle), crate::page::Output::Host);
        assert_eq!((idle.id, idle.length, idle.state), (0, 0, DONE));
        assert!(loom_bridge_free(page.id));
    }

    #[test]
    fn a_host_action_changes_the_live_session_before_the_next_display() {
        let doc = document();
        let cfg = packet(list(&[]), list(&[list(&[int(0), int(40)])]));
        let page = loom_page_open(doc.as_ptr(), doc.len(), 2, cfg.as_ptr(), cfg.len());
        let transact = |args: &[Vec<u8>]| {
            let mut data = b"LPS1LPI1".to_vec();
            data.extend(list(args));
            let result = loom_page_advance(page.id, data.as_ptr(), data.len());
            assert_eq!(result.state, DONE);
            let mut bytes = vec![0; result.length];
            assert!(loom_bridge_read(result.id, bytes.as_mut_ptr(), bytes.len()));
            assert!(loom_bridge_free(result.id));
            bytes
        };
        let label = |word: &[u8; 4]| [b"\x05\x04\0\0\0".as_slice(), word].concat();
        let read = || transact(&[label(b"read"), int(0)]);
        let send = |event| transact(&[label(b"send"), int(1), event]);
        let revision = || crate::with_page_snapshot(page.id, |s| s.revision).unwrap();
        let first = revision();
        assert_eq!(read(), int(40));
        let changed = send(list(&[int(9), int(0), list(&[])]));
        assert_eq!(&changed[12..], &[1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        let next = read();
        assert_ne!(next, int(40));
        assert_eq!(revision(), first);
        let unchanged = send(list(&[int(0), int(0), next.clone()]));
        assert_eq!(&unchanged[12..], &[0; 8]);
        let empty = packet(list(&[]), list(&[]));
        frame(crate::page::step(page.id, Some(&empty), crate::page::Output::Display));
        assert_ne!(revision(), first);
        assert_eq!(next, read());
        assert!(loom_bridge_free(page.id));
    }

    #[test]
    fn page_replies_separate_a_miss_busy_stale_malformed_and_empty() {
        let doc = document();
        let cfg = packet(list(&[]), list(&[]));
        let page = loom_page_open(doc.as_ptr(), doc.len(), 2, cfg.as_ptr(), cfg.len());
        let ask = |p: &[u8]| loom_page_observe(page.id, p.as_ptr(), p.len());
        let refused = |answer: LoomBridgeAnswer, reason| {
            assert_eq!((answer.state, answer.reason, answer.id, answer.length), (REFUSED, reason, 0, 0));
        };
        let empty = packed(&[b"\x05\x0a\0\0\0glideOwner".to_vec()]);
        let scope = packed(&[b"\x05\x05\0\0\0scope".to_vec()]);
        let original = read(ask(&scope));
        let step = |data: &[u8]| crate::page::step(page.id, Some(&data), crate::page::Output::Display);
        crate::with_page_snapshot(page.id, |_| {
            refused(ask(&empty), 2);
            refused(step(&cfg), 2);
        }).unwrap();
        let mut edit = packet(list(&[list(&[int(0), int(0), int(91)])]), list(&[]));
        edit.push(0);
        refused(step(&edit), 5);
        refused(step(&[b"LPI0".as_slice(), &f64::NAN.to_le_bytes()].concat()), 5);
        assert_eq!(read(ask(&scope)), original);
        assert!(read(ask(&empty)).is_empty());
        refused(ask(&packed(&[b"\x05\x05\0\0\0frame".to_vec(), b"\x05\x04\0\0\0gone".to_vec()])), 1);
        assert!(loom_bridge_free(page.id));
        refused(ask(&scope), 3);
        refused(step(&cfg), 3);
    }

    #[test]
    fn pages_share_a_language_table_and_can_switch_independently() {
        let doc = [
            76, 79, 79, 77, 4, 0, 3, 0, 4, 110, 97, 109, 101, 5, 84, 105, 116, 108, 101, 0, 1, 1,
            5, 2, 0, 1, 2, 1, 0, 9, 13, 1, 0, 1, 17, 0, 1, 48, 1, 0, 0, 0, 0, 0, 7, 0,
        ];
        let table = |translation: &str| {
            let mut bytes = b"LPI1".to_vec();
            bytes.extend_from_slice(&[7, 1, 0, 0, 0, 5, 0, 0, 0]);
            bytes.extend_from_slice(b"Title");
            bytes.push(5);
            bytes.extend_from_slice(&(translation.len() as u32).to_le_bytes());
            bytes.extend_from_slice(translation.as_bytes());
            let answer = crate::page::translations(Some(&bytes));
            assert_eq!(answer.state, DONE);
            answer.id
        };
        let table_id = table("Chats");
        let mut cfg = packet(list(&[]), list(&[]));
        cfg[5..9].copy_from_slice(&7u32.to_le_bytes());
        cfg.extend(list(&[]));
        cfg.extend(list(&[]));
        cfg.extend(int(table_id as i64));
        let open = || loom_page_open(doc.as_ptr(), doc.len(), 2, cfg.as_ptr(), cfg.len());
        let first = open();
        let second = open();
        assert_eq!((first.state, second.state), (DONE, DONE));
        assert!(loom_bridge_free(table_id));
        assert_eq!(open().state, REFUSED);
        let in_language = |id, expected: &[u8]| {
            frame(crate::page::frame(id))
                .windows(expected.len())
                .any(|w| w == expected)
        };
        assert!(in_language(first.id, b"Chats"));
        let other = table("Discussions");
        let mut refresh = packet(list(&[]), list(&[]));
        refresh[5..9].copy_from_slice(&5u32.to_le_bytes());
        refresh.extend(int(other as i64));
        let updated = frame(crate::page::refresh_environment(first.id, Some(&refresh)));
        assert!(updated.windows(11).any(|w| w == b"Discussions"));
        assert!(loom_bridge_free(other));
        assert!(in_language(second.id, b"Chats"));
        assert!(loom_bridge_free(first.id) && loom_bridge_free(second.id));
    }

    #[test]
    fn native_number_fields_survive_open_and_can_be_supplied_with_a_state_change() {
        let doc = [
            0x4c, 0x4f, 0x4f, 0x4d, 7, 0, 2, 0, 1, 0x6e, 0, 0, 1, 1, 3, 0x8e, 0xda, 0x96, 1, 0, 1,
            2, 1, 0, 9, 55, 1, 0, 1, 17, 0, 1, 48, 1, 0, 0, 0, 0, 0, 7, 0, 0,
        ];
        let format_row = |n, value: &str| {
            let mut text = vec![5];
            text.extend_from_slice(&(value.len() as u32).to_le_bytes());
            text.extend_from_slice(value.as_bytes());
            list(&[int(55), list(&[int(n)]), list(&[text])])
        };
        let extended = |events, formats| {
            let mut bytes = packet(events, list(&[]));
            bytes[5..9].copy_from_slice(&6u32.to_le_bytes());
            bytes.extend(list(&[]));
            bytes.extend(formats);
            bytes
        };
        let cfg = extended(list(&[]), list(&[]));
        let req = crate::page::requirements(Some(&doc), 2, Some(&cfg));
        assert_eq!(req.state, DONE);
        let mut query = vec![0; req.length];
        assert!(loom_bridge_read(req.id, query.as_mut_ptr(), query.len()));
        assert!(loom_bridge_free(req.id));
        let mut expected = b"LPB1\x01\0\0\0\x37\x01\0\0\0".to_vec();
        expected.extend(int(1234567));
        assert_eq!(query, expected);
        let cfg = extended(list(&[]), list(&[format_row(1234567, "1,234,567")]));
        let page = loom_page_open(doc.as_ptr(), doc.len(), 2, cfg.as_ptr(), cfg.len());
        assert_eq!(page.state, DONE);
        drop(cfg);
        let initial = frame(crate::page::frame(page.id));
        assert!(initial.windows(9).any(|v| v == b"1,234,567"));
        let set = list(&[list(&[int(0), int(0), int(7654321)])]);
        let row = format_row(7654321, "7,654,321");
        let invalid = extended(set.clone(), list(&[row.clone(), row.clone()]));
        let rejected = crate::page::step(page.id, Some(&invalid), crate::page::Output::Display);
        assert_eq!(rejected.state, REFUSED);
        assert_eq!(initial, frame(crate::page::frame(page.id)));
        let update = extended(set, list(&[row]));
        let changed = frame(crate::page::step(page.id, Some(&update), crate::page::Output::Display));
        assert!(changed.windows(9).any(|v| v == b"7,654,321"));
        let refreshed = packet(list(&[]), list(&[format_row(7654321, "7.654.321")]));
        let refreshed = frame(crate::page::refresh_environment(page.id, Some(&refreshed)));
        assert!(refreshed.windows(9).any(|v| v == b"7.654.321"));
        assert!(!refreshed.windows(9).any(|v| v == b"7,654,321"));
        assert!(loom_bridge_free(page.id));
    }

    #[test]
    fn a_preparation_batch_can_supply_a_native_library_reply() {
        let hex = "4c4f4f4d09000600086d656173757265640c746578742e6d65617375726501330473697a6507236666303030300000010100010202080005030003160c01040d000200030004000302060d040005030003160c01040d00020101000001011100040a01000b000318110005050b070000000000070000";
        let doc: Vec<_> = (0..hex.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
            .collect();
        let surface = list(&[
            int(90),
            int(60),
            int(0),
            int(1),
            int(1),
            int(0),
            vec![0],
            int(0),
        ]);
        let base = [surface, list(&[]), list(&[]), list(&[])];
        let packed = |fields: &[Vec<u8>]| {
            let mut data = b"LPI1".to_vec();
            data.extend(list(fields));
            data
        };
        let answer = |cfg: &[u8]| {
            let answer =
                crate::page::requirements(Some(&doc), 2, Some(&cfg));
            assert_eq!(answer.state, DONE);
            let mut bytes = vec![0; answer.length];
            assert!(loom_bridge_read(answer.id, bytes.as_mut_ptr(), bytes.len()));
            assert!(loom_bridge_free(answer.id));
            bytes
        };
        let request = answer(&packed(&base));
        assert_eq!(&request[..8], b"LPQ1\x01\x00\x00\x00");
        let mut fields = base.to_vec();
        let mut name = vec![5];
        name.extend(&request[8..24]);
        let mut args = vec![6];
        args.extend(&request[24..]);
        fields.push(list(&[list(&[
            name,
            args,
            list(&[int(12), int(15), int(1)]),
        ])]));
        let cfg = packed(&fields);
        assert_eq!(answer(&cfg), b"LPM1\0\0\0\0");
        let page = loom_page_open(doc.as_ptr(), doc.len(), 2, cfg.as_ptr(), cfg.len());
        assert_eq!(page.state, DONE);
        drop(cfg);
        assert!(
            crate::with_page_snapshot(page.id, |s| {
                assert!(matches!(
                    s.session.state()[0],
                    loom_runtime::model::Value::List(_)
                ));
                assert_eq!(crate::page::frame(page.id).state, REFUSED);
                assert!(crate::with_page_snapshot(page.id, |_| ()).is_none());
            })
            .is_some()
        );
        assert!(loom_bridge_free(page.id));
        assert!(crate::with_page_snapshot(page.id, |_| ()).is_none());
    }

    #[test]
    fn a_c_page_keeps_its_state_across_events_and_rejects_bad_packets() {
        for access in [0, 2] {
            let config = packet(list(&[]), list(&[]));
            let doc = document();
            let page = loom_page_open(
                doc.as_ptr(),
                doc.len(),
                access,
                config.as_ptr(),
                config.len(),
            );
            assert_eq!(page.state, DONE);
            let vectors = crate::page::vectors(page.id);
            assert_eq!(vectors.state, DONE);
            let mut table = vec![0; vectors.length];
            assert!(loom_bridge_read(
                vectors.id,
                table.as_mut_ptr(),
                table.len()
            ));
            assert_eq!(table, b"LPV1\0\0\0\0");
            assert!(loom_bridge_free(vectors.id));
            drop(doc);
            let first = frame(crate::page::frame(page.id));
            let mut idle = b"LPI0".to_vec();
            idle.extend_from_slice(&0f64.to_le_bytes());
            let same = crate::page::step(page.id, Some(&idle), crate::page::Output::Display);
            assert_eq!((same.id, same.length, same.state), (0, 0, DONE));
            let change = packet(list(&[list(&[int(0), int(0), int(36)])]), list(&[]));
            assert_eq!(
                crate::page::step(page.id, Some(&change[..change.len() - 1]), crate::page::Output::Display).state,
                REFUSED
            );
            let next = frame(crate::page::step(page.id, Some(&change), crate::page::Output::Display));
            assert_eq!(first[4..12], next[4..12]);
            assert_ne!(first[12..20], next[12..20]);
            assert_ne!(first[30..], next[30..]);
            assert_eq!(next, frame(crate::page::frame(page.id)));
            let change = packet(list(&[list(&[int(0), int(0), int(47)])]), list(&[]));
            let advanced = loom_page_advance(page.id, change.as_ptr(), change.len());
            assert_eq!((advanced.id, advanced.length, advanced.state), (0, 0, DONE));
            assert_eq!(
                crate::with_page_snapshot(page.id, |s| s.session.state()[0]),
                Some(loom_runtime::model::Value::Int(47))
            );
            assert!(loom_bridge_free(page.id));
            assert_eq!(crate::page::frame(page.id).state, REFUSED);
        }
    }
}

#[unsafe(no_mangle)]
extern "C" fn loom_picture_quote_slice(
    width: usize,
    height: usize,
    w: f64,
    h: f64,
    radius: f64,
    line: f64,
    title: f64,
    fill: u32,
    header: u32,
    tint: u32,
    secondary: u64,
    tertiary: u64,
    x: f64, y: f64, wide: f64, tall: f64,
) -> LoomBridgeAnswer {
    guard(FAILED_ANSWER, || crate::bytes(|| {
        crate::picture::quote_slice(width, height, [w, h], radius, line, title, fill, header, tint, secondary, tertiary, [x, y, wide, tall])
    }))
}

#[unsafe(no_mangle)]
extern "C" fn loom_picture_vector(
    width: usize,
    height: usize,
    current: u32,
    tint: u64,
    placement: crate::picture::VectorPlacement,
    vector: *const u8,
    length: usize,
) -> LoomBridgeAnswer {
    guard(FAILED_ANSWER, || {
        lend(vector, length, |source| {
            crate::bytes(|| placement.vector(width, height, current, tint, source?))
        })
    })
}

#[unsafe(no_mangle)]
extern "C" fn loom_picture_png(
    rows: crate::picture::Rows,
    rgba: bool,
    pixels: *const u8,
    length: usize,
) -> LoomBridgeAnswer {
    guard(FAILED_ANSWER, || {
        lend(pixels, length, |data| {
            crate::bytes(|| {
                loom_wire_bytes::encode_png_rows(
                    u32::try_from(rows.width).ok()?,
                    u32::try_from(rows.height).ok()?,
                    rows.stride,
                    data?,
                    rgba,
                )
            })
        })
    })
}

fn readable_empty<T>(data: *const T, count: usize) -> *const T {
    if count == 0 {
        NonNull::dangling().as_ptr()
    } else {
        data
    }
}

#[cfg(test)]
mod picture_tests {
    use super::*;
    use loom_render::picture::{PictureBitmap, PictureClip, PictureImage};

    #[test]
    fn immediate_pictures_write_padded_rows_and_refuse_aliases() {
        let mut result = [9; 16];
        let draw = |source: *const u8, count, output, length| {
            fill(source, count, output, length, |source, cleared| {
                let image = PictureImage::new(source, 1, 2, 8);
                PictureBitmap::draw_into(
                    [1, 2],
                    8,
                    source.is_empty(),
                    &[],
                    image.as_slice(),
                    cleared,
                )
                .is_ok()
            })
        };
        assert_eq!(draw(no_input(), 0, result.as_mut_ptr(), 16), DONE);
        assert_eq!(
            result,
            [0, 0, 0, 255, 0, 0, 0, 255, 0, 0, 0, 255, 0, 0, 0, 255]
        );
        assert_eq!(draw(result.as_ptr(), 16, result.as_mut_ptr(), 16), REFUSED);
        assert_eq!(draw(no_input(), 0, result.as_mut_ptr(), 8), REFUSED);
        let bgra = [5; 16];
        assert_eq!(draw(bgra.as_ptr(), 16, result.as_mut_ptr(), 16), DONE);
        assert_eq!(result, [0; 16]);
    }

    #[test]
    fn joined_picture_masks_preserve_fractional_edges_and_winding() {
        let place = [1., 0., 0., 1., 0., 0.];
        let mut shape = Vec::from(place);
        shape.extend(place);
        shape.push(0.);
        shape.extend([0.25, 0., 1.75, 1.]);
        assert_eq!(
            PictureBitmap::coverage([2, 1], false, &shape).unwrap(),
            [0.75, 1.]
        );
        shape.extend_from_within(..);
        assert_eq!(
            PictureBitmap::coverage([2, 1], true, &shape).unwrap(),
            [0., 0.]
        );
        assert!(loom_pixels::coverage(&shape, 2, 1, false, &mut [0.; 1]).is_err());
        assert!(PictureBitmap::coverage([2, 1], false, &shape[..5]).is_err());
        assert_eq!(
            PictureBitmap::coverage([2, 1], false, &[]).unwrap(),
            [0., 0.]
        );
    }

    #[test]
    fn incremental_paint_preserves_the_source_and_checks_mask_bounds() {
        let original = [0, 0, 0, 255, 0, 0, 0, 255];
        let start = PictureBitmap::from_bgra(2, 1, 8, original.to_vec()).unwrap();
        let mut program = vec![0., 1., 1., 1., 1., 0., 0., 1.];
        for _ in 0..2 {
            program.extend([1., 0., 0., 1., 0., 0.]);
        }
        program.extend([0., 0., 0., 2., 1.]);
        let mask = [1.0, 0.5];
        let paint = |count| {
            let clip = PictureClip {
                columns: 1..2,
                rows: 0..1,
                is_crisp: true,
                mask: Some(&mask[..count]),
            };
            start.painted(false, &program, &[], &clip)
        };
        assert!(paint(1).is_err());
        let painted = paint(2).unwrap();
        assert_eq!(start.bgra(), original);
        assert_eq!(painted.bgra(), [0, 0, 0, 255, 128, 0, 0, 255]);
    }

    #[test]
    fn pictures_have_typed_lifetimes_and_packed_rows() {
        let bgra = [3, 2, 1, 4, 9, 9, 7, 6, 5, 8, 9, 9];
        let mut bytes = vec![0; 8];
        let program = [1., 2., 4., 0., 0., 1., 0., 2., 0., 0., 5., 6.];
        assert!(pixels::draw(&program, &bgra, &mut bytes));
        let length = |bitmap: &PictureBitmap| bitmap.bgra().len();
        let image = crate::keep(length, || PictureBitmap::from_bgra(1, 2, 4, bytes).ok());
        assert_eq!((image.state, image.length), (DONE, 8));
        let mut packed = [0; 8];
        assert!(loom_bridge_read(
            image.id,
            packed.as_mut_ptr(),
            packed.len()
        ));
        assert_eq!(packed, [3, 2, 1, 4, 7, 6, 5, 8]);
        let draw = || {
            crate::keep(length, || {
                let source = find::<PictureBitmap>(image.id)?;
                PictureBitmap::draw([1, 1], true, &[], &[source.image()], None).ok()
            })
        };
        let blank = draw();
        assert_eq!(blank.state, DONE);
        assert!(loom_bridge_free(image.id));
        assert!(!loom_bridge_read(
            image.id,
            packed.as_mut_ptr(),
            packed.len()
        ));
        assert_eq!(draw().state, REFUSED);
        assert!(!loom_bridge_read(
            blank.id,
            packed.as_mut_ptr(),
            packed.len()
        ));
        assert!(loom_bridge_read(blank.id, packed.as_mut_ptr(), 4));
        assert_eq!(&packed[..4], &[0, 0, 0, 255]);
        assert!(loom_bridge_free(blank.id));
        assert!(PictureBitmap::draw([8193, 1], false, &[], &[], None).is_err());
    }
}

#[unsafe(no_mangle)]
extern "C" fn loom_picture_host_draw(
    host: u64,
    read: crate::picture_layer::host::Read,
    canvas: u64,
    placement: crate::picture_layer::Rect,
    scale: f64,
    opacity: f32,
    capture: bool,
    snapshot: bool,
    visible: crate::picture_layer::Rect,
    cached: crate::picture_layer::Rect,
) -> crate::picture_layer::host::Drawing {
    guard(Default::default(), || {
        crate::picture_layer::host::draw(host, read, canvas, placement, scale, opacity, capture, snapshot, visible, cached)
    })
}

#[unsafe(no_mangle)]
extern "C" fn loom_picture_tiles_invalidate(id: u64, whole: bool, rect: crate::picture_layer::Rect) -> bool {
    guard(false, || {
        crate::picture_layer::tiles::with(id, |t| {
            t.invalidate((!whole).then(|| rect.into()));
            t.stale()
        })
    })
}

#[unsafe(no_mangle)]
extern "C" fn loom_picture_tiles_prepare(id: u64, width: f64, height: f64, scale: f64, planned: bool, view: crate::picture_layer::Rect) -> LoomBridgeAnswer {
    guard(REFUSED_ANSWER, || crate::picture_layer::tiles::prepare(id, [width, height], scale, planned.then(|| view.into())))
}

#[unsafe(no_mangle)]
extern "C" fn loom_picture_tiles_next(id: u64, painted: bool, canvas: u64) -> crate::picture_layer::tiles::Tile {
    guard(Default::default(), || crate::picture_layer::tiles::next(id, painted, canvas))
}

#[unsafe(no_mangle)]
extern "C" fn loom_picture_context_render(packet: *const u8, length: usize) -> LoomBridgeAnswer {
    guard(REFUSED_ANSWER, || {
        lend(packet, length, |bytes| {
            bytes.map_or(REFUSED_ANSWER, crate::context::render)
        })
    })
}

#[unsafe(no_mangle)]
extern "C" fn loom_picture_layer_open(frame: crate::picture_layer::Rect, requested: f64, fit: bool, target: Option<&mut crate::picture_layer::targets::Target>, icon: Option<&mut crate::picture::Icon>) -> crate::picture_layer::Canvas {
    guard(None, || match (target, icon) {
        (Some(target), None) => crate::picture_layer::targets::open(target, frame, requested),
        (None, Some(icon)) => {
            icon.plan();
            None
        }
        (None, None) => crate::picture_layer::open(frame, fit.then_some(requested)),
        _ => None,
    }).unwrap_or_default()
}


#[unsafe(no_mangle)]
extern "C" fn loom_clock_timeline_step(
    handle: u64, input: *const u8, count: usize, output: *mut u8, length: usize,
) -> LoomBridgeAnswer {
    guard(FAILED_ANSWER, || {
        if overlaps(input, count, output, length) {
            return REFUSED_ANSWER;
        }
        lend(input, count, |input| {
            lend_written(output, length, |output| {
                let (Some(input), Some(output)) = (input, output) else {
                    return REFUSED_ANSWER;
                };
                clock::step(handle, input, output)
            })
        })
    })
}

#[unsafe(no_mangle)]
extern "C" fn loom_reel_show(element: u64, name: *const u8, length: usize, view: reels::View, numbers: *mut ReelFrame, count: usize) -> LoomReel {
    guard(LoomReel::default(), || {
        if length == 0 || name.is_null() {
            reels::forget(element);
            return LoomReel::default();
        }
        if count == 0 || overlaps(name, length, numbers, count) {
            return LoomReel::default();
        }
        lend(name, length, |name| {
            lend_written(numbers, count, |numbers| {
                let (Some(Ok(name)), Some(numbers)) = (name.map(std::str::from_utf8), numbers) else { return LoomReel::default() };
                reels::show(element, name, view, numbers)
            })
        })
    })
}

#[unsafe(no_mangle)]
extern "C" fn loom_reel_take_ask(key: *mut u8, length: usize) -> LoomReelAsk {
    guard(LoomReelAsk::default(), || lend_mut(key, length, |key| key.map(reels::take_ask).unwrap_or_default()))
}

#[unsafe(no_mangle)]
extern "C" fn loom_reel_opened(request: u64, key: *const u8, length: usize, width: u32, height: u32, frames: usize, rate: u32, tintable: bool) {
    guard((), || {
        lend(key, length, |key| {
            let info = (frames > 0).then_some(loom_motion::FrameInfo { width, height, frames, rate, tintable });
            if let Some(key) = key {
                reels::opened(request, key, info);
            }
        })
    });
}

#[unsafe(no_mangle)]
extern "C" fn loom_reel_delivered(request: u64, row_bytes: usize, bytes: *const u8, length: usize, numbers: *mut u64, count: usize) -> bool {
    guard(false, || {
        if length == 0 || bytes.is_null() || row_bytes == 0 {
            reels::failed(request);
            return false;
        }
        if count == 0 || overlaps(bytes, length, numbers, count) {
            return false;
        }
        lend(bytes, length, |bytes| {
            lend_mut(numbers, count, |numbers| {
                let (Some(bytes), Some(numbers)) = (bytes, numbers) else { return false };
                reels::delivered(request, row_bytes, bytes, numbers)
            })
        })
    })
}

#[unsafe(no_mangle)]
extern "C" fn loom_reel_released(numbers: *mut u64, count: usize) -> usize {
    guard(0, || lend_mut(numbers, count, |numbers| numbers.map(reels::released).unwrap_or_default()))
}

#[unsafe(no_mangle)]
extern "C" fn loom_gltf_read(
    model: *const u8,
    length: usize,
    numbers: *const u64,
    count: usize,
) -> LoomBridgeAnswer {
    guard(FAILED_ANSWER, || {
        lend(model, length, |model| {
            lend(numbers, count, |numbers| gltf::read(model, numbers))
        })
    })
}

#[unsafe(no_mangle)]
extern "C" fn loom_model_summary(payload: *const u8, length: usize, numbers: *const u64, count: usize) -> LoomBridgeAnswer {
    guard(FAILED_ANSWER, || {
        lend(payload, length, |payload| {
            lend(numbers, count, |numbers| gltf::summary(payload, numbers))
        })
    })
}

use crate::scroll;

macro_rules! control_calls {
    ($(fn $name:ident($($arg:ident:$ty:ty),*) -> $output:ty = $fallback:expr, $work:expr;)*) => {
        $(#[unsafe(no_mangle)]
        extern "C" fn $name($($arg:$ty),*) -> $output {
            guard($fallback, || $work)
        })*
    };
}

#[repr(C)]
#[derive(Default)]
struct PathSize {
    length: usize,
    whole: bool,
}

#[repr(C)]
#[derive(Default, Clone, Copy)]
struct PathTarget {
    kind: u32,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    box_width: f64,
    box_height: f64,
}

struct PathOutput<'a> {
    values: &'a mut [f64],
    length: usize,
    count: usize,
    cubic: bool,
    place: Option<loom_render::geometry::Affine>,
    start: [f64; 2],
    last: [f64; 2],
}

impl PathOutput<'_> {
    fn put<const N: usize>(&mut self, command: [f64; N]) {
        self.count += 1;
        let end = self.length + N;
        if let Some(out) = self.values.get_mut(self.length..end) {
            out.copy_from_slice(&command);
        }
        self.length = end;
    }

    fn point(&self, [x, y]: [f64; 2]) -> [f64; 2] {
        self.place.map_or([x, y], |t| t.apply(x, y).into())
    }
}

impl loom_vectors::path::PathSink for PathOutput<'_> {
    const IS_RUNTIME: bool = true;
    const MAX_NUMBER_BYTES: usize = loom_vectors::path::MAX_BYTES;

    fn coordinate_count(&self) -> usize { 0 }
    fn move_to(&mut self, p: [f64; 2]) {
        self.start = p;
        self.last = p;
        let [x, y] = self.point(p);
        self.put([0., x, y]);
    }
    fn line_to(&mut self, p: [f64; 2]) {
        self.last = p;
        let [x, y] = self.point(p);
        self.put([1., x, y]);
    }
    fn quad_to(&mut self, control: [f64; 2], p: [f64; 2]) {
        if !self.cubic {
            self.put([2., control[0], control[1], p[0], p[1]]);
            return;
        }
        let third = |from: [f64; 2]| std::array::from_fn(|i| {
            if self.place.is_some() {
                (from[i] + control[i] * 2.) / 3.
            } else {
                from[i] + (control[i] - from[i]) * 2. / 3.
            }
        });
        self.cubic_to(third(self.last), third(p), p);
    }
    fn cubic_to(&mut self, first: [f64; 2], second: [f64; 2], p: [f64; 2]) {
        self.last = p;
        let [a, b] = self.point(first);
        let [c, d] = self.point(second);
        let [x, y] = self.point(p);
        self.put([if self.place.is_some() { 2. } else { 3. }, a, b, c, d, x, y]);
    }
    fn continue_arc(&mut self) {}
    fn close(&mut self) {
        if self.place.is_some() {
            self.last = self.start;
            self.put([3.]);
        } else {
            self.put([4.]);
        }
    }
}

control_calls! {
    fn loom_path_data(text:*const u8,length:usize,target:PathTarget,output:*mut f64,capacity:usize) -> PathSize = Default::default(), {
        if length > loom_vectors::path::MAX_BYTES || target.kind > 2 || overlaps(text, length, output, capacity) {
            return PathSize::default();
        }
        lend(text, length, |text| lend_written(output, capacity, |output| {
            let place = if target.kind == 2 {
                if !(target.box_width > 0. && target.box_height > 0.) { return None; }
                Some(loom_render::geometry::Affine {
                    a: target.width / target.box_width, d: -(target.height / target.box_height),
                    tx: target.x, ty: target.y, ..loom_render::geometry::Affine::IDENTITY
                })
            } else { None };
            let mut path = PathOutput {
                values: output?, length: if place.is_some() { 2 } else { 0 }, count: 0,
                cubic: target.kind != 0, place, start: [0.; 2], last: [0.; 2],
            };
            let whole = loom_vectors::path::read(text?, [0.; 2], usize::MAX, &mut path).is_some();
            if place.is_some() && path.values.len() >= 2 {
                path.values[0] = 0.;
                path.values[1] = path.count as f64;
            }
            Some(PathSize { length: path.length, whole })
        })).unwrap_or_default()
    };
}

fn code_text<R>(text: *const u8, length: usize, failed: R, work: impl FnOnce(&str) -> R) -> R {
    lend(text, length, |text| match text.map(str::from_utf8) {
        Some(Ok(text)) => work(text),
        _ => failed,
    })
}

control_calls! {
    fn loom_document_validate(input:*const u8,len:usize,limits:loom_runtime::binary::ReadLimits,vectors:LoomVectorLimits,names:bool,edits:*const u8,edits_len:usize) -> crate::page::document::tables::Read = crate::page::document::tables::INVALID,
        lend(input,len,|data|lend(readable_empty(edits,edits_len),edits_len,|edits|match (data,edits) {
            (Some(data),Some([])) => crate::page::document::tables::validate(data,limits,vectors,names),
            (Some(data),Some(edits)) => crate::page::document::tables::edited(data,limits,vectors,edits),
            _ => crate::page::document::tables::INVALID,
        }));
    fn loom_list_merge(matched:*mut isize,count:usize,removed:*mut isize,old:usize) -> usize = 0, {
        if overlaps(matched,count,removed,old) { return 0; }
        lend_written(matched,count,|m|lend_written(removed,old,|r|Some(crate::page::merge::merge(m?,r?)))).unwrap_or_default()
    };
    fn loom_style_kind_flags(id:u8) -> u16 = 0, crate::page::style::kind_flags(id);
}

#[cfg(test)]
mod callers;
#[cfg(test)]
mod markdown;
#[cfg(test)]
mod portable_png;
#[cfg(test)]
mod text_selection;
mod frame_clock;
mod image_cache;
mod ink;
mod prelude;
#[cfg(test)]
mod sections;
use crate::clock::ParsedCurve;
use loom_motion::layer_motion::rows::{RowPart, RowTrack};

use loom_motion::layer_motion::{GradientTrack, Presentation, rows::{HostedClip, RowBatch, RowEvent}};
use loom_runtime::display::layer_tracks::{LayerMirror, LayerPose, SlotPlayback};
numbers!(RowTrack RowPart RowBatch GradientTrack HostedClip LayerPose Presentation LayerMirror SlotPlayback);
impl Number for crate::flight::Track {}

control_calls! {
    fn loom_dust_words(state:dust_native::Update,words:*const DustWord,count:usize,rects:*const ControlRect,length:usize,rate:f64,clock:dust_native::Clock,out:*mut DustWord,capacity:usize) -> dust_native::Update = dust_native::Update { changed: false, ..state }, {
        lend(readable_empty(words,count),count,|prior| lend(readable_empty(rects,length),length,|rects| lend_mut(out,capacity,|out| {
            let (Some(prior),Some(rects),Some(out)) = (prior,rects,out) else {
                return dust_native::Update { changed: false, ..state };
            };
            state.replace(prior, rects.iter().map(|r| [r.x,r.y,r.width,r.height]), rate, clock, out)
        })))
    };
    fn loom_layer_tracks(input:*const u8,count:usize,surface:loom_runtime::display::layer_tracks::LayerSurface,out:*mut u8,capacity:usize,
                         row:*mut RowTrack,entries:*const isize,clipping:*const u8,parts:*mut RowPart,length:usize,
                         batch:*mut RowBatch,event:RowEvent,gradient:*mut GradientTrack,flight:*mut crate::flight::Track,clip:*mut HostedClip,pose:*const LayerPose,
                         slot:*mut SlotPlayback,samples:*mut f64,sample_count:usize) -> LoomBridgeAnswer = FAILED_ANSWER, {
        if !slot.is_null() {
            if overlaps(slot, 1, samples, sample_count) || overlaps(input, count, slot, 1)
                || overlaps(input, count, samples, sample_count) { return REFUSED_ANSWER }
            lend_optional(input, count, |input| lend_written(slot, 1, |slot| lend_optional_written(samples, sample_count, |samples| {
                let (Some(input), Some([slot]), Some(samples)) = (input, slot, samples) else { return REFUSED_ANSWER };
                if slot.read(input, samples).is_some() { LoomBridgeAnswer::empty(DONE) } else { REFUSED_ANSWER }
            })))
        } else if !pose.is_null() {
            short_answer(lend(pose, 1, |pose| lend(input, count, |data| crate::page::keyframes::hosted(data?, pose?.first()?))), out, capacity)
        } else if !clip.is_null() {
            lend_written(clip, 1, |clip| {
                let Some([clip]) = clip else { return REFUSED_ANSWER };
                clip.plan();
                LoomBridgeAnswer::empty(DONE)
            })
        } else if !flight.is_null() {
            lend_written(flight, 1, |flight| {
                let Some([flight]) = flight else { return REFUSED_ANSWER };
                flight.plan();
                LoomBridgeAnswer::empty(DONE)
            })
        } else if !gradient.is_null() {
            lend_written(gradient, 1, |gradient| {
                let Some([gradient]) = gradient else { return REFUSED_ANSWER };
                gradient.plan();
                LoomBridgeAnswer::empty(DONE)
            })
        } else if !batch.is_null() {
            lend_written(batch, 1, |batch| {
                let Some([batch]) = batch else { return REFUSED_ANSWER };
                batch.update(event);
                LoomBridgeAnswer::empty(DONE)
            })
        } else if row.is_null() {
            short_answer(lend(input, count, |input| crate::page::keyframes::tracks(input?, surface)), out, capacity)
        } else if overlaps(row, 1, parts, length) || overlaps(entries, 128, row, 1) || overlaps(clipping, 32, row, 1)
            || overlaps(entries, 128, parts, length) || overlaps(clipping, 32, parts, length) {
            REFUSED_ANSWER
        } else {
            lend_written(row, 1, |row| lend(entries, 128, |entries| lend(clipping, 32, |clipping| {
                lend_written(parts, length, |parts| {
                    let (Some([row]), Some(entries), Some(clipping)) = (row, entries, clipping) else { return REFUSED_ANSWER };
                    let Some(parts) = parts.or_else(|| (length == 0).then_some(&mut [][..])) else { return REFUSED_ANSWER };
                    row.plan(entries.try_into().unwrap(), clipping.try_into().unwrap(), parts);
                    LoomBridgeAnswer::empty(DONE)
                })
            })))
        }
    };
    fn loom_host_keyframes(input:*const u8,count:usize,out:*mut u8,capacity:usize,mirror:*const LayerMirror,
                           x:*const f64,y:*const f64,scale:*const f64,sx:*const f64,sy:*const f64,rotation:*const f64,
                           opacity:*const f64,radius:*const f64,blur:*const f64,times:*const f64) -> LoomBridgeAnswer = FAILED_ANSWER, {
        if mirror.is_null() {
            return short_answer(lend(input, count, |input| crate::page::keyframes::frames(input?)), out, capacity);
        }
        let answer = lend(mirror, 1, |mirror| {
            let plan = mirror?.first()?;
            let n = plan.counts.map(|count| count.max(0) as usize);
            lend_optional(x, n[0], |x| lend_optional(y, n[1], |y| lend_optional(scale, n[2], |scale| {
                lend_optional(sx, n[3], |sx| lend_optional(sy, n[4], |sy| lend_optional(rotation, n[5], |rotation| {
                    lend_optional(opacity, n[6], |opacity| lend_optional(radius, n[7], |radius| {
                        lend_optional(blur, n[8], |blur| lend_optional(times, n[9], |times| {
                            crate::page::keyframes::mirrored(plan, [x?, y?, scale?, sx?, sy?, rotation?, opacity?, radius?, blur?, times?])
                        }))
                    }))
                })))
            })))
        });
        short_answer(answer, out, capacity)
    };
    fn loom_curve_value(data:*const u8,count:usize) -> ParsedCurve = ParsedCurve::default(),
        lend_optional(data, count, ParsedCurve::value);
    fn loom_curve_continue(curve:ParsedCurve,distance:f64,remaining:f64,next:f64,moment:*mut Presentation,times:*const f64,count:usize) -> ParsedCurve = ParsedCurve::default(), {
        if moment.is_null() { return curve.continuing(distance, remaining, next) }
        if !overlaps(times, count, moment, 1) {
            lend_written(moment, 1, |moment| lend_optional(times, count, |times| {
                if let (Some([moment]), Some(times)) = (moment, times) {
                    moment.sample(curve.kind, curve.points, times);
                }
            }));
        }
        ParsedCurve::default()
    };
}

use loom_runtime::controls::input_keys;
use std::ffi::{CStr, c_char};

control_calls! {
    fn loom_editor_command(mac:bool, windows:bool, code:u16, letter:u8, flags:u32) -> *const c_char = std::ptr::null(), {
        let system = if mac { input_keys::System::Mac } else if windows { input_keys::System::Windows } else { input_keys::System::Linux };
        let byte = [letter];
        input_keys::editor_selector(system, code, std::str::from_utf8(&byte).ok(), flags)
            .map_or(std::ptr::null(), CStr::as_ptr)
    };
}

mod field_edit {
    mod geometry { include!("field_probe.rs"); }
    use super::{code_text, guard, lend, LoomBridgeAnswer, FAILED_ANSWER};
    use crate::page::interaction::field_rules;
    use loom_runtime::controls::field::{EditKind, TextEdit};

    fn typed(text: &str, allow: &str) -> Option<Vec<u8>> {
        let mut edit = TextEdit::new("", 0, true);
        allow.clone_into(&mut edit.allow);
        edit.replace_range(&field_rules(None), None, text, EditKind::Other).ok()?.then(|| edit.text().as_bytes().to_vec())
    }

    #[test]
    fn field_edits_keep_pattern_spellings_distinct_across_repeated_calls() {
        for (first, second) in [("\u{e9}", "e\u{301}"), ("o\u{308}", "\u{f6}")] {
            for _ in 0..2 {
                assert_eq!(typed(first, first).as_deref(), Some(first.as_bytes()));
                assert_eq!(typed(second, second).as_deref(), Some(second.as_bytes()));
                assert_eq!(typed(second, first), None);
                assert_eq!(typed(first, second), None);
            }
        }
    }

    #[test]
    fn field_edits_require_complete_repeats_and_ignore_malformed_patterns() {
        for (pattern, text, accepted) in [
            ("ab|c", "abcab", true),
            ("ab|c", "abca", false),
            ("[0-9]*", "a", false),
            ("[", "unchanged", true),
            ("[#0-9a-fA-F]", "#a1F", true),
            ("[#0-9a-fA-F]", "#g", false),
            ("[^\\n\\r]", "one line", true),
            ("[^\\n\\r]", "two\nlines", false),
            ("[0-9.,]", "1,5.0", true),
            ("[0-9.]", "1,5", false),
        ] {
            assert_eq!(typed(text, pattern).as_deref(), accepted.then_some(text.as_bytes()), "{pattern} on {text:?}");
        }
    }

    control_calls! {
        fn loom_field_edit(text: *const u8, len: usize, allow: *const u8, size: usize) -> LoomBridgeAnswer = FAILED_ANSWER,
            code_text(text, len, FAILED_ANSWER, |s| code_text(allow, size, FAILED_ANSWER, |a| crate::bytes(|| typed(s, a))));
    }
}

use loom_runtime::span_storage::{SpanFields, span_plan};

numbers!(SpanFields);

control_calls! {
    fn loom_span_plan(length:isize, marks:*const SpanFields, count:usize, output:*mut SpanFields, capacity:usize) -> usize = 0, {
        let mut written = None;
        let status = fill(marks, count, output, capacity, |marks, output| {
            written = span_plan(length, marks, output);
            written.is_some()
        });
        if status == DONE { written.unwrap_or(0) } else { 0 }
    };
}

#[cfg(test)]
mod drop_rules;
#[cfg(test)]
mod glide;
#[cfg(test)]
mod press_rules;
#[cfg(test)]
mod scroller;

use crate::scroll::ControlRect;

use crate::menu;
mod text_checking {
    use super::{FAILED_ANSWER, LoomBridgeAnswer, guard, lend, lend_optional, lend_written, spelling};
    use crate::{page::spelling as field, text_editor};
    use loom_runtime::controls::{editor_menu, text_checking::{self as checking, Span}};

    #[repr(C)]
    #[derive(Default)]
    struct Flags { marked: bool, pending: bool, update_typing: bool, next: Span, count: usize }

    fn flags(editor: u64, scope: Span, rows: &mut [isize], caret: Option<isize>, length: isize, selection: Span, pending: bool) -> Flags {
        let (count, skipped) = checking::classify(rows, caret, length);
        if selection.location >= 0 {
            let words = rows[..count * 4].as_chunks::<4>().0.iter().filter(|row| row[0] == checking::SPELLING);
            let next = checking::next(words.map(|row| Span::new(row[1], row[2])), selection);
            return Flags { pending, next: next.unwrap_or_default(), ..Flags::default() };
        }
        let marked = editor != 0 && text_editor::edit(editor, |editor| {
            if let Some(skipped) = skipped {
                editor.checking.skipped = Some(skipped);
            }
            editor.marks.checked(scope.clamp(length), &rows[..count * 4]);
            !editor.marks.runs().is_empty()
        });
        Flags { marked, pending, ..Flags::default() }
    }

    control_calls! {
        fn loom_checking_record(editor:u64,reset:bool,track:bool,edited:Span,delta:isize,length:isize) -> bool = false, {
            editor != 0 && text_editor::edit(editor, |editor| {
                if reset {
                    editor.checking.reset();
                } else {
                    let old = Span::new(edited.location, edited.length.saturating_sub(delta)).clamp(length.saturating_sub(delta));
                    editor.marks.replace(old, delta, 0);
                    if length == 0 { editor.corrections.forget_places() }
                    if track { editor.checking.record(edited, delta, length) }
                }
                !editor.marks.runs().is_empty()
            })
        };
        fn loom_checking_rechecks(editor:u64,pending:bool,composing:bool,selection:Span) -> Span = Span::new(checking::NOT_FOUND, 0), {
            text_editor::edit(editor, |editor| {
                if pending {
                    editor.checking.take_pending(composing)
                } else {
                    editor.checking.take_skipped(selection)
                }
            }).unwrap_or(Span::new(checking::NOT_FOUND, 0))
        };
        fn loom_checking_classify(request:u32,editor:u64,scope:Span,speller:u64,rows:*mut isize,count:usize,typing:bool,caret:isize,length:isize,selection:Span) -> Flags = Flags::default(), {
            let typed = typing.then_some(caret);
            match request {
                0 if speller != 0 => text_editor::checked(editor, speller, scope, typed)
                    .map(|(mut rows, pending)| flags(editor, scope, &mut rows, typed, length, selection, pending))
                    .unwrap_or_default(),
                0 => lend_written(rows, count.saturating_mul(4), |rows| {
                    flags(editor, scope, rows.unwrap_or_default(), typed, length, selection, false)
                }),
                1 => lend_written(rows, count.saturating_mul(4), |rows| {
                    let Some(rows) = rows else { return Flags::default() };
                    let (order, candidates) = rows.split_at_mut(count);
                    let count = checking::plan(candidates, caret, length, (!typing).then_some(scope), order);
                    Flags { count, ..Flags::default() }
                }),
                2 => lend_written(rows, count.saturating_mul(3), |rows| {
                    let edits = rows.unwrap_or_default().as_chunks::<3>().0.iter().map(|&[at, old, new]| {
                        (at as usize..at.saturating_add(old) as usize, new as usize)
                    });
                    let bounds = |r: Span| r.location as usize..r.end() as usize;
                    let adjusted = editor_menu::adjusted(bounds(selection), bounds(scope), edits);
                    let next = Span::new(adjusted.range.start as isize, adjusted.range.len() as isize);
                    Flags { next, update_typing: adjusted.update_typing, ..Flags::default() }
                }),
                _ => Flags::default(),
            }
        };
        fn loom_checking_mark(editor:u64,index:isize) -> text_editor::Mark = text_editor::Mark::default(), text_editor::mark(editor, index);
        fn loom_editor_spelling_frames(editor:u64,x:f64,y:f64) -> LoomBridgeAnswer = FAILED_ANSWER, text_editor::spelling_frames(editor,x,y);
        fn loom_spelling_accept(speller:u64,word:*const u16,length:usize,keeps:bool) -> usize = 0,
            lend(word, length, |word| word.and_then(|word| spelling::accept(speller, word, keeps)).unwrap_or_default());
        fn loom_editor_completed_word(editor:u64,caret:usize,typed:bool,speller:u64) -> text_editor::Proposal = text_editor::Proposal::NONE,
            text_editor::completed(editor, caret, typed, speller);
        fn loom_editor_correction(editor:u64,token:u64,speller:u64,caret:usize,start:usize,length:usize) -> LoomBridgeAnswer = FAILED_ANSWER,
            text_editor::correction(editor, token, speller, caret, start..start.saturating_add(length));
        fn loom_typing_caret(caret:isize,rows:*const isize,count:usize,length:isize,editor:u64,token:u64) -> isize = caret,
            lend_optional(rows, count.saturating_mul(3), |rows| rows.map(|rows| {
                if token != 0 && let [start, length, _] = rows {
                    text_editor::corrected(editor, token, *start as usize..start.saturating_add(*length) as usize)
                }
                checking::adjusted_caret(caret, rows, length)
            })).unwrap_or(caret);
        fn loom_typing_substitutions(letters:*const u16,count:usize,shift:usize,quotes:bool,dashes:bool,marks:*const u16,marks_count:usize)
            -> LoomBridgeAnswer = FAILED_ANSWER, lend(letters, count, |letters| lend_optional(marks, marks_count, |marks| {
                spelling::substitutions(letters, shift, quotes, dashes, marks)
            }));
    }

    #[test]
    fn page_spelling_rejects_invalid_handles() {
        assert_eq!(field::check(0, 0, 9, true, true, Some(usize::MAX)), None);
        let speller = spelling::given(b"SET UTF-8\n", b"1\nhello\n");
        assert_ne!(speller.id, 0);
        assert_eq!(field::check(speller.id, speller.id, 1, false, true, None), None);
        assert!(crate::free(speller.id));
    }

    #[test]
    fn a_word_is_accepted_through_the_border_and_a_null_word_is_refused() {
        let speller = spelling::given(b"SET UTF-8\n", b"1\nhello\n").id;
        let word: Vec<u16> = "wrold".encode_utf16().collect();
        assert_eq!(loom_spelling_accept(speller, std::ptr::null(), 1, true), 0);
        let accepted = loom_spelling_accept(speller, word.as_ptr(), word.len(), false);
        assert!(accepted > 0);
        assert!(loom_spelling_accept(speller, word.as_ptr(), word.len(), true) > accepted);
        assert!(crate::free(speller));
    }

    #[test]
    fn rows_are_read_in_place_and_null_buffers_only_count() {
        let editor = crate::text_editor::tests::opened("one two\nthree 👍 four\n", 200.);
        let mut rows = [1, 0, 2, 3, 2, 10, 1, 2, 1, 0, 30, 4, 7, 7, 7, 7];
        let found = loom_checking_classify(0, editor, Span::new(0, 20), 0, rows.as_mut_ptr(), 3, true, 31, 20, Span::new(-1, 0));
        assert!(found.marked);
        assert_eq!(rows[..8], [1, 2, 3, 0, 2, 11, 2, 0]);
        assert_eq!(rows[12..], [7, 7, 7, 7]);
        assert_eq!(loom_checking_rechecks(editor, false, false, Span::new(31, 0)), Span::new(checking::NOT_FOUND, 0));
        assert_eq!(loom_checking_rechecks(editor, false, false, Span::new(0, 0)), Span::new(30, 4));
        let empty = loom_checking_classify(0, 0, Span::default(), 0, std::ptr::null_mut(), 2, false, 0, 20, Span::default());
        assert_eq!((empty.marked, empty.next), (false, Span::default()));
        let dots = |places: &mut [f64]| checking::dots([10., 30.], 14., [0., 20.], 0., 0., places);
        let (y, count) = dots(&mut []);
        let mut places = [0.; 6];
        let filled = dots(&mut places);
        assert_eq!((count, y, checking::DOT), (5, 26., 2.5));
        assert_eq!((filled.1, places), (5, [0., 4., 8., 12., 16., 0.]));
        let mut words = [1, 0, 5, 3, 1, 0, 15, 1];
        let wrap = loom_checking_classify(0, 0, Span::default(), 0, words.as_mut_ptr(), 2, false, 0, 20, Span::new(18, 2));
        assert_eq!(wrap.next, Span::new(5, 3));
        let mut plan = [9, 9, 9, 2, 0, 4, 0, 4, 1, 1, 2, 2];
        let planned = loom_checking_classify(1, 0, Span::default(), 0, plan.as_mut_ptr(), 3, true, 5, 1, Span::default());
        assert_eq!(planned.count, 2);
        assert_eq!(plan[..3], [1, 0, 9]);
        let scope = Span::new(2, 8);
        let mut edits = [6, 2, 5, 2, 1, 0];
        let selected = loom_checking_classify(2, 0, scope, 0, edits.as_mut_ptr(), 2, false, 0, 12, scope);
        assert_eq!(selected.next, Span::new(2, 10));
        assert!(!selected.update_typing);
        let caret = loom_checking_classify(2, 0, scope, 0, edits.as_mut_ptr(), 2, false, 0, 12, Span::new(7, 0));
        assert_eq!(caret.next, Span::new(10, 0));
        assert!(caret.update_typing);
        assert_eq!(loom_typing_caret(10, [0, 3, 5, 10, 2, 9].as_ptr(), 2, 99, 0, 0), 19);
        assert!(crate::free(editor));
    }
}

mod menu_exports {
    use super::{LoomBridgeAnswer, Number, guard, lend, lend_mut};
    use crate::menu_stack::{self, Event, PointerSpot, RowText, Step};

    numbers!(RowText PointerSpot);

    control_calls! {
        fn loom_menu_stack(stack: u64, event: Event, rows: *const RowText, count: usize, spots: *const PointerSpot, looked: usize, text: *const u8, size: usize, path: *mut usize, room: usize) -> Step = Step::NONE, {
            if count > 65536 || looked > 65536 || room > 65536 { return Step::NONE; }
            if size > 16 * 1024 * 1024 { return Step::NONE; }
            lend(text, size, |text| {
                let text = std::str::from_utf8(text.unwrap_or_default()).ok()?;
                lend(rows, count, |rows| lend(spots, looked, |spots| lend_mut(path, room, |path| {
                    Some(menu_stack::event(stack, &event, rows.unwrap_or_default(), spots.unwrap_or_default(), text, path.unwrap_or_default()))
                })))
            }).unwrap_or(Step::NONE)
        };
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
struct ShownRange {
    start: isize,
    end: isize,
}

const NO_RANGE: ShownRange = ShownRange { start: -1, end: -1 };

fn shown_string<T>(text: *const u8, length: usize, work: impl FnOnce(&str) -> Option<T>) -> Option<T> {
    if length > 16 * 1024 * 1024 { return None; }
    lend(text, length, |data| work(std::str::from_utf8(data?).ok()?))
}

use loom_render::text::block_layout;

numbers!(block_layout::Options block_layout::Block block_layout::Backdrop);

control_calls! {
    fn loom_label_lay(id:u64, text:*const u8, length:usize, ask:label::Ask, mark:labels::Marked, options:*const block_layout::Options,
                      described:usize, blocks:*const block_layout::Block, total:usize,
                      rows:*mut label::Row, row_room:usize, placed:*mut Placed, places:usize, runs:*mut Run, run_room:usize,
                      boxes:*mut block_layout::Backdrop, box_room:usize)
        -> labels::Lay = labels::Lay::default(), {
        let inputs = [span(text, length), span(options, described), span(blocks, total)];
        let outputs = [span(rows, row_room), span(placed, places), span(runs, run_room), span(boxes, box_room)];
        if !apart(&inputs, &outputs) {
            labels::Lay::default()
        } else {
            lend_optional(options, described, |options| lend_optional(blocks, total, |items| {
                let blocks = labels::Blocks { options: options?.first(), items: items? };
                lend_optional(text, length, |text| lend_optional_written(rows, row_room, |rows| {
                    lend_optional_written(placed, places, |placed| lend_optional_written(runs, run_room, |runs| {
                        lend_optional_written(boxes, box_room, |boxes| {
                            let mut buffers = labels::Buffers { rows: rows?, placed: placed?, runs: runs? };
                            Some(labels::lay(id, text?, ask, mark, blocks, &mut buffers, boxes?))
                        })
                    }))
                }))
            })).unwrap_or_default()
        }
    };
}

use loom_render::text::label;
use crate::labels;
use loom_render::text::line_geometry::{Placed, Run};
numbers!(Placed Run labels::Face label::Span label::Look label::Row);

fn lend_optional_written<T: Number, R>(data: *mut T, length: usize, work: impl FnOnce(Option<&mut [T]>) -> R) -> R {
    if length == 0 {
        work(Some(&mut []))
    } else {
        lend_written(data, length, work)
    }
}

fn span<T>(data: *const T, count: usize) -> std::ops::Range<usize> {
    data.addr()..data.addr().saturating_add(count.saturating_mul(size_of::<T>()))
}

fn apart(inputs: &[std::ops::Range<usize>], outputs: &[std::ops::Range<usize>]) -> bool {
    outputs.iter().enumerate().all(|(i, output)| {
        inputs.iter().chain(&outputs[..i]).all(|other| other.start.max(output.start) >= other.end.min(output.end))
    })
}

#[cfg(test)]
fn opened(
    text: &str,
    names: &str,
    faces: &[labels::Face],
    spans: &[label::Span],
    looks: &[label::Look],
) -> LoomBridgeAnswer {
    loom_label_open(
        text.as_ptr(),
        text.len(),
        names.as_ptr(),
        names.len(),
        faces.as_ptr(),
        faces.len(),
        spans.as_ptr(),
        spans.len(),
        looks.as_ptr(),
        looks.len(),
    )
}

#[cfg(test)]
fn held(advances: &[f64], letter: &str) -> LoomBridgeAnswer {
    let mut widths = advances.to_vec();
    widths.dedup();
    let looks: Vec<_> = widths
        .iter()
        .map(|&width| label::Look {
            attached: true,
            width,
            ..Default::default()
        })
        .collect();
    let spans: Vec<_> = advances
        .iter()
        .zip(1..)
        .map(|(advance, end)| label::Span {
            end,
            style: widths.iter().position(|width| width == advance).unwrap() as isize,
        })
        .collect();
    opened(&letter.repeat(advances.len()), "", &[], &spans, &looks)
}

#[cfg(test)]
fn held_line(id: u64, location: isize, length: isize, row: &mut label::Row, placed: &mut [Placed], runs: &mut [Run]) -> labels::Lay {
    let ask = label::Ask { start: location, length, ..Default::default() };
    loom_label_lay(id, std::ptr::null(), 0, ask, labels::Marked::default(), std::ptr::null(), 0, std::ptr::null(), 0,
                   row, 1, placed.as_mut_ptr(), placed.len(), runs.as_mut_ptr(), runs.len(),
                   std::ptr::null_mut(), 0)
}

#[cfg(test)]
#[test]
fn loom_label_line_uses_only_the_requested_slice() {
    let text = held(&[5., 7., 8., 20.], "\u{5d0}");
    let (mut row, mut placed, mut runs) = (label::Row::default(), [Placed::default(); 2], [Run::default(); 2]);
    let mut measure = |location, placed: &mut [Placed]| held_line(text.id, location, 2, &mut row, placed, &mut runs);
    assert_eq!(measure(1, &mut placed).width, 15.);
    assert_eq!(placed.map(|g| g.advance), [8., 7.]);
    let third = measure(3, &mut placed);
    assert_eq!((third.glyphs, third.width), (1, 20.));
    let past = measure(isize::MAX, &mut placed);
    assert_eq!((past.glyphs, past.width), (0, 0.));
    assert!(measure(1, &mut placed[..1]).short);
    let mut measured = label::Row::default();
    let found = held_line(text.id, 1, 2, &mut measured, &mut [], &mut []);
    assert_eq!(found.width, measure(1, &mut placed).width);
    assert_eq!(
        measured,
        label::Row {
            logical: 0,
            glyphs: 0,
            runs: 0,
            ..row
        }
    );
    assert_eq!(
        loom_render::text::line_geometry::hit(&[], 0., measured.location).character,
        measured.location
    );
    assert_eq!(
        loom_render::text::line_geometry::hit(&placed, 0., row.location).character,
        3
    );
    let plain = held(&[5., 7., 8., 20.], "a");
    let found = held_line(plain.id, 0, 2, &mut row, &mut [], &mut []);
    assert_eq!((found.width, row.logical), (12., 0));
    assert!(loom_bridge_free(text.id) && loom_bridge_free(plain.id));
}

#[cfg(test)]
#[test]
fn loom_label_keeps_requires_a_held_text() {
    let text = held(&[7.], "a");
    let keeps = |id| {
        let ask = label::Ask { length: 1, width: 7., ..Default::default() };
        loom_label_lay(id, std::ptr::null(), 0, ask, labels::Marked::default(), std::ptr::null(), 0, std::ptr::null(), 0,
                       std::ptr::null_mut(), 0, std::ptr::null_mut(), 0, std::ptr::null_mut(), 0,
                       std::ptr::null_mut(), 0).keeps
    };
    assert_eq!(keeps(0).upper, 0.);
    assert_eq!(keeps(text.id).lower, 7.);
    assert!(loom_bridge_free(text.id));
}

#[cfg(test)]
#[test]
fn loom_label_lay_refuses_missing_short_and_overlapping_storage() {
    let (text, mark) = (held(&[6., 6.], "a"), held(&[2.], "a"));
    let ask = label::Ask { length: 2, width: 8., ..Default::default() };
    let marked = labels::Marked { id: mark.id, start: 0, length: 1 };
    let (mut rows, mut placed, mut runs) = ([label::Row::default(); 1], [Placed::default(); 3], [Run::default(); 3]);
    let (row, spot, run) = (rows.as_mut_ptr(), placed.as_mut_ptr(), runs.as_mut_ptr());
    let lay = |rows: *mut label::Row, places, shown: *const u8, length| {
        loom_label_lay(text.id, shown, length, ask, marked, std::ptr::null(), 0, std::ptr::null(), 0,
                       rows, 1, spot, places, run, 3, std::ptr::null_mut(), 0)
    };
    let none = std::ptr::null();
    let cut = lay(row, 3, none, 0);
    assert_eq!((cut.laid, cut.lines, cut.glyphs, cut.short), (true, 1, 2, false));
    assert!(!lay(std::ptr::null_mut(), 3, none, 0).laid);
    let short = lay(row, 1, none, 0);
    assert_eq!((short.short, short.glyphs), (true, 2));
    assert!(!lay(row, 3, row.cast_const().cast(), 1).laid);
    assert_eq!((rows[0].cut_start, rows[0].cut_end, rows[0].width, rows[0].logical), (1, 2, 8., 1));
    assert_eq!((placed[1].style, placed[1].token, runs[0].location), (1, true, 0));
    assert!(loom_bridge_free(text.id) && loom_bridge_free(mark.id));
}

#[cfg(test)]
#[test]
fn loom_label_lay_places_the_prefix_but_only_returns_glyphs_for_new_lines() {
    let text = held(&[10.; 5], "a");
    let ask = label::Ask {
        start: 2, above: 1, length: -1, width: 75., height: 15., spacing: 1., natural: true,
        cuts_only_when_text_remains: true, keeps_widest_line: true, ..Default::default()
    };
    let mut rows = [label::Row::default(); 2];
    rows[0] = label::Row { length: 2, width: 20., contains_rtl: true, ..Default::default() };
    let (mut placed, mut runs) = ([Placed::default(); 3], [Run::default(); 3]);
    let mut lay = |rows: &mut [label::Row]| {
        loom_label_lay(text.id, std::ptr::null(), 0, ask, labels::Marked::default(), std::ptr::null(), 0, std::ptr::null(), 0,
                       rows.as_mut_ptr(), rows.len(), placed.as_mut_ptr(), placed.len(), runs.as_mut_ptr(), runs.len(),
                       std::ptr::null_mut(), 0)
    };
    assert!(!lay(&mut []).laid);
    let found = lay(&mut rows);
    assert!(found.laid && !found.short);
    assert_eq!((found.width, found.height, found.lines, found.glyphs), (30., 32., 1, 3));
    assert_eq!((rows[0].length, rows[0].x, rows[0].y), (2, 10., 13.));
    assert_eq!((rows[1].location, rows[1].length, rows[1].x, rows[1].y), (2, 3, 0., 29.));
    assert!(loom_bridge_free(text.id));
}

#[cfg(test)]
#[test]
fn loom_label_lay_flows_a_text_with_blocks_and_answers_its_boxes() {
    let text = held(&[10.; 5], "a");
    let options = block_layout::Options { length: 5, width: 35., line_height: 20., spacing: 2., ..Default::default() };
    let blocks = [block_layout::Block { start: 0, length: 2, padding: 4., ..Default::default() }];
    let ask = label::Ask { length: -1, width: 35., ..Default::default() };
    let (mut rows, mut placed, mut runs) = ([label::Row::default(); 5], [Placed::default(); 5], [Run::default(); 5]);
    let mut boxes = [block_layout::Backdrop::default(); 1];
    let mut lay = |blocks: *const block_layout::Block, boxes: *mut block_layout::Backdrop, room| {
        loom_label_lay(text.id, std::ptr::null(), 0, ask, labels::Marked::default(), &options, 1, blocks, 1,
                       rows.as_mut_ptr(), 5, placed.as_mut_ptr(), 5, runs.as_mut_ptr(), 5, boxes, room)
    };
    let short = lay(blocks.as_ptr(), std::ptr::null_mut(), 0);
    assert_eq!((short.laid, short.short, short.lines, short.boxes), (true, true, 3, 1));
    assert!(!lay(std::ptr::null(), boxes.as_mut_ptr(), 1).laid);
    assert!(!lay(blocks.as_ptr(), blocks.as_ptr().cast_mut().cast(), 1).laid);
    assert!(!lay(blocks.as_ptr(), boxes.as_mut_ptr(), 1).short);
    assert_eq!(rows.map(|row| (row.location, row.length, row.x, row.boxed))[..2], [(0, 2, 8., true), (2, 2, 0., false)]);
    assert_eq!((boxes[0].start, boxes[0].length, short.box_width), (0, 2, 28.));
    assert!(loom_bridge_free(text.id));
}

#[cfg(test)]
#[test]
fn loom_label_refuses_a_freed_or_foreign_text() {
    let text = held(&[5.], "a");
    let other = crate::keep(|_| 0, || Some(7u32)).id;
    let (mut row, mut placed, mut runs) = (label::Row::default(), [Placed::default(); 1], [Run::default(); 1]);
    assert_eq!(held_line(text.id, 0, 1, &mut row, &mut placed, &mut runs).glyphs, 1);
    assert!(loom_bridge_free(text.id));
    assert!(!loom_bridge_free(text.id));
    let next = held(&[9.], "a");
    assert!(next.id != text.id);
    for id in [text.id, other, 0, u64::MAX] {
        row = label::Row::default();
        assert!(!held_line(id, 0, 1, &mut row, &mut placed, &mut runs).laid);
        let ask = label::Ask { length: -1, width: 100., ..Default::default() };
        let lay = loom_label_lay(id, std::ptr::null(), 0, ask, labels::Marked::default(), std::ptr::null(), 0, std::ptr::null(), 0,
                                 &mut row, 1, placed.as_mut_ptr(), 1, runs.as_mut_ptr(), 1,
                                 std::ptr::null_mut(), 0);
        assert_eq!((lay.laid, lay.lines, row.length), (false, 0, 0));
    }
    assert!(loom_bridge_free(next.id) && loom_bridge_free(other));
}

#[cfg(test)]
#[test]
fn a_label_shapes_each_run_with_its_own_face_and_finds_its_reading_directions() {
    let faces = [
        labels::Face {
            size: 10.,
            family: 4,
            features: 4,
            monospaced: true,
            ..Default::default()
        },
        labels::Face {
            size: 20.,
            monospaced: true,
            ..Default::default()
        },
    ];
    let spans = [
        label::Span { end: 3, style: 0 },
        label::Span { end: 4, style: 1 },
        label::Span { end: 5, style: 2 },
        label::Span { end: 6, style: 3 },
    ];
    let looks = [
        label::Look::default(),
        label::Look {
            font: 1,
            ..Default::default()
        },
        label::Look {
            font: 1,
            kern: 3.,
            ..Default::default()
        },
        label::Look {
            attached: true,
            width: 30.,
            ..Default::default()
        },
    ];
    let text = opened(
        "ab \u{5d0}\u{5d1}\u{fffc}",
        "Facetnum",
        &faces,
        &spans,
        &looks,
    );
    let (mut row, mut placed, mut runs) = (
        label::Row::default(),
        [Placed::default(); 6],
        [Run::default(); 6],
    );
    assert_eq!(
        held_line(text.id, 0, 6, &mut row, &mut placed, &mut runs).glyphs,
        6
    );
    assert_eq!(
        placed.map(|glyph| (glyph.location, glyph.advance)),
        [(0, 6.2), (1, 6.2), (2, 6.2), (4, 15.4), (3, 12.4), (5, 30.)]
    );
    assert!(row.contains_rtl && loom_bridge_free(text.id));
    for names in ["Face", "Facetnu", ""] {
        assert_eq!(opened("ab", names, &faces, &spans, &looks).id, 0, "{names}");
    }
    assert_eq!(
        opened("ab", "Fac\u{e9}num", &faces[..1], &spans, &looks).id,
        0
    );
}

#[cfg(test)]
#[test]
fn a_label_shapes_a_part_of_a_run_again_from_the_text_it_is_lent() {
    let word = "a\u{1f468}\u{200d}\u{1f469}b";
    let faces = [labels::Face {
        size: 10.,
        monospaced: true,
        ..Default::default()
    }];
    let spans = [
        label::Span { end: 4, style: 0 },
        label::Span { end: 7, style: 1 },
    ];
    let text = opened(word, "", &faces, &spans, &[label::Look::default(); 2]);
    let (mut rows, mut placed, mut runs) = (
        [label::Row::default(); 1],
        [Placed::default(); 7],
        [Run::default(); 7],
    );
    let mut lay = |start, length, text_lent: &[u8]| {
        let ask = label::Ask {
            start,
            length,
            ..Default::default()
        };
        let laid = loom_label_lay(
            text.id,
            text_lent.as_ptr(),
            text_lent.len(),
            ask,
            labels::Marked::default(),
            std::ptr::null(),
            0,
            std::ptr::null(),
            0,
            rows.as_mut_ptr(),
            1,
            placed.as_mut_ptr(),
            7,
            runs.as_mut_ptr(),
            7,
            std::ptr::null_mut(),
            0,
        );
        let shown = placed[..laid.glyphs.min(7)]
            .iter()
            .map(|glyph| (glyph.location, glyph.length, glyph.style, glyph.advance))
            .collect::<Vec<_>>();
        (laid.laid, shown)
    };
    assert_eq!(
        lay(0, 7, b""),
        (true, vec![(0, 1, 0, 6.2), (1, 5, 0, 10.), (6, 1, 1, 6.2)])
    );
    for lent in [&b""[..], "a\u{1f468}".as_bytes(), &[0xff; 11]] {
        assert!(!lay(0, 5, lent).0);
    }
    assert_eq!(
        lay(0, 5, word.as_bytes()),
        (true, vec![(0, 1, 0, 6.2), (1, 3, 0, 10.), (4, 1, 1, 6.2)])
    );
    assert_eq!(lay(0, 5, b""), lay(0, 5, word.as_bytes()));
    assert!(loom_bridge_free(text.id));
}

#[cfg(test)]
#[test]
fn loom_label_open_refuses_missing_storage() {
    let faces = [labels::Face::default()];
    let (spans, looks) = ([label::Span { end: 1, style: 0 }], [label::Look::default()]);
    let open = |text: *const u8, faces: *const labels::Face| {
        loom_label_open(
            text,
            1,
            std::ptr::null(),
            0,
            faces,
            1,
            spans.as_ptr(),
            1,
            looks.as_ptr(),
            1,
        )
    };
    assert_eq!(open(std::ptr::null(), faces.as_ptr()), REFUSED_ANSWER);
    assert_eq!(open(b"\t".as_ptr(), std::ptr::null()), REFUSED_ANSWER);
    assert_eq!(open(b"\xff".as_ptr(), faces.as_ptr()).id, 0);
    let tagged = [labels::Face { features: 3, ..labels::Face::default() }];
    assert!(labels::fonts(&tagged, "a\0b").is_none() && labels::fonts(&tagged, "abc").is_some());
    let text = open(b"\t".as_ptr(), faces.as_ptr());
    assert!(text.id != 0 && crate::find::<label::Label>(text.id).unwrap().tabs());
    let (mut row, mut placed, mut runs) = (label::Row::default(), [Placed::default()], [Run::default()]);
    assert_eq!(held_line(text.id, 0, 2, &mut row, &mut placed, &mut runs).glyphs, 1);
    assert!(loom_bridge_free(text.id));
}

use crate::navigation as nav;

control_calls! {
    fn loom_editor_follow(positions:text_tools::EditorPositions,operation:text_tools::EditorOp,range:loom_runtime::controls::text_checking::Span,clause:loom_runtime::controls::text_checking::Span,
        count:isize,length:isize,original:isize,external:bool) -> text_tools::EditorPositions = positions,
        positions.update(operation,range,clause,count,length,original,external);
}

use loom_render::text::{editor::{self, HOST}, line_fit};

numbers!(isize line_fit::Shaped line_fit::Reading);

control_calls! {
    fn loom_label_open(text:*const u8, length:usize, names:*const u8, size:usize, faces:*const labels::Face, count:usize,
                       spans:*const label::Span, span_count:usize, looks:*const label::Look, look_count:usize)
        -> LoomBridgeAnswer = FAILED_ANSWER, {
        lend_optional(text, length, |text| lend_optional(names, size, |names| lend_optional(faces, count, |faces| {
            lend_optional(spans, span_count, |spans| lend_optional(looks, look_count, |looks| crate::keep(|_| 0, || {
                let (text, host) = (std::str::from_utf8(text?).ok()?, HOST.get());
                let (units, breaks) = (text.encode_utf16().collect::<Vec<_>>(), host.map(|host| (host.breaks)(text)));
                let readings = host.map_or_else(|| editor::readings(text), |host| (host.readings)(text));
                let fonts = labels::fonts(faces?, std::str::from_utf8(names?).ok()?)?;
                label::Label::open(label::Source {
                    units: &units, spans: spans?, looks: looks?, fonts, breaks: breaks.as_deref(), readings: &readings,
                })
            })))
        })))
    };
}

use crate::find_text;

use loom_render::word_dust::{HostedWord as DustWord, native as dust_native};
const _: () = assert!(size_of::<DustWord>() == 8 * size_of::<u64>());
numbers!(ControlRect DustWord);

use loom_motion::menu as placement;

control_calls! {
    fn loom_menu_place(place: placement::Place, min: f64, max: f64, screen_width: f64, screen_height: f64, overlay: bool, limits: *const f64, count: usize) -> placement::Placed = placement::Placed::default(), {
        if count > 200_000 { return placement::Placed::default(); }
        lend(limits, count, |data| menu::place(place, min, max, screen_width, screen_height, overlay, data.unwrap_or_default()))
    };
}

control_calls! {
}

control_calls! {
    fn loom_nav_frame(input:nav::Layout) -> nav::PageFrame = nav::PageFrame::default(), input.frame();
    fn loom_nav_advance(swipe:nav::SwipeUpdate,event:u64,x:f64,y:f64,time:f64,inverted:bool,rtl:bool,width:f64,flings:bool) -> nav::SwipeUpdate = nav::SwipeUpdate::default(), nav::advance(swipe,event,x,y,time,inverted,rtl,width,flings);
}

control_calls! {
    fn loom_editor_target(id:u64,name:*const c_char,length:usize,pose:crate::text_editor::Pose,moving:bool,height:f64,
        windows:bool,mac:bool,start:isize,span:usize,query:crate::text_editor::Query) -> crate::text_editor::Target = Default::default(),
        shown_string(name.cast(), length, |name| {
            if query.request != loom_runtime::controls::history::request::TARGET { return Some(query.decide(id, name, pose)); }
            let words = if start < 0 {
                loom_render::text::editor::Words::Dictionary(crate::page::interaction::field_rules(None).words)
            } else {
                let start = start as usize;
                loom_render::text::editor::Words::Edges(start..start.checked_add(span)?)
            };
            crate::text_editor::target(id, name, pose, moving.then_some(height), windows, mac, words)
                .map(|pose| crate::text_editor::Target { pose, ..Default::default() })
        }).unwrap_or_default();
    fn loom_editor_hit(id:u64,x:f64,y:f64,touch:crate::text_editor::Touch) -> crate::text_editor::Pointed = Default::default(), crate::text_editor::hit(id,x,y,touch);
    fn loom_editor_wheel(id:u64,event:scroll::EditorViewport) -> scroll::EditorScroll = Default::default(),
        crate::text_editor::edit(id, |editor| editor.wheel.update(event));
}

numbers!(scroll::PathFrame);
#[unsafe(no_mangle)]
extern "C" fn loom_path_run(stops:*const f64,length:usize,base:f64,times:*const f64,offsets:*const f64,count:usize,origin:f64,out:*mut scroll::PathFrame,capacity:usize)->scroll::PathRun {
    guard(scroll::PathRun::default(), || {
        let mut run=scroll::PathRun::default();
        if length>5_242_880 || count>1_048_576 || capacity>5_242_880 {return run;}
        let status=change((stops,length),(times,count),(offsets,count),(out,capacity),|stops,times,offsets,output|{
            let Some(result)=scroll::path_run(stops,base,times,offsets,origin,output) else{return false;};
            run=result;
            true
        });
        if status==DONE {run} else {scroll::PathRun::default()}
    })
}

control_calls! {
    fn loom_paging_handle(id:u64,copy:bool,phase:u64,momentum:u64,dx:f64,dy:f64,time:f64,inverted:bool,answer:u8,frame:scroll::PagingFrame) -> scroll::PagingStep = Default::default(), scroll::paging_handle(id,copy,phase,momentum,dx,dy,time,inverted,answer,frame);
}

numbers!(find_text::Line);

#[unsafe(no_mangle)]
extern "C" fn loom_selection_lines(input:*const find_text::Line,count:usize,width:f64,join:f64,side:f64,top:f64,bottom:f64,output:*mut ControlRect) -> bool {
    guard(false, || {
        if count>1_048_576 || overlaps(input,count,output,count) {return false;}
        lend(input,count,|input|lend_written(output,count,|out|{
            let (Some(lines),Some(rects))=(input,out) else{return false;};
            find_text::line_rects(lines,rects,width,join,side,top,bottom);
            true
        }))
    })
}

numbers!(split::LoomSplitInsets);

control_calls! {
    fn loom_split_tell(id:u64,page:u64,host:split::LoomSplitHost,ask:split::LoomSplitAsk,panes:*const split::LoomSplitInsets,count:usize,
        tokens_changed:bool,names:*const u8,length:usize,sizes:*const usize,values:*const f64,token_count:usize) -> split::LoomSplitPlan = Default::default(), {
        let tokens = tokens_changed.then(|| lend(names, length, |names| lend(sizes, token_count, |sizes| {
            lend(values, token_count, |values| split::theme(names, sizes, values))
        })));
        lend(panes, count, |panes| split::tell(id, page, host, ask, panes, tokens))
    };
}

#[cfg(test)]
#[test]
fn warmed_2d_steps_do_not_grow_world_storage() {
    use loom_physics_2d::{
        admission::WorldDef, geometry::Geometry, math::V2, types::{BodyDef, BodyType, ShapeDef}, world::World,
    };
    let mut world = World::new(WorldDef::default());
    let ground = world.create_body(&BodyDef::new(BodyType::Static, V2::ZERO));
    let floor = Geometry::Box {
        half_width: 40., half_height: 0.5, center: V2::new(0., -0.5), angle: 0., radius: 0.,
    };
    assert!(world.add_shape(ground, &floor, &ShapeDef::default()) >= 0);
    for row in 0..10 {
        let count = 10 - row;
        for i in 0..count {
            let x = (i as f32 - (count - 1) as f32 / 2.) * 1.05;
            let id = world.create_body(&BodyDef::new(BodyType::Dynamic, V2::new(x, 0.5 + row as f32)));
            assert!(world.add_shape(id, &Geometry::rectangle(1., 1.), &ShapeDef::default()) >= 0);
        }
    }
    for _ in 0..5 { world.step(1. / 60., 4); }
    let before = world.memory_report();
    for step in 0..60 {
        world.step(1. / 60., 4);
        assert_eq!(world.memory_report(), before, "step {step}");
    }
}
