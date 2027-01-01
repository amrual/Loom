use super::*;
use loom_code_editor::{CodeEditor, EditorAnswer};
use loom_compiler::{Record, Value as Plain};
use loom_runtime::{controls::typing::Typed, host::Effect, session::packet, values::STRING_BYTES};

pub(super) fn editor(session: &Session<'_>) -> Option<Box<CodeEditor>> {
    let Some(Value::Record(meta)) = session.document().meta else { return None };
    let values = session.values();
    let (keys, fields) = values.record(meta).ok()?;
    let index = keys.iter().position(|&key| values.string(key).ok() == Some("codeEditor"))?;
    (session.trust() == Trust::App && fields[index] == Value::Bool(true)).then(Box::default)
}

pub(super) fn effects(live: &mut LivePage) -> Option<Option<Vec<u8>>> {
    match &mut live.code {
        Some(editor) => answered(&mut live.page, editor, std::mem::take(&mut live.code_told)).map(Some),
        None => Some(None),
    }
}

/// The code editor takes drafts of an input method, ranges and the undo of the menu itself.
pub(super) fn takes(live: &mut LivePage, input: &Typed<'_>) -> Option<()> {
    let editor = live.code.as_deref_mut()?;
    live.page.entry_frame()?;
    let answer = &mut EditorAnswer::default();
    match *input {
        Typed::Marked { text, start, end } => editor.compose(text, None, Some(start..end), answer),
        Typed::Replace { range: [from, to], text, marked } => {
            editor.compose(text, Some(from..to), marked.map(|[start, end]| start..end), answer);
        }
        Typed::Text(text) if editor.typing().1.is_some() => editor.compose(text, None, None, answer),
        Typed::Unmark => editor.keep_draft(answer),
        Typed::Key { letter: Some(name @ ("undo:" | "redo:")), .. } => editor.turn_back(name == "undo:", answer),
        Typed::Key { letter: Some(name), .. } if name.ends_with(':') && editor.perform(name, answer) => {}
        _ => return None,
    }
    let EditorAnswer { states, events } = std::mem::take(answer);
    let mut told = frame::Writer(std::mem::take(&mut live.code_told.1));
    live.code_told.0 += events.len();
    tell(&mut told, events, 128)?;
    live.code_told.1 = told.0;
    set(&mut live.page, states)
}

/// Whether a key belongs to the text of the search field. The search itself takes Return and Escape only.
pub(super) fn leaves_key(live: &mut LivePage, input: &Typed<'_>) -> bool {
    use loom_runtime::controls::input_keys::navigation;
    let Typed::Key { code, .. } = *input else { return false };
    live.code.is_some() && live.page.entry_frame().is_none() && !matches!(navigation(code), Some("return" | "escape"))
}

/// Which of the commands of the edit menu the code editor offers now.
pub(super) fn offered(live: &mut LivePage, selectors: [&str; 7]) -> Option<[bool; 7]> {
    live.code.as_ref()?;
    live.page.entry_frame()?;
    let rules = super::interaction::field_rules(super::interaction::TYPING.get());
    Some(selectors.map(|name| match (name, live.code.as_deref()) {
        ("undo:" | "redo:", Some(editor)) => editor.turns_back(name == "undo:"),
        ("delete:", _) => false,
        _ => live.page.entry_allows(name, &rules).ok().flatten() == Some(true),
    }))
}

