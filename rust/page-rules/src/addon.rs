use loom_runtime::{document::ActionOp, model::TableRange};

use crate::page::{Page, Refusal, Verdict};

const UNSUPPORTED: &str = "Document uses unsupported views, timers or exceeds its complexity budget";
const OPERATIONS: u32 = 128;
const VALUE_BYTES: usize = 512 * 1024;

pub(crate) fn limits(page: &Page, background: bool) -> Verdict {
    let program = &page.document.program;
    let fits = page.document.vectors().is_empty()
        && program.actions.iter().all(|action| allowed(&program.operations, action.ops, background))
        && page.fits_value_budget(VALUE_BYTES);
    if fits { Ok(()) } else { Err(Refusal { over_budget: true, ..Refusal::page(UNSUPPORTED) }) }
}

fn allowed(all: &[ActionOp], range: TableRange, background: bool) -> bool {
    range.count <= OPERATIONS
        && range.slice(all).is_some_and(|ops| {
            ops.iter().all(|op| match *op {
                ActionOp::Timer(_, _, _, _, body) => !background && allowed(all, body, background),
                ActionOp::Animate(_, body) => allowed(all, body, background),
                ActionOp::If(_, yes, no) => allowed(all, yes, background) && allowed(all, no, background),
                _ => true,
            })
        })
}
