use super::loom_editor_follow;
use loom_runtime::controls::text_drop::{self, Action, DragOffer, Offer, Transfer};
use loom_runtime::controls::text_checking::{NOT_FOUND, Span};
use crate::{text_editor::Pose, text_tools::{self, EditorPositions, editor_op::*, input}};

#[test]
fn only_a_place_within_the_dragged_text_is_inside() {
    let hover = |i| Offer::local(0).hover(i, text_tools::dragged(4, 3).as_ref(), true);
    let inside: Vec<usize> = (3..=8).filter(|&i| !hover(i).caret).collect();
    assert_eq!(inside, [5, 6]);
    assert_eq!(hover(5).action, Action::None);
    assert_eq!(hover(4).action, Action::Move);
    assert_eq!(hover(7).action, Action::Move);
    assert!(!Offer::local(0).hover(5, text_tools::dragged(-1, 0).as_ref(), true).caret);
    assert!(Offer::local(0).hover(5, text_tools::dragged(-1, 0).as_ref(), false).caret);
}

#[test]
fn text_moves_within_its_editor_and_is_copied_from_elsewhere() {
    let action = |copy, movable, generic, same| {
        let offer = Offer { copy, movable, generic };
        offer.hover(0, text_tools::dragged(4, 3).as_ref(), same).action
    };
    assert_eq!(action(true, true, false, true), Action::Move);
    assert_eq!(action(true, true, false, false), Action::Copy);
    assert_eq!(action(true, false, false, true), Action::Copy);
    assert_eq!(action(false, false, true, false), Action::Generic);
    assert_eq!(action(false, true, false, false), Action::None);
}

#[test]
fn a_drop_rechecks_the_source_after_unmarking_even_for_a_copy() {
    for moving in [false, true] {
        assert!(Transfer::new(1, text_tools::dragged(-1, 0), true, moving, 6).finished);
        assert!(Transfer::new(1, text_tools::dragged(4, 3), true, moving, 6).finished);
        let valid = Transfer::new(1, text_tools::dragged(4, 3), true, moving, 7);
        assert!(!valid.finished);
        assert_eq!(valid.erase, moving);
        assert_eq!(valid.grouped, moving);
    }
    let outside = Transfer::new(1, text_tools::dragged(-1, 0), false, false, 6);
    assert!(!outside.finished && !outside.erase && !outside.grouped);
}

#[test]
fn the_dragged_text_goes_away_only_when_it_was_moved() {
    assert!(text_drop::removed(text_tools::dragged(4, 3), true, 7).is_some());
    assert!(text_drop::removed(text_tools::dragged(4, 3), false, 7).is_none());
    assert!(text_drop::removed(text_tools::dragged(4, 3), true, 6).is_none());
}

#[test]
fn a_read_only_editor_offers_only_a_copy() {
    let offer = |copy, movable, delete| DragOffer {
        copy,
        movable,
        delete,
    };
    assert_eq!(text_drop::offer(true, true), offer(true, true, false));
    assert_eq!(text_drop::offer(false, true), offer(true, false, true));
    assert_eq!(text_drop::offer(true, false), offer(true, false, false));
    assert_eq!(text_drop::offer(false, false), offer(true, false, false));
}

#[test]
fn dragged_text_follows_edits_around_it_and_is_lost_when_edited() {
    let start = |location, length, delta| {
        use crate::text_editor::{edit, open};
        use text_drop::{Effect, Hit};
        let id = open(0, &[]).id;
        edit(id, |editor| {
            let hit = Hit { index: 5, in_selection: true, ..Default::default() };
            editor.pointer.down(&hit, 1, false, 4, 4..7);
        });
        let state = EditorPositions {
            dragged: Span::new(4, 3),
            tracking: id,
            replacement: Span::new(location, length),
            ..Default::default()
        };
        let next = loom_editor_follow(state, STORAGE, state.replacement, Span::default(), delta, 10, -1, false);
        assert_eq!(next.dragged.location != NOT_FOUND, next.tracking == id);
        let released = edit(id, |editor| Some(editor.pointer.up())).unwrap();
        assert!(crate::border::loom_bridge_free(id));
        if next.dragged.location == NOT_FOUND {
            assert_eq!(released, Effect::None);
            return -1;
        }
        let at = next.dragged.location as usize + 1;
        assert_eq!(released, Effect::Select { anchor: at, head: at, upstream: false });
        next.dragged.location
    };
    assert_eq!(start(0, 2, 2), 6);
    assert_eq!(start(1, 0, -2), 2);
    assert_eq!(start(4, 1, 1), 5);
    assert_eq!(start(7, 5, 5), 4);
    assert!(start(5, 1, 1) < 0);
    assert!(start(3, 1, -1) < 0);
}

#[test]
fn outside_changes_preserve_direction_and_only_collapse_overlapping_selections() {
    let state = EditorPositions { pose: Pose { anchor: 7, head: 3, ..Default::default() }, caret: 5, replacement: Span::new(4, 2), ..Default::default() };
    let inserted = loom_editor_follow(state, STORAGE, state.replacement, Span::default(), 2, 10, -1, true);
    assert_eq!((inserted.pose.anchor, inserted.pose.head, inserted.caret), (9, 3, 7));
    let replaced = loom_editor_follow(state, STORAGE, state.replacement, Span::default(), -1, 7, -1, true);
    assert_eq!((replaced.pose.anchor, replaced.pose.head, replaced.caret), (6, 6, 6));
    let caret = EditorPositions { pose: Pose { anchor: 5, head: 5, ..Default::default() }, ..state };
    assert_eq!(loom_editor_follow(caret, STORAGE, caret.replacement, Span::default(), -1, 7, -1, true).pose.head, 6);
}

