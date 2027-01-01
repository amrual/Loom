#![forbid(unsafe_code)]

use crate::{LoomBridgeAnswer, bytes, find, keep};
use loom_render::context::{
    bitmap::{self, BitmapContext},
    codec::{Reader, Writer},
};
use std::sync::Mutex;

pub(crate) fn render(packet: &[u8]) -> LoomBridgeAnswer {
    let mut reader = Reader::new(packet);
    match reader.u8() {
        Some(0) => bytes(|| bitmap::render_packet(&mut reader)),
        Some(1) => bytes(|| query_state(&mut reader)),
        Some(2) => bytes(|| crate::picture_layer::context::batch(&mut reader)),
        Some(3) => match crate::picture_layer::draw_packet(&mut reader) {
            Some(()) => LoomBridgeAnswer::empty(crate::DONE),
            None => crate::REFUSED_ANSWER,
        },
        Some(4) => bytes(|| crate::picture_layer::host::finish(&mut reader)),
        _ => crate::REFUSED_ANSWER,
    }
}

fn query_state(reader: &mut Reader<'_>) -> Option<Vec<u8>> {
    let requested_id = reader.u64()?;
    let width = reader.u32()? as usize;
    let height = reader.u32()? as usize;
    let (handle_id, handle) = if requested_id == 0 {
        let ctx = BitmapContext::new(width, height, true, false)?;
        let answer = keep(|_: &Mutex<BitmapContext>| 0, || Some(Mutex::new(ctx)));
        if answer.state != crate::DONE || answer.id == 0 {
            return None;
        }
        (answer.id, find::<Mutex<BitmapContext>>(answer.id)?)
    } else {
        (requested_id, find::<Mutex<BitmapContext>>(requested_id)?)
    };
    let mut guard = handle.lock().ok()?;
    if bitmap::apply_ops(&mut guard, reader, &[]).is_none() {
        drop(guard);
        if requested_id == 0 {
            crate::free(handle_id);
        }
        return None;
    }
    let mut out = Writer::with_capacity(144);
    out.u64(handle_id);
    bitmap::write_query_state(&guard, &mut out);
    Some(out.into_bytes())
}
