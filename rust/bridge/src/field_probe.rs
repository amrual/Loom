use super::{super::{NO_RANGE, ShownRange}, code_text, field_rules, guard, lend};
use loom_runtime::controls::{characters::WordMap, field::TextEdit};

fn unit(edit: &TextEdit, cuts: &[usize], offset: usize, action: u32, forward: bool, windows: bool) -> Option<ShownRange> {
    let rules = field_rules(None);
    let mut words = WordMap::default();
    let at = edit.snapped(offset);
    words.update_with_breaks(&rules, edit.text(), |start, run| {
        let lo = cuts.partition_point(|&cut| cut <= start);
        let end = start + run.encode_utf16().count();
        std::borrow::Cow::Owned(cuts[lo..].iter().take_while(|&&cut| cut < end).map(|&cut| cut - start).collect())
    }).ok()?;
    let range = match action {
        4 => { let to = words.dictionary_step(edit, at, forward, windows); to..to }
        5 => words.double_click(at)?,
        _ => return None,
    };
    Some(ShownRange { start: range.start as isize, end: range.end as isize })
}

control_calls! {
    fn loom_field_unit(text:*const u8, size:usize, cuts:*const usize, count:usize, offset:usize, action:u32, forward:bool, windows:bool) -> ShownRange = NO_RANGE,
        lend(cuts, count, |cuts| code_text(text, size, NO_RANGE, |text| unit(&TextEdit::new(text, 0, false), cuts.unwrap_or_default(), offset, action, forward, windows).unwrap_or(NO_RANGE)));
}