/// What the text system of a Mac asks about the text of the code editor.
pub(super) fn asked(live: &mut LivePage, question: &[Input<'_>]) -> Option<Vec<u8>> {
    let editor = live.code.as_deref()?;
    let field = live.page.entry_frame()?;
    let mut w = frame::Writer(Vec::new());
    let place = |w: &mut frame::Writer, units: std::ops::Range<usize>| {
        let (units, rect) = editor.frame(units);
        w.floats(&[field.x + rect.min_x(), field.y + rect.min_y(), rect.width, rect.height])?;
        Some(units)
    };
    match *question {
        [] => {
            let (selection, draft) = editor.typing();
            let draft = draft.map_or([u32::MAX; 2], |draft| [draft.start as u32, draft.end as u32]);
            w.put(&live.page.focused_identity()?.0.to_le_bytes())?;
            for number in [0, 0, selection.start as u32, selection.end as u32, draft[0], draft[1], 0] {
                w.u32(number)?;
            }
            place(&mut w, selection)?;
        }
        [Input::List(_), Input::Text("substring"), start, end] => {
            let (units, text) = editor.part(integer(start)?..integer(end)?)?;
            w.count(units.start)?;
            w.count(units.len())?;
            w.string(&text)?;
        }
        [Input::List(_), Input::Text("bounds")] => drop(place(&mut w, editor.typing().0)?),
        [Input::List(_), Input::Text(name @ ("undo:" | "redo:"))] => w.byte(editor.turns_back(name == "undo:").into())?,
        [Input::List(_), start @ Input::Int(_), end] => {
            let units = place(&mut w, integer(start)?..integer(end)?)?;
            w.count(units.start)?;
            w.count(units.len())?;
        }
        [Input::List(_), x, y, Input::Null] => {
            let at = super::interaction::point(x, y)?;
            w.count(editor.unit_at(at.x - field.x, at.y - field.y))?;
        }
        _ => return None,
    }
    Some(w.0)
}

fn tell(out: &mut frame::Writer, events: Vec<(&str, Vec<Plain>)>, input: u8) -> Option<()> {
    for (name, args) in events {
        out.byte(3 | input)?;
        out.string(name)?;
        out.count(args.len())?;
        args.iter().try_for_each(|value| write(out, value))?;
    }
    Some(())
}

fn answered(page: &mut Page<'static>, editor: &mut CodeEditor, (mut count, told): (usize, Vec<u8>)) -> Option<Vec<u8>> {
    let mut out = frame::Writer([vec![0; 4], told].concat());
    for _ in 0..64 {
        let session = page.session();
        let values = session.values();
        let (mut answer, mut input) = (EditorAnswer::default(), 0);
        count += frame::effect_list(&mut out, session, true, |effect| {
            let Effect::Emit { name, args, direct, .. } = effect else { return false };
            let args: Option<Vec<_>> = args.iter().map(|&value| plain(values, value)).collect();
            let is_taken = values
                .string(*name)
                .ok()
                .zip(args)
                .is_some_and(|(name, args)| editor.receive(name, &args, &mut answer));
            input |= if is_taken && *direct { 128 } else { 0 };
            is_taken
        })?;
        count += answer.events.len();
        tell(&mut out, answer.events, input)?;
        if answer.states.is_empty() {
            out.0[..4].copy_from_slice(&u32::try_from(count).ok()?.to_le_bytes());
            return Some(out.0);
        }
        page.take_scroll_effects().ok()?;
        set(page, answer.states)?;
    }
    None
}

fn set(page: &mut Page<'static>, states: Vec<(&'static str, Plain)>) -> Option<()> {
    let fits = |value: &Plain| value.as_str().is_none_or(|text| text.len() <= STRING_BYTES);
    let (names, values): (Vec<_>, Vec<_>) = states.into_iter().filter(|(_, value)| fits(value)).unzip();
    let mut packed = frame::Writer(b"LPI1".to_vec());
    write(&mut packed, &Plain::list(values))?;
    let before = page.session().revision();
    packet::unpacked(&packed.0, usize::MAX, |values| {
        let document = page.session().document();
        let slot = |name| document.slots.iter().position(|slot| document.constants.string(slot.name) == Some(name));
        let events = names
            .iter()
            .zip(list(values)?)
            .map(|(name, &value)| Some(Event::Set(SlotId(slot(name)?.try_into().ok()?), value)));
        let events = events.collect::<Option<Vec<_>>>()?;
        page.with_session(|session| session.step(&events)).ok()
    })??;
    if page.begin_idle_effects(before) {
        super::effects::sync(page);
    }
    Some(())
}

fn plain(values: Values<'_>, value: Value) -> Option<Plain> {
    Some(match value {
        Value::Null => Plain::Null,
        Value::Bool(flag) => Plain::Bool(flag),
        Value::Int(number) => Plain::Int(number),
        Value::Double(number) => Plain::Double(number),
        Value::String(text) => Plain::string(values.string(text).ok()?),
        Value::List(items) => {
            Plain::list(values.list(items).ok()?.iter().map(|&item| plain(values, item)).collect::<Option<_>>()?)
        }
        Value::Record(record) => {
            let (keys, fields) = values.record(record).ok()?;
            let pairs = keys
                .iter()
                .zip(fields)
                .map(|(&key, &field)| Some((values.string(key).ok()?.into(), plain(values, field)?)));
            Plain::Record(Record::from_pairs(pairs.collect::<Option<Vec<_>>>()?))
        }
        Value::Spans(_) => return None,
    })
}

fn write(out: &mut frame::Writer, value: &Plain) -> Option<()> {
    match value {
        Plain::Null | Plain::LongList(_) => out.byte(0),
        Plain::Bool(flag) => out.byte(if *flag { 2 } else { 1 }),
        Plain::Int(number) => {
            out.byte(3)?;
            out.put(&number.to_le_bytes())
        }
        Plain::Double(number) => {
            out.byte(4)?;
            out.floats(&[*number])
        }
        Plain::String(text) => {
            out.byte(5)?;
            out.string(text)
        }
        Plain::List(items) => {
            out.byte(6)?;
            out.count(items.len())?;
            items.iter().try_for_each(|item| write(out, item))
        }
        Plain::Record(record) => {
            out.byte(7)?;
            out.count(record.len())?;
            record.iter().try_for_each(|(name, item)| {
                out.string(name)?;
                write(out, item)
            })
        }
    }
}