#[test]
fn composition_keeps_edits_on_both_sides_and_discards_an_interior_insertion() {
    let state = EditorPositions { marked: Span::new(2, 3), saved: Span::new(2, 1), ..Default::default() };
    let insert = |at| loom_editor_follow(state, STORAGE, Span::new(at, 2), Span::default(), 2, 9, 5, true);
    let before = insert(2);
    assert_eq!(before.marked, Span::new(4, 3));
    assert_eq!(before.saved, Span::new(4, 1));
    assert_eq!(before.replacement, Span::new(2, 0));
    let after = insert(5);
    assert_eq!(after.marked, state.marked);
    assert_eq!(after.saved, state.saved);
    assert_eq!(after.replacement, Span::new(3, 0));
    assert!(!before.discard && !after.discard);
    assert!(insert(3).discard);
    assert_eq!(insert(3).marked.location, NOT_FOUND);
}

#[test]
fn a_service_needs_a_selection_to_send_and_an_editor_to_return() {
    assert!(!text_drop::service(None, None, true, true));
    assert!(text_drop::service(Some(true), None, true, false));
    assert!(!text_drop::service(Some(true), None, false, true));
    assert!(!text_drop::service(Some(false), None, true, true));
    assert!(text_drop::service(None, Some(true), false, true));
    assert!(!text_drop::service(None, Some(true), true, false));
    assert!(!text_drop::service(Some(true), Some(false), true, true));
    assert!(text_drop::service(Some(true), Some(true), true, true));
}

#[test]
fn japanese_chinese_and_korean_candidates_replace_the_mark_and_restore_the_saved_selection() {
    let none = Span::new(NOT_FOUND, 0);
    let original = EditorPositions { marked: none, pose: Pose { anchor: 1, head: 3, ..Default::default() }, ..Default::default() };
    for (preedit, candidate) in [("にほん", "日本"), ("zhong", "中"), ("ㅎ", "한")] {
        let typed = preedit.encode_utf16().count() as isize;
        let chosen = candidate.encode_utf16().count() as isize;
        let first = loom_editor_follow(original, MARK, none, Span::new(0, typed), typed, 4, -1, false);
        assert_eq!(first.input, input::START);
        assert_eq!(first.replacement, Span::new(1, 2));
        assert_eq!(first.marked, first.selection);
        let second = loom_editor_follow(first, MARK, none, Span::new(0, chosen), chosen, typed + 2, 4, false);
        assert_eq!(second.input, input::UPDATE);
        assert_eq!(second.replacement, first.marked);
        assert_eq!(second.selection, Span::new(1, chosen));
        let cancel = loom_editor_follow(second, MARK, none, none, 0, chosen + 2, 4, false);
        assert_eq!(cancel.input, input::RESTORE);
        assert_eq!((cancel.selection, cancel.marked), (first.saved, none));
        let commit = loom_editor_follow(second, INSERT, none, none, chosen, chosen + 2, 4, false);
        assert_eq!(commit.input, input::COMMIT);
        let done = loom_editor_follow(commit, UNMARK, none, none, 0, chosen + 2, 4, false);
        assert_eq!((done.replacement, done.changed), (first.saved, second.marked));
        assert_eq!(done.selection, Span::new(1 + chosen, 0));
    }
}

#[test]
fn empty_preedit_only_clears_a_real_replacement_without_a_composition() {
    let none = Span::new(NOT_FOUND, 0);
    let state = EditorPositions { marked: none, pose: Pose { anchor: 2, head: 2, ..Default::default() }, ..Default::default() };
    let change = |op, range, count| loom_editor_follow(state, op, range, none, count, 4, -1, false);
    assert_eq!(change(MARK, none, 0).input, input::NONE);
    assert_eq!(change(MARK, Span::new(2, 2), 0).input, input::CLEAR);
    assert_eq!(change(INSERT, none, 0).input, input::NONE);
    assert_eq!(change(INSERT, none, 1).input, input::TYPING);
    assert_eq!(change(INSERT, Span::new(2, 2), 0).input, input::TYPING);
}

#[test]
fn dead_key_commit_and_dictation_replacement_keep_utf16_positions() {
    let none = Span::new(NOT_FOUND, 0);
    let start = EditorPositions { marked: none, pose: Pose { anchor: 2, head: 2, ..Default::default() }, ..Default::default() };
    let accent = loom_editor_follow(start, MARK, none, Span::new(0, 1), 1, 2, -1, false);
    let combined = loom_editor_follow(accent, INSERT, none, none, 2, 3, 2, false);
    assert_eq!(combined.selection, Span::new(4, 0));
    let spoken = loom_editor_follow(combined, INSERT, Span::new(0, 4), none, 7, 4, 2, false);
    assert!(spoken.disjoint);
    assert_eq!(spoken.selection, Span::new(7, 0));
}

#[test]
fn preedit_preserves_the_column_and_dragging_back_preserves_the_wrap_side() {
    let state = EditorPositions {
        pose: Pose { anchor: 0, head: 0, has_goal: true, x: 181., ..Default::default() },
        marked: Span::new(NOT_FOUND, 0),
        ..Default::default()
    };
    let next = loom_editor_follow(state, MARK, state.marked, Span::new(1, 0), 1, 27, -1, false);
    assert!(next.pose.has_goal);
    assert_eq!(next.pose.x, 181.);
    assert_eq!(next.pose.head, 1);
    let mut pointer = text_drop::Pointer::default();
    let mut hit = text_drop::Hit { index: 3, upstream: true, ..Default::default() };
    pointer.down(&hit, 1, false, 0, 0..0);
    hit.upstream = false;
    assert_eq!(pointer.drag(&hit, false, 0.), text_drop::Effect::Select { anchor: 3, head: 3, upstream: true });
}
