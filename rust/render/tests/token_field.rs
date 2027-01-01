use loom_render::{
    Frame,
    page_text::tokens,
    token_field::{Chip, Colors, Drawing, TokenField, View},
};

fn chip(part: u32, x: f64, y: f64) -> Chip {
    Chip {
        id: i64::from(part),
        part,
        block: part + 100,
        frame: Frame {
            x,
            y,
            width: 62.,
            height: 22.,
        },
        label: [9., 16.],
        clear: 41.,
        failed: false,
    }
}

fn view(time: f64) -> View {
    View {
        time,
        bounds: Frame {
            width: 340.,
            height: 82.,
            ..Frame::default()
        },
        colors: Colors {
            accent: 1,
            selected: 2,
            red: 3,
            selected_red: 4,
            text: 5,
            clear: 6,
        },
        ..View::default()
    }
}

fn drawings(field: &TokenField, time: f64) -> Vec<Drawing> {
    field.visible(view(time)).collect()
}

#[test]
fn first_frame_is_at_rest_with_the_label_and_clear_mark_inside_the_chip() {
    let mut field = TokenField::default();
    let first = chip(1, 5., 4.);
    field.update(&[first], 340., 0., false);
    assert!(!field.moving());
    let shown = drawings(&field, 0.);
    assert_eq!(shown.len(), 1);
    let item = shown[0];
    assert_eq!(item.frame, first.frame);
    assert_eq!(item.fill, 1);
    assert_eq!(item.line.tint, Some(5));
    assert_eq!((item.line.x, item.line.baseline), (14., 20.));
    assert_eq!(
        item.clear,
        Frame {
            x: 46.,
            y: 8.5,
            width: 13.,
            height: 13.
        }
    );
}

#[test]
fn duplicate_ids_share_failure_but_selection_belongs_to_one_part() {
    let mut field = TokenField::default();
    let mut chips = [chip(1, 5., 4.), chip(2, 72., 4.)];
    chips[1].id = 1;
    let selected = View {
        selected: Some((1, 2)),
        ..view(1.)
    };
    for (failed, inks) in [(false, [1, 2]), (true, [3, 4]), (false, [1, 2])] {
        for item in &mut chips {
            item.failed = failed;
        }
        field.update(&chips, 340., 1., true);
        assert_eq!(
            field.visible(selected).map(|d| d.fill).collect::<Vec<_>>(),
            inks
        );
    }
}

#[test]
fn interrupted_travel_and_removal_start_where_the_label_was_visible() {
    let mut field = TokenField::default();
    let a = chip(1, 139., 30.);
    let b = chip(1, 5., 4.);
    field.update(&[a], 340., 0., false);
    field.update(&[b], 340., 1., false);
    assert_eq!(drawings(&field, 1.)[0].frame, a.frame);
    let midway = drawings(&field, 1.07)[0];
    assert!(midway.frame.x > 5. && midway.frame.x < 139.);
    assert!(midway.frame.y > 4. && midway.frame.y < 30.);
    field.update(&[a], 340., 1.07, false);
    assert_eq!(drawings(&field, 1.07)[0].frame, midway.frame);
    let before = drawings(&field, 1.12)[0];
    field.update(&[], 340., 1.12, false);
    assert_eq!(drawings(&field, 1.12)[0].frame, before.frame);
    let leaving = drawings(&field, 1.22)[0];
    assert!(leaving.line.scale < 1. && leaving.line.opacity < 1.);
    assert_eq!(leaving.line.block, a.block);
    assert!(field.advance(1.33));
    assert!(!field.moving());
    assert_eq!(field.blocks().count(), 0);
}

#[test]
fn a_new_chip_pops_about_its_center_and_a_departing_one_is_painted_first() {
    let mut field = TokenField::default();
    field.update(&[chip(1, 5., 4.)], 340., 0., false);
    field.update(&[chip(2, 5., 4.)], 340., 1., false);
    let frame = drawings(&field, 1.05);
    assert_eq!(
        frame.iter().map(|d| d.line.block).collect::<Vec<_>>(),
        [101, 102]
    );
    assert!(frame[1].line.scale > 0.6 && frame[1].line.scale < 1.);
    for d in frame {
        assert!((d.frame.x + d.frame.width / 2. - 36.).abs() < 1e-8);
        assert!((d.frame.y + d.frame.height / 2. - 15.).abs() < 1e-8);
        assert!((d.clear.width / d.frame.width - 13. / 62.).abs() < 1e-8);
    }
    field.advance(2.);
    assert!(!field.moving());
    assert_eq!(drawings(&field, 2.).len(), 1);
}

