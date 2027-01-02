//! What the host needs to know about a document before it reads any element, counted once when the page
//! opens. The bits are those of `loom_page.h`.

use loom_compiler::{NodeKind, PropKey};
use loom_runtime::{
    model::{Node, PropertyValue},
    session::Session,
};

pub(super) const WATCHES_CHANGES: u32 = 1 << 0;
const PAGES: u32 = 1 << 1;
const DECLINES_FOCUS: u32 = 1 << 2;
const LOADS_MORE: u32 = 1 << 3;
const BINDS_GEOMETRY: u32 = 1 << 4;
const BLOCKS_PAGING: u32 = 1 << 5;
const SWALLOWS_SCROLL: u32 = 1 << 6;
const HAS_DRAG_THRESHOLDS: u32 = 1 << 7;
const BUSY: u32 = 1 << 8;
const ALWAYS_BUSY: u32 = 1 << 9;
const HAS_TRANSITIONS: u32 = 1 << 10;
const HAS_OPACITY: u32 = 1 << 11;
const HAS_ADJUSTABLES: u32 = 1 << 12;
const HEARS_HOVER: u32 = 1 << 13;
const HEARS_SCRUB: u32 = 1 << 14;
const HEARS_PRESS: u32 = 1 << 15;
const TAKES_DROPS: u32 = 1 << 16;
const HEARS_PINCH: u32 = 1 << 17;
const HEARS_SCROLL: u32 = 1 << 18;
const HEARS_LOOK: u32 = 1 << 19;
const KEEPS_TIMERS: u32 = 1 << 20;

/// A pager property, which counts only on a horizontal scroll; no fact of the header.
const PAGER: u32 = 1 << 31;

/// The fact of each property key, looked up in one step: every opening passes over every property.
static BY_KEY: [u32; 512] = {
    let mut facts = [0; 512];
    facts[PropKey::ChangeOf as usize] = WATCHES_CHANGES;
    facts[PropKey::Pager as usize] = PAGER;
    facts[PropKey::TakesFocus as usize] = DECLINES_FOCUS;
    facts[PropKey::LoadMore as usize] = LOADS_MORE;
    facts[PropKey::ScrollBinding as usize] = BINDS_GEOMETRY;
    facts[PropKey::GeometryBinding as usize] = BINDS_GEOMETRY;
    facts[PropKey::BlocksPaging as usize] = BLOCKS_PAGING;
    facts[PropKey::SwallowsScroll as usize] = SWALLOWS_SCROLL;
    facts[PropKey::DragThreshold as usize] = HAS_DRAG_THRESHOLDS;
    facts[PropKey::Busy as usize] = BUSY;
    facts[PropKey::Transition as usize] = HAS_TRANSITIONS;
    facts[PropKey::Opacity as usize] = HAS_OPACITY;
    facts[PropKey::OnAccessibilityAdjust as usize] = HAS_ADJUSTABLES;
    facts[PropKey::OnHover as usize] = HEARS_HOVER;
    facts[PropKey::OnScrub as usize] = HEARS_SCRUB;
    facts[PropKey::OnPress as usize] = HEARS_PRESS;
    facts[PropKey::OnDrop as usize] = TAKES_DROPS;
    facts[PropKey::OnDropHover as usize] = TAKES_DROPS;
    facts[PropKey::OnMagnify as usize] = HEARS_PINCH;
    facts[PropKey::OnRotate as usize] = HEARS_PINCH;
    facts[PropKey::OnScroll as usize] = HEARS_SCROLL;
    facts[PropKey::OnLook as usize] = HEARS_LOOK;
    facts
};

pub(super) fn of(session: &Session<'_>) -> u32 {
    let (document, values) = (session.document(), session.values());
    let mut facts = if session.keeps_timers() { KEEPS_TIMERS } else { 0 };
    for property in &document.tree.properties {
        let fact = BY_KEY.get(usize::from(property.key)).copied().unwrap_or(0);
        if fact == BUSY
            && matches!(property.value, PropertyValue::Constant(value) if values.truth(value) == Ok(true))
        {
            facts |= ALWAYS_BUSY;
        }
        facts |= fact;
    }
    let pages = |node: &Node| {
        let own = node
            .properties
            .slice(&document.tree.properties)
            .unwrap_or_default();
        node.kind == NodeKind::Hscroll as u8
            && own
                .iter()
                .any(|property| property.key == PropKey::Pager as u16)
    };
    if facts & PAGER != 0 && document.tree.nodes.iter().any(pages) {
        facts |= PAGES;
    }
    facts & !PAGER
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::page::{
        app_tests::{measure, sent},
        host,
        motion_tests::test_document,
        open_with_facts,
    };
    use loom_runtime::session::Input::{Bool, Int, List, Null, Record, Text};

    fn opening(source: &str, trust: u32) -> crate::LoomPageOpening {
        let surface = [Int(0), Int(0), Int(0), Int(1), Int(1), Int(0), Null, Int(0)];
        let config = [
            List(&surface),
            List(&[]),
            List(&[]),
            Record(&[]),
            Null,
            Bool(true),
            Text("drawsPins"),
        ];
        let asker = host::Asker::new(1, measure);
        let opened = open_with_facts(
            Some(&test_document(source)),
            trust,
            Some(&sent("LPI1", &config)),
            asker,
        );
        assert_eq!(opened.answer.state, crate::DONE);
        assert!(crate::free(opened.answer.id));
        opened
    }

    fn facts(source: &str) -> u32 {
        opening(source, 2).facts
    }

    #[test]
    fn opening_returns_only_valid_margins_and_trusted_timer_retention() {
        let source = "meta lazyMargin = 0.125\nmeta keepsTimers = true\nRect()";
        let trusted = opening(source, 2);
        assert_eq!(trusted.lazy_margin, 0.125);
        assert_eq!(trusted.facts & KEEPS_TIMERS, KEEPS_TIMERS);
        let untrusted = opening(source, 0);
        assert_eq!(untrusted.lazy_margin, 0.125);
        assert_eq!(untrusted.facts & KEEPS_TIMERS, 0);
        assert_eq!(opening("meta lazyMargin = 0\nRect()", 2).lazy_margin, 0.0);
        assert_eq!(opening("meta lazyMargin = -1\nRect()", 2).lazy_margin, -1.0);
        assert_eq!(opening("Rect()", 2).lazy_margin, -1.0);
    }

    #[test]
    fn a_row_reports_dynamic_constant_and_absent_busy_modifiers() {
        use crate::page::{motion, motion_tests::compiled, stage::Stage};
        let row = r#"state taps = 0
state rowTaps = 0
state on = false
state pending = false
ZStack(alignment: .topLeading) {
    HStack {
        Text("Revoke").id("title")
        Spacer()
        Toggle(value: on).onTap { taps += 10 }.id("switch")
    }.frame(width: 300, height: 44).margin(leading: 20, top: 20).onTap { rowTaps += 1 }.busy(pending).id("row")
    Rect().frame(width: 32, height: 32).margin(leading: 20, top: 100).onTap { taps += 1 }.id("other")
}"#;
        let busy = |stage: &Stage| {
            let answer = motion(stage.id);
            let bytes = crate::find::<Vec<u8>>(answer.id).unwrap();
            assert!(crate::free(answer.id));
            bytes[0] & 2 != 0
        };
        for (modifier, expected) in [(".busy(pending)", BUSY), (".busy(true)", BUSY | ALWAYS_BUSY), ("", 0)] {
            let source = row.replace(".busy(pending)", modifier);
            let mut stage = Stage::open_document(&source, compiled(&source), 0);
            stage.size = [400., 300.];
            stage.draw(0., &[]);
            assert_eq!(stage.page(|live| of(live.page.session())) & (BUSY | ALWAYS_BUSY), expected);
            assert_eq!(busy(&stage), expected & ALWAYS_BUSY != 0);
            if expected == BUSY {
                for pending in [true, false] {
                    stage.draw(1., &[("pending", Bool(pending))]);
                    assert_eq!(busy(&stage), pending);
                }
            } else if expected & ALWAYS_BUSY != 0 {
                let at = stage.instance("row");
                stage.page(|live| {
                    let session = live.page.session();
                    let properties = session.instances()[at as usize].properties.slice(session.properties()).unwrap();
                    let flag = properties.iter().find(|p| p.key == PropKey::Busy as u16).unwrap();
                    assert!(session.values().truth(flag.value).unwrap());
                });
            }
        }
    }

    #[test]
    fn an_opening_tells_what_the_document_uses() {
        assert_eq!(facts(r#"Text("plain")"#), 0);
        assert_eq!(facts(r#"Text("a").opacity(0.5)"#), HAS_OPACITY);
        assert_eq!(facts(r#"Rect().blocksPaging()"#), BLOCKS_PAGING);
        assert_eq!(facts(r#"Rect().swallowsScroll()"#), SWALLOWS_SCROLL);
        assert_eq!(facts(r#"Text("a").busy(true)"#), BUSY | ALWAYS_BUSY);
        assert_eq!(facts("state wait = false\nText(\"a\").busy(wait)"), BUSY);
        assert_eq!(
            facts("state n = 0\nText(\"a\").onHover() { n = 1 }.onPress() { n = 2 }"),
            HEARS_HOVER | HEARS_PRESS
        );
        assert_eq!(facts(r#"Pager { Text("a") }"#), PAGES);
    }
}