#[test]
fn failure_shakes_once_and_clearing_it_stops_the_shake() {
    let mut field = TokenField::default();
    let item = chip(1, 5., 4.);
    let failed = Chip {
        failed: true,
        ..item
    };
    field.update(&[item], 340., 0., false);
    field.update(&[failed], 340., 1., false);
    assert_eq!(drawings(&field, 1.)[0].frame.x, 2.);
    field.update(&[failed], 340., 1.04, false);
    assert!((drawings(&field, 1.04)[0].frame.x - 8.).abs() < 1e-9);
    field.advance(1.33);
    assert!(!field.moving());
    field.update(&[item], 340., 2., false);
    field.update(&[failed], 340., 3., false);
    assert!(field.moving());
    field.update(&[item], 340., 3.01, false);
    assert_eq!(drawings(&field, 3.01)[0].frame.x, 5.);
    assert!(!field.moving());
}

#[test]
fn removing_the_last_failed_chip_clears_its_marker_while_the_label_fades() {
    let mut field = TokenField::default();
    let item = Chip {
        failed: true,
        ..chip(1, 5., 4.)
    };
    field.update(&[item], 340., 0., false);
    field.update(&[], 340., 0.04, false);
    let shown = drawings(&field, 0.04);
    assert_eq!(shown.len(), 1);
    assert_eq!(shown[0].fill, 1);
    assert_eq!(shown[0].frame, item.frame);
    assert_eq!(field.blocks().collect::<Vec<_>>(), [item.block]);
    assert!(field.advance(0.25));
    assert_eq!(field.blocks().count(), 0);
}

#[test]
fn reduced_motion_slides_and_fades_without_scaling_or_shaking() {
    let mut field = TokenField::default();
    field.update(&[chip(1, 5., 4.), chip(3, 72., 4.)], 340., 0., true);
    let failed = Chip {
        failed: true,
        ..chip(2, 5., 4.)
    };
    field.update(&[failed, chip(1, 72., 4.)], 340., 1., true);
    let frame = drawings(&field, 1.1);
    assert_eq!(frame.len(), 3);
    assert!(frame.iter().all(|d| d.line.scale == 1.));
    assert_eq!(frame[1].frame.x, 5.);
    assert!((0.0..1.0).contains(&frame[1].line.opacity));
    assert!((5.0..72.0).contains(&frame[2].frame.x));
    field.advance(1.21);
    assert!(!field.moving());
}

#[test]
fn changing_width_lands_immediately_even_during_a_move() {
    let mut field = TokenField::default();
    field.update(&[chip(1, 5., 4.)], 340., 0., false);
    field.update(&[chip(1, 72., 4.)], 340., 1., false);
    let target = chip(1, 5., 30.);
    field.update(&[target], 130., 1.05, false);
    assert_eq!(drawings(&field, 1.05)[0].frame, target.frame);
    assert!(!field.moving());
}

#[test]
fn empty_then_one_then_a_hundred_chips_only_emit_the_scrolled_rows() {
    let mut field = TokenField::default();
    field.update(&[], 145., 0., false);
    assert_eq!(field.visible(view(0.)).count(), 0);
    field.update(&[chip(1, 5., 4.)], 145., 1., false);
    assert_eq!(field.visible(view(1.)).count(), 0);
    assert_eq!(field.visible(view(1.1)).count(), 1);
    let flow = tokens::flow(&[62.; 100], 145., false);
    let chips: Vec<_> = flow
        .origins
        .iter()
        .enumerate()
        .map(|(i, at)| chip(i as u32 + 1, at.x, at.y))
        .collect();
    field.update(&chips, 145., 2., false);
    field.advance(3.);
    let mut viewport = view(3.);
    viewport.bounds.height = 30.;
    viewport.origin[1] = -26. * 48.;
    let rows: Vec<_> = field.visible(viewport).map(|d| d.line.block).collect();
    assert_eq!(rows, [197, 198]);
    viewport.origin[1] -= 10.;
    assert_eq!(field.visible(viewport).count(), 4);
}

#[test]
fn a_mirrored_title_and_clear_mark_move_with_their_parent() {
    let mut field = TokenField::default();
    let mirrored = Chip {
        label: [25., 16.],
        clear: 8.,
        ..chip(1, 273., 4.)
    };
    field.update(&[mirrored], 340., 0., false);
    let parent = View {
        origin: [3., 6.],
        ..view(0.)
    };
    let item = field.visible(parent).next().unwrap();
    assert_eq!(item.frame.x, 276.);
    assert_eq!(item.line.x, 301.);
    assert_eq!(item.clear.x, 284.);
    assert_eq!(item.clear.y, 14.5);
}

#[path = "desktop_input/mod.rs"]
#[allow(dead_code)]
mod desktop_input;

#[test]
fn a_native_token_field_stops_shaking_when_validation_clears() {
    use loom_runtime::{page::Surface, layout::box_model::Size, session::Input};
    let mut screen = desktop_input::Screen::open(
        r#"state text = ""
state failed = []
TokenField("To", text: $text, tokens: [["id": 1, "title": "Alice"]], failed: failed).id("people")"#,
        Surface { viewport: Size { width: 300., height: 100. }, ..Surface::default() },
    );
    screen.page.set_native_loops();
    screen.page.set_scene_only(true);
    screen.surface.resources += 1;
    screen.frame_at(1.);
    let instance = screen.page.named_instance("people").unwrap();
    let sample = |screen: &desktop_input::Screen| {
        let page = screen.page.snapshot().unwrap();
        let field = page.display.drawing().expect("native scene").token_field(instance).expect("native token field");
        assert_eq!(field.chips.len(), 1);
        (field.chips[0].failed, field.chips[0].shake.is_some())
    };
    assert_eq!(sample(&screen), (false, false));
    screen.frame_at(2.);
    screen.set("failed", Input::List(&[Input::Int(1)]));
    assert_eq!(sample(&screen), (true, true));
    screen.frame_at(2.01);
    screen.set("failed", Input::List(&[]));
    assert_eq!(sample(&screen), (false, false));
}

#[test]
fn people_removed_one_after_another_leave_from_their_places_in_both_directions() {
    use loom_runtime::{layout::box_model::Size, page::Surface};
    let people = [(1, "Alice"), (2, "Bob"), (3, "Christopher"), (4, "Dora")].map(|(id, title)| format!(r#"["id": {id}, "title": "{title}"]"#));
    let open = |people: &[String], right_to_left: bool| {
        let source = format!(
            r#"state text = ""
state people = [{}]
on remove() {{ people = filter(people, p => p.id != people[0].id) }}
TokenField("To", text: $text, tokens: people).id("people").frame(width: 200, height: 140)"#,
            people.join(", ")
        );
        let mut screen = desktop_input::Screen::open(&source, Surface { viewport: Size { width: 200., height: 140. }, right_to_left, ..Surface::default() });
        screen.page.set_native_loops();
        screen.page.set_scene_only(true);
        screen.surface.resources += 1;
        screen.frame_at(1.);
        screen
    };
    let chips = |screen: &desktop_input::Screen| {
        let page = screen.page.snapshot().unwrap();
        let instance = screen.page.named_instance("people").unwrap();
        page.display.drawing().unwrap().token_field(instance).unwrap().chips.clone()
    };
    let places = |screen: &desktop_input::Screen| chips(screen).into_iter().map(|chip| (chip.id, chip.leaving, chip.frame)).collect::<Vec<_>>();
    let shown = [false, true].map(|right_to_left| {
        let mut screen = open(&people, right_to_left);
        let all = places(&screen);
        screen.frame_at(2.);
        screen.send("remove", &[]);
        screen.settle();
        let first = places(&screen);
        assert_eq!(first[0], (1, true, all[0].2), "{right_to_left}");
        assert_eq!(first[1..], places(&open(&people[1..], right_to_left)), "{right_to_left}");
        screen.frame_at(2.07);
        screen.send("remove", &[]);
        screen.settle();
        let second = places(&screen);
        assert_eq!(second[..2], [(1, true, all[0].2), (2, true, first[1].2)], "{right_to_left}");
        assert_eq!(second[2..], places(&open(&people[2..], right_to_left)), "{right_to_left}");
        assert!(chips(&screen).iter().all(|chip| chip.pose.is_some()), "{right_to_left}");
        screen.frame_at(4.);
        screen.surface.resources += 1;
        screen.frame_at(4.1);
        let rest = chips(&screen);
        assert_eq!(places(&screen), second[2..], "{right_to_left}");
        assert!(rest.iter().all(|chip| chip.pose.is_none()), "{right_to_left}");
        second
    });
    assert_eq!(shown[0], shown[1]);
}

#[test]
fn a_token_field_is_as_high_as_the_rows_of_its_titles() {
    use loom_runtime::{layout::box_model::Size, page::Surface};
    for (titles, height) in [
        (&["Ann"][..], 30.),
        (&["Ann", "Christopher"], 56.),
        (&["\\n\\n\\n\\n\\n\\n\\nBob\\n\\n\\n\\n\\n"], 30.),
        (&["", "Ann"], 30.),
        (&["Christopher", "Alexander", "Christina", "Theodore", "Ann"], 108.),
    ] {
        let people = titles.iter().enumerate().map(|(id, title)| format!(r#"["id": {id}, "title": "{title}"]"#)).collect::<Vec<_>>().join(", ");
        let source = format!(r#"state text = ""
VStack {{ TokenField("To", text: $text, tokens: [{people}]).id("people").frame(width: 220) }}"#);
        let surface = Surface { viewport: Size { width: 220., height: 200. }, ..Surface::default() };
        let screen = desktop_input::Screen::open(&source, surface);
        let instance = screen.page.named_instance("people").unwrap();
        let shot = screen.page.snapshot().unwrap();
        let state = shot.layout.token_state(instance).unwrap();
        assert_eq!([state.size.height, state.content.min(108.)], [height; 2], "{titles:?}");
    }
}

fn token_page(field: &str, viewport: [f64; 2]) -> desktop_input::Screen {
    use loom_runtime::{layout::box_model::Size, page::Surface};
    let source = format!(r#"state text = ""
state log = ""
VStack(spacing: 0, alignment: .leading) {{ {field}.id("people").onRemove {{ emit("remove", id) }}
Spacer() }}"#);
    let [width, height] = viewport;
    desktop_input::Screen::open(&source, Surface { viewport: Size { width, height }, accessibility: true, ..Surface::default() })
}

fn token_chips(screen: &desktop_input::Screen) -> Vec<loom_runtime::model::Frame> {
    let shot = screen.page.snapshot().unwrap();
    let instance = screen.page.named_instance("people").unwrap();
    shot.layout.token_state(instance).unwrap().chips.iter().map(|chip| chip.frame).collect()
}

#[test]
fn padding_wider_than_a_token_field_keeps_its_rows() {
    let screen = token_page(r#"TokenField("Find", text: $text, tokens: ["P1", "P2", "P3"]).padding(20).frame(width: 20)"#, [300., 200.]);
    assert_eq!(token_chips(&screen).iter().map(|frame| frame.y).collect::<Vec<_>>(), [24., 50., 76.]);
}

#[test]
fn unusual_tokens_stay_within_their_field() {
    use loom_runtime::{access::Role, controls::{Point, batch::Input as Touch}};
    let mut screen = token_page(r#"TokenField("Find", text: $text, tokens: ["One", ["name": "Two\nlines"], ["id": "x", "title": 5], 7]).frame(width: 20)"#, [300., 200.]);
    let instance = screen.page.named_instance("people").unwrap();
    let titles: Vec<_> = screen.page.snapshot().unwrap().layout.token_state(instance).unwrap().chips.iter().map(|chip| chip.title.to_owned()).collect();
    assert_eq!(titles, ["One", "Two lines", "5", "7"]);
    let row = screen.page.snapshot().unwrap().access.iter().position(|node| node.role == Role::Tokens).unwrap();
    let seen = screen.page.token_frames(row as u32, &mut desktop_input::Host).unwrap().unwrap().tokens;
    assert_eq!(seen.len(), 4);
    assert!(seen.iter().all(|frame| frame.x + frame.width <= 20.), "{seen:?}");
    let first = screen.page.control_frame(instance).unwrap();
    let point = Point { x: first.x + seen[0].x + 1., y: first.y + seen[0].y + seen[0].height / 2. };
    screen.input(&[Touch::ClickPress { point, clicks: 1 }]);
    screen.input(&[Touch::Release { point, window_local: Some(point), cancelled: false }]);
    screen.input(&[Touch::Key("backspace")]);
    assert_eq!(screen.take(), ["remove 0"]);
}

#[test]
fn tokens_come_from_records_and_plain_values() {
    use loom_runtime::{controls::tokens, layout::box_model::Size, page::Surface, model::Value};
    for (tokens, expected) in [
        (r#"[["id": 7, "title": "Ann"], ["name": "Bob"], "Cid"]"#, &[(7, "Ann"), (1, "Bob"), (2, "Cid")][..]),
        (r#"[["id": 7, "title": "Ann\nMarie"], ["id": 7, "name": "Bob"], "Cid", [:]]"#, &[(7, "Ann\nMarie"), (7, "Bob"), (2, "Cid"), (3, "")]),
        ("null", &[]),
    ] {
        let source = format!("state text = \"\"\nstate people = {tokens}\nTokenField(\"To\", text: $text, tokens: people).id(\"people\")");
        let screen = desktop_input::Screen::open(&source, Surface { viewport: Size { width: 300., height: 200. }, ..Surface::default() });
        let shot = screen.page.snapshot().unwrap();
        let values = shot.session.values();
        let steps = shot.session.instances()[screen.page.named_instance("people").unwrap() as usize].properties.slice(shot.session.properties()).unwrap()
            .iter().rev().find(|p| p.key == 65 && p.action.is_none()).map_or(Value::Null, |p| p.value);
        let read = tokens::read(values, steps).unwrap().map(|token| {
            let token = token.unwrap();
            (token.id, values.text(token.title).unwrap().to_string())
        }).collect::<Vec<_>>();
        assert_eq!(read.iter().map(|(id, title)| (*id, title.as_str())).collect::<Vec<_>>(), expected, "{source}");
    }
}

#[test]
fn a_held_token_clear_is_cancelled_when_its_field_becomes_unavailable() {
    use loom_runtime::{controls::{Point, batch::Input as Touch}, layout::box_model::Size, page::Surface, session::Input};
    for (field, parent, sibling, cancels) in [
        (".hidden(off)", "", "", true),
        ("", ".hidden(off)", "", true),
        (".disabled(off)", "", "", true),
        (".busy(off)", "", "", true),
        ("", ".busy(off)", "", true),
        ("", ".disabled(off)", "", false),
        ("", "", "Rect().frame(width: 1, height: 1).hidden(off)", false),
        ("", "", "Rect().frame(width: 1, height: 1).busy(off)", false),
    ] {
        let source = format!(r#"state text = ""
state off = false
ZStack {{ {sibling}
    VStack(spacing: 0) {{ TokenField("To", text: $text, tokens: [["id": 1, "title": "Alice"]]).id("people").frame(width: 200, height: 100){field}.onRemove {{ emit("remove", id) }} }}{parent} }}"#);
        for right_to_left in [false, true] {
            let mut screen = desktop_input::Screen::open(&source, Surface { viewport: Size { width: 200., height: 100. }, right_to_left, ..Surface::default() });
            screen.page.set_native_loops();
            screen.page.set_scene_only(true);
            screen.surface.resources += 1;
            screen.frame_at(1.);
            let point = {
                let instance = screen.page.named_instance("people").unwrap();
                let shot = screen.page.snapshot().unwrap();
                let token = &shot.layout.token_state(instance).unwrap().chips[0];
                Point { x: token.frame.x + token.frame.width - 14.5, y: token.frame.y + 11. }
            };
            screen.input(&[Touch::Press { point }]);
            screen.set("off", Input::Bool(true));
            screen.frame_at(1.1);
            screen.set("off", Input::Bool(false));
            screen.frame_at(1.2);
            let release = Touch::Release { point, window_local: Some(point), cancelled: false };
            screen.input(&[release]);
            if cancels {
                assert_eq!(screen.take(), Vec::<String>::new(), "stale clear: {field}/{parent}, rtl={right_to_left}");
                screen.input(&[Touch::Press { point }, release]);
            }
            assert_eq!(screen.take(), ["remove 1"], "clear: {field}/{parent}/{sibling}, rtl={right_to_left}");
        }
    }
}
