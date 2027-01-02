use super::motion_tests::test_document;
use loom_runtime::{
    access::AccessHost,
    controls::{Point, actions::Tap, batch::{Change, Input as Touch, TimedInput}},
    layout::{box_model::Size, engine::TextAnswer, page::{TextHost, TextItem}},
    model::{Frame, SlotId, Trust},
    page::{Page, Scroll, Surface},
    session::{Event, Input},
};

struct Host;

impl AccessHost for Host {}
impl TextHost for Host {
    fn text(&mut self, _: TextItem<'_>, _: f64) -> TextAnswer {
        TextAnswer { size: Size { width: 40., height: 10. }, reusable: true }
    }

    fn image(&mut self, _: &str) -> Size {
        Size::default()
    }
}

fn frame(x: f64, y: f64, width: f64, height: f64) -> Frame {
    Frame { x, y, width, height }
}

struct Shown {
    page: Page<'static>,
    surface: Surface,
}

fn open(source: &str) -> Shown {
    let surface = Surface { viewport: Size { width: 200., height: 200. }, ..Surface::default() };
    let page = Page::open_bytes(test_document(source).leak(), Trust::App, &[], &[], surface, &mut Host).unwrap();
    Shown { page, surface }
}

impl Shown {
    fn set(&mut self, slot: u32, value: Input<'_>) {
        self.page.step(&[Event::Set(SlotId(slot), value)], &[], self.surface, &mut Host).unwrap();
    }

    fn scroll(&mut self, name: &str, distance: f64) {
        let instance = self.named(name);
        self.page.step(&[], &[Scroll { instance, distance }], self.surface, &mut Host).unwrap();
    }

    fn named(&self, name: &str) -> u32 {
        self.page.named_instance(name).unwrap()
    }

    fn placed(&mut self, name: &str) -> Frame {
        self.page.unposed_frame(self.named(name)).unwrap()
    }

    fn hits(&mut self, x: f64, y: f64) -> Vec<(String, Point)> {
        let hits = self.page.transformed_hits_at(Point { x, y }, &[]).unwrap();
        let shown = self.page.snapshot().unwrap();
        hits.iter().map(|hit| {
            let element = shown.layout.element(hit.instance as usize).unwrap();
            (shown.layout.id(shown.session, element).to_string(), hit.point)
        }).filter(|(name, _)| !name.is_empty()).collect()
    }

    fn named_hits(&mut self, x: f64, y: f64) -> Vec<String> {
        self.hits(x, y).into_iter().map(|(name, _)| name).collect()
    }

    fn hit(&mut self, x: f64, y: f64) -> String {
        self.hits(x, y).first().map_or(String::new(), |(name, point)| format!("{name} {},{}", point.x, point.y))
    }

    fn click(&mut self, x: f64, y: f64) -> bool {
        let point = Point { x, y };
        let events = [Touch::ClickPress { point, clicks: 1 }, Touch::Release { point, window_local: None, cancelled: false }];
        let inputs = events.map(|event| TimedInput { time: 1., event });
        let tap = |_, local: Option<Point>, _| Tap { local: local.unwrap_or_default(), window: point, modifiers: 0 };
        let (_, changes) = self.page.step_inputs(&[], &inputs, self.surface, &mut Host, tap).unwrap();
        changes.iter().any(|change| matches!(change, Change::Activate { .. }))
    }

    fn state(&self) -> Vec<String> {
        let session = self.page.snapshot().unwrap().session;
        session.state().iter().map(|&value| session.values().text(value).unwrap()).collect()
    }

    fn follow(&mut self, offset: Option<f64>) {
        self.page.follow_other_page(Some(offset)).unwrap();
        self.page.step(&[], &[], self.surface, &mut Host).unwrap();
    }

    fn drawn(&mut self, name: &str) -> Frame {
        self.page.scroll_frame(self.named(name), None).unwrap().unwrap()
    }

    fn path_opacity(&self, name: &str) -> Option<f64> {
        let shown = self.page.snapshot().unwrap();
        let element = shown.layout.element(self.named(name) as usize).unwrap();
        shown.layout.mounted_scroll_path(element).and_then(|path| path.1)
    }
}

#[test]
fn frames_count_every_parent_and_its_scroll_offset() {
    let mut page = open(r#"
        ZStack(alignment: .topLeading) {
            ScrollView {
                VStack(spacing: 0) {
                    Rect().frame(width: 40, height: 60)
                    Rect().frame(width: 40, height: 300).id("row")
                }
            }.frame(width: 100, height: 100).margin(leading: 30, top: 20).id("scroll")
        }.frame(width: 200, height: 200).id("root")
    "#);
    let start = page.placed("row");
    assert_eq!(start.y, 80.);
    page.scroll("scroll", 25.);
    assert_eq!(page.placed("row"), Frame { y: 55., ..start });
    let middle = start.x + start.width / 2.;
    assert_eq!(page.named("root"), 0);
    assert_eq!(page.page.named_instance("missing"), None);
    assert_eq!(page.named_hits(middle, 60.), ["row", "scroll", "root"]);
    assert_eq!(page.named_hits(middle, 40.), ["scroll", "root"]);
}

#[test]
fn a_toggle_flips_its_binding_or_reports_the_new_value() {
    let mut page = open(r#"
        state on = false
        state wanted = false
        state taps = 0
        VStack(alignment: .leading, spacing: 0) {
            Toggle(isOn: $on).frame(width: 40, height: 40).onTap { taps += 1 }.id("own")
            Toggle(value: wanted).frame(width: 40, height: 40).onChange { wanted = newValue }.id("reports")
        }.frame(width: 200, height: 200, alignment: .topLeading)
    "#);
    for (name, state) in [("own", 0), ("reports", 1)] {
        let place = page.placed(name);
        for expected in ["true", "false"] {
            page.click(place.x + place.width / 2., place.y + place.height / 2.);
            assert_eq!(page.state()[state], expected, "{name}");
        }
    }
    assert_eq!(page.state()[2], "2");
}

#[test]
fn a_page_goes_on_when_a_branch_before_its_last_view_is_replaced() {
    let mut page = open(r#"
        state on = true
        VStack(alignment: .leading, spacing: 0) {
            Rect().frame(width: 40, height: 40).onTap { on.toggle() }
            if on { Rect().frame(width: 40, height: 40).opacity(0.5).id("on") } else { Rect().frame(width: 40, height: 40).id("off") }
            Spacer()
        }.frame(width: 200, height: 200, alignment: .topLeading)
    "#);
    for shown in ["off", "on", "off"] {
        assert!(page.click(20., 20.));
        assert_eq!(page.named_hits(20., 60.), [shown]);
    }
}

#[test]
fn a_button_works_after_a_branch_with_a_local_is_replaced() {
    let mut page = open(r#"
        state on = true
        state taps = 0
        VStack(spacing: 0) {
            Rect().frame(width: 40, height: 40).onTap { on.toggle() }.id("switch")
            if on {
                let name = str(taps)
                Text(name)
            } else {
                Text("Two")
                Text("Three")
            }
            Rect().frame(width: 40, height: 40).onTap { taps += 1 }.id("count")
        }
    "#);
    for taps in ["1", "2", "3"] {
        for name in ["switch", "count"] {
            let place = page.placed(name);
            page.click(place.x + 20., place.y + 20.);
        }
        assert_eq!(page.state()[1], taps);
    }
}

#[test]
fn a_click_reports_its_point_in_the_element_and_the_document() {
    let mut page = open(r#"
        state points = ""
        ZStack(alignment: .topLeading) {
            Rect().frame(width: 40, height: 40).margin(leading: 30, top: 50).onTap { points = "\(x) \(y) \(rootX) \(rootY)" }
        }.frame(width: 200, height: 200)
    "#);
    assert!(page.click(35., 62.));
    assert_eq!(page.state(), ["5 12 35 62"]);
}

#[test]
fn poses_shapes_and_escaping_children_decide_what_is_hit() {
    let mut page = open(r#"
        state down = 0
        ZStack(alignment: .topLeading) {
            Rect().frame(width: 40, height: 40).hitShape("circle").id("round")
            ZStack(alignment: .topLeading) { Rect().frame(width: 20, height: 20).offset(x: 0, y: down).id("inner") }
                .frame(width: 20, height: 20).margin(leading: 60).id("box")
        }.frame(width: 200, height: 200)
    "#);
    assert_eq!(page.hit(20., 20.), "round 20,20");
    assert_eq!(page.hit(2., 2.), "");
    assert_eq!(page.hit(70., 10.), "inner 10,10");
    page.set(0, Input::Int(100));
    assert_eq!(page.hit(70., 110.), "inner 10,10");
    assert_eq!(page.hit(70., 60.), "");
    assert_eq!(page.hit(70., 10.), "box 10,10");
}

#[test]
fn a_header_that_stays_at_the_top_takes_the_click_and_not_the_row_behind_it() {
    let mut page = open(r#"
        state taps = ""
        ScrollView {
            List(spacing: 0) {
                for i in range(12) key i { Rect().frame(width: 200, height: 40).sticky(i % 6 == 0).onTap { taps = taps + "\(i) " }.id("r\(i)") }
            }
        }.frame(width: 200, height: 200).id("list")
    "#);
    let mut scrolled = 0.;
    for (offset, expected) in [
        (0., ["r0", "r1", "r2"]), (90., ["r0", "r3", "r5"]), (210., ["r0", "r6", "r8"]), (250., ["r6", "r7", "r9"]), (0., ["r0", "r1", "r2"]),
    ] {
        page.scroll("list", offset - scrolled);
        scrolled = offset;
        let points = if offset == 0. { [10., 50., 110.] } else { [5., 50., 110.] };
        assert_eq!(points.map(|y| page.named_hits(10., y).swap_remove(0)), expected, "{offset}");
    }
    page.scroll("list", 90.);
    assert!(page.click(10., 20.));
    assert!(page.click(10., 45.));
    assert_eq!(page.state(), ["0 3 "]);
}

#[test]
fn a_busy_element_takes_the_click_without_acting() {
    let mut page = open(r#"
        state loading = true
        state taps = 0
        state behind = 0
        state on = false
        ZStack(alignment: .topLeading) {
            Rect().frame(width: 200, height: 200).onTap { behind += 1 }
            VStack(spacing: 0) {
                Rect().frame(width: 40, height: 40).onTap { taps += 1 }
                Toggle(isOn: $on).id("toggle")
            }.busy(loading)
            Rect().frame(width: 40, height: 40).margin(leading: 160).onTap { loading = false }
        }.frame(width: 200, height: 200)
    "#);
    let toggle = page.placed("toggle");
    let points = [(20., 20.), (toggle.x + toggle.width / 2., toggle.y + toggle.height / 2.)];
    for (x, y) in points {
        page.click(x, y);
    }
    assert_eq!(page.state(), ["true", "0", "0", "false"]);
    assert!(page.click(180., 20.));
    for (x, y) in points {
        page.click(x, y);
    }
    assert_eq!(page.state(), ["false", "1", "0", "true"]);
}

#[test]
fn an_element_hidden_by_its_own_click_takes_no_other() {
    let mut page = open(r#"
        state gone = false
        ZStack { Rect().fillWidth().fillHeight().onTap { gone = true } }.hidden(gone).frame(width: 200, height: 200)
    "#);
    assert!(page.click(20., 20.));
    assert_eq!(page.state(), ["true"]);
    assert!(!page.click(20., 20.));
}

#[test]
fn a_scroll_path_carries_the_view_and_everything_in_it() {
    let mut page = open(r#"
        ZStack(alignment: .topLeading) {
            ZStack(alignment: .topLeading) { Rect().frame(width: 20, height: 10).margin(leading: 10, top: 10).id("child") }.frame(width: 40, height: 40)
                .offset(x: 10, y: 100).scrollPath(offset: 0, at: [0, 200], x: [10, 50], y: [100, 0], scale: [1, 0.5], opacity: [1, 0.2]).id("view")
        }.frame(width: 200, height: 200)
    "#);
    for (offset, place, opacity) in [
        (None, frame(20., 110., 20., 10.), 1.), (Some(0.), frame(20., 110., 20., 10.), 1.), (Some(200.), frame(55., 5., 10., 5.), 0.2),
    ] {
        page.follow(offset);
        assert_eq!(page.drawn("child"), place, "{offset:?}");
        assert_eq!(page.path_opacity("view").unwrap_or(1.), opacity, "{offset:?}");
        assert_eq!(page.path_opacity("child"), None);
    }
}

#[test]
fn a_path_scales_before_the_own_pose_of_the_view_and_moves_after_it() {
    let mut page = open(r#"
        ZStack(alignment: .topLeading) {
            ZStack(alignment: .topLeading) { Rect().frame(width: 10, height: 10).id("child") }.frame(width: 40, height: 40)
                .scale(x: -1, y: 1).scrollPath(offset: 0, at: [0, 100], x: [0, 30], scale: [1, 0.5]).id("view")
        }.frame(width: 200, height: 200)
    "#);
    page.follow(Some(100.));
    assert_eq!(page.drawn("child"), frame(65., 0., 5., 5.));
}

fn hosted(source: &str) -> Vec<String> {
    let page = open(source);
    let shown = page.page.snapshot().unwrap();
    let name = |&instance: &u32| {
        let element = shown.layout.element(instance as usize).unwrap();
        shown.layout.id(shown.session, element).to_string()
    };
    shown.layout.platform_paint_order().iter().map(name).collect()
}

#[test]
fn hosted_views_follow_the_tree_and_their_depth() {
    let column = r#"VStack { Media("a").id("a"); HStack { Media("b").id("b") }; Media("c").id("c") }"#;
    assert_eq!(hosted(column), ["a", "b", "c"]);
    let depths = r#"
        ZStack {
            HStack { Media("a").id("a"); Media("b").id("b").zIndex(-1) }.zIndex(2)
            Media("c").id("c").zIndex(1)
            Media("d").id("d").zIndex(1)
            Media("e").id("e").zIndex(-3)
        }
    "#;
    assert_eq!(hosted(depths), ["e", "c", "d", "b", "a"]);
    assert!(hosted(r#"VStack { Text("nothing hosted") }"#).is_empty());
}

#[test]
fn the_depth_of_a_hosted_view_reaches_across_rows_that_draw_nothing() {
    let rows = r#"ZStack { for i in range(0, 3) key i { Media("m").id("m\(i)").zIndex([5, 0, 1][i]) }; Media("top").id("top").zIndex(2) }"#;
    assert_eq!(hosted(rows), ["m1", "m2", "top", "m0"]);
}

#[test]
fn drawing_modifiers_check_argument_counts_and_frame_rates() {
    use super::form_tests::compiled;
    use loom_compiler::Trust::App;
    for source in [
        r#"Text("a").glyphRange(1)"#,
        r#"Text("a").shader()"#,
        r#"Text("a").shader("x", speed: 2)"#,
        r#"Text("x").shader("shimmer", animated: true, fps: 0)"#,
        r#"Text("x").shader("shimmer", animated: true, fps: 500)"#,
    ] {
        assert!(compiled(source, App).is_err(), "{source}");
    }
}

#[test]
fn mosaic_accepts_user_arguments_but_independent_textures_require_app_trust() {
    use super::form_tests::compiled;
    use loom_compiler::Trust::{App, Untrusted, User};
    let noise = r#"MetalView("gradient", textures: [["noise": 7, "width": 4, "height": 4]])"#;
    for trust in [Untrusted, User] {
        assert!(compiled(noise, trust).is_err());
    }
    assert!(compiled(r#"MetalView("gradient", textures: [[:], [:], [:]])"#, App).is_err());
    compiled(r#"Rect().fill("red").layerEffect("mosaic", [4, 4], 0.08)"#, User).unwrap();
    compiled(r#"
        let starts = map(range(24), (i) => 0.1 + 0.02 * (i % 6) + 0.05 * floor(i / 6))
        Image("avatar").frame(width: 60, height: 42).cornerRadius(21).clip()
            .layerEffect("mosaic", [6, 4], 0.08, [2, 4], [0.5, 0.5], textures: [["values": starts, "width": 6, "height": 4]], animated: true)
    "#, App).unwrap();
}

#[test]
fn a_page_of_the_user_opens_with_every_picture_that_the_docs_allow() {
    let shape = "<rect width='9' height='9' fill='red'/>";
    let picture = |content: String| format!("Svg(\"<svg viewBox='0 0 9 9'>{content}</svg>\")");
    let gradient = |stops| {
        let stops = "<stop offset='1' stop-color='red'/>".repeat(stops);
        picture(format!("<linearGradient id='g'>{stops}</linearGradient><rect width='9' height='9' fill='url(#g)'/>"))
    };
    let shapes = |count| picture(shape.repeat(count));
    let groups = |depth| picture(format!("{}{shape}{}", "<g opacity='0.5'>".repeat(depth), "</g>".repeat(depth)));
    let surface = Surface { viewport: Size { width: 200., height: 200. }, ..Surface::default() };
    for (source, stranger) in [
        (gradient(32), true),
        (gradient(256), false),
        (shapes(2_000), true),
        (shapes(2_001), false),
        (groups(24), true),
        (groups(48), false),
    ] {
        let bytes: &[u8] = test_document(&source).leak();
        let mut pages = vec![];
        for (trust, opens) in [(Trust::App, true), (Trust::User, true), (Trust::Untrusted, stranger)] {
            let borrowed = Page::open_bytes(bytes, trust, &[], &[], surface, &mut Host);
            let owned = Page::open_owned(bytes, trust, &[], &[], surface, &mut Host);
            assert_eq!([borrowed.is_ok(), owned.is_ok()], [opens; 2], "{trust:?} {}", &source[..90]);
            pages.push(owned);
        }
    }
}
#[derive(Debug, PartialEq, Eq)]
struct KeyedListSlot {
    slot: u32,
    field: Option<String>,
    path: Option<Vec<String>>,
}

fn keyed_list_slots(source: &str) -> Vec<KeyedListSlot> {
    decoded_slots(&test_document(source))
}

fn decoded_slots(document: &[u8]) -> Vec<KeyedListSlot> {
    let answer = super::document::lists(0, document);
    assert_eq!(answer.state, crate::DONE);
    let bytes = crate::find::<Vec<u8>>(answer.id).unwrap();
    let mut input = bytes.as_slice();
    let count = read_u32(&mut input) as usize;
    let mut slots = Vec::with_capacity(count);
    for _ in 0..count {
        let slot = read_u32(&mut input);
        let field = read_optional_text(&mut input);
        let path = if read_u8(&mut input) == 0 {
            None
        } else {
            let count = read_u32(&mut input) as usize;
            Some((0..count).map(|_| read_text(&mut input)).collect())
        };
        slots.push(KeyedListSlot { slot, field, path });
    }
    assert!(input.is_empty(), "unread list response bytes: {input:?}");
    assert!(crate::free(answer.id));
    slots
}

fn read_u8(input: &mut &[u8]) -> u8 {
    let (&value, rest) = input.split_first().unwrap();
    *input = rest;
    value
}

fn read_u32(input: &mut &[u8]) -> u32 {
    let (value, rest) = input.split_at(4);
    *input = rest;
    u32::from_le_bytes(value.try_into().unwrap())
}

fn read_text(input: &mut &[u8]) -> String {
    let length = read_u32(input) as usize;
    let (value, rest) = input.split_at(length);
    *input = rest;
    String::from_utf8(value.to_vec()).unwrap()
}

fn read_optional_text(input: &mut &[u8]) -> Option<String> {
    (read_u8(input) != 0).then(|| read_text(input))
}

#[test]
fn document_keyed_list_slots_filter_invalid_sources_and_preserve_order() {
    let source = r#"
        state identityRows: [string] = []
        state fieldRows: [any] = []
        state pathRows: [any] = []
        state exprRows: [any] = []
        state box = ["rows": []]
        state wrappedRows: [any] = []
        state nonLazyRows: [any] = []
        state constRows: [any] = []
        state impureSlotRows: [any] = []
        state indexRows: [any] = []
        state conflictRows: [any] = []
        state sharedRows: [any] = []
        state prefix: string = "p"
        state show: bool = true

        VStack {
            List { for x in identityRows key x { Text(x) } }
            List { for x in fieldRows key x.id { Text(x.id) } }
            List { for x in pathRows key x.meta.inner.id { Text(x.meta.inner.id) } }
            List { for x in exprRows key x.a + ":" + x.b { Text(x.a) } }
            List { for x in box.rows key x.id { Text(x.id) } }
            List { if show { for x in wrappedRows key x.id { Text(x.id) } } }
            VStack { for x in nonLazyRows key x.id { Text(x.id) } }
            List { for x in constRows key "fixed" { Text(x.id) } }
            List { for x in impureSlotRows key prefix + x.id { Text(x.id) } }
            List { for x, i in indexRows key i { Text(x.id) } }
            List {
                for x in conflictRows key x.id { Text(x.id) }
                for x in conflictRows key x.other { Text(x.id) }
            }
            VStack { for x in sharedRows key x.id { Text(x.id) } }
            List { for x in sharedRows key x.id { Text(x.id) } }
        }
    "#;
    let slots = keyed_list_slots(source);
    assert_eq!(
        slots,
        [
            KeyedListSlot {
                slot: 0,
                field: None,
                path: Some(vec![])
            },
            KeyedListSlot {
                slot: 1,
                field: None,
                path: Some(vec!["id".into()])
            },
            KeyedListSlot {
                slot: 2,
                field: None,
                path: Some(vec!["meta".into(), "inner".into(), "id".into()])
            },
            KeyedListSlot {
                slot: 3,
                field: None,
                path: None
            },
            KeyedListSlot {
                slot: 4,
                field: Some("rows".into()),
                path: Some(vec!["id".into()])
            },
            KeyedListSlot {
                slot: 5,
                field: None,
                path: Some(vec!["id".into()])
            },
            KeyedListSlot {
                slot: 11,
                field: None,
                path: Some(vec!["id".into()])
            },
        ],
    );
}

#[test]
fn keyed_list_slots_in_lazy_lists_and_grids() {
    let source = include_str!("../../../../Tests/Fixtures/list-ops-slot-discovery.loom");
    let slots = keyed_list_slots(source);
    let slot = |slot, field: Option<&str>, path: Option<&[&str]>| KeyedListSlot {
        slot,
        field: field.map(str::to_owned),
        path: path.map(|names| names.iter().map(|&name| name.to_owned()).collect()),
    };
    assert_eq!(
        slots,
        [
            slot(1, None, Some(&["id"])),
            slot(2, Some("rows"), Some(&["id"])),
            slot(2, Some("nested"), Some(&["meta", "id"])),
            slot(2, Some("compound"), None),
            slot(2, Some("grid"), Some(&["id"])),
            slot(2, Some("horiz"), Some(&[])),
        ]
    );
    let paths = r#"
        state rows = []
        state keyed = []
        state nested = []
        state combined = []
        state fixed = []
        VStack {
            List { for x in rows key x { Text(x) } }
            List { for x in keyed key x.id { Text(x.id) } }
            List { for x in nested key x.a.b { Text(x.a.b) } }
            List { for x in combined key x.a + x.b { Text(x.a) } }
            List { for x in fixed key 1 { Text(x.id) } }
        }
    "#;
    assert_eq!(
        keyed_list_slots(paths),
        [
            slot(0, None, Some(&[])),
            slot(1, None, Some(&["id"])),
            slot(2, None, Some(&["a", "b"])),
            slot(3, None, None),
        ]
    );
    let grid = include_str!("../../../../Tests/Fixtures/list-ops-off-main-grid.loom");
    assert_eq!(keyed_list_slots(grid), [slot(0, Some("items"), Some(&["meta", "id"]))]);
    let compound = r#"
        state rows = []
        ScrollView {
            List(spacing: 0) {
                for row in rows key row.kind + ":" + row.id {
                    Text(row.title).frame(height: 40).fillWidth().id(row.kind + ":" + row.id)
                }
            }
        }.fillHeight()
    "#;
    assert_eq!(keyed_list_slots(compound), [slot(0, None, None)]);
}

#[test]
fn keyed_list_slots_for_anchored_sources() {
    use loom_compiler::libraries::{Libraries, Library};
    let mut libraries = Libraries::standard();
    libraries.declare(Library::from_json(
        r#"{"name":"testOffMain","functions":[{"name":"items","kind":"source"}]}"#,
    ).unwrap());
    let options = loom_compiler::Options {
        trust: loom_compiler::Trust::App,
        prelude: None,
        libraries: &libraries,
        resolver: None,
        source_id: None,
        lints: false,
        pixels: false,
    };
    for (anchor, spacing) in [("", "0"), ("", "4"), (".anchor(.bottom)", "0")] {
        let source = include_str!("../../../../Tests/Fixtures/list-ops-off-main-anchored.loom")
            .replace("__anchorMod__", anchor)
            .replace("__spacing__", spacing);
        let document = loom_compiler::compile(&source, &options).unwrap().document;
        let slots = decoded_slots(&document.encoded().unwrap());
        assert_eq!(slots, [KeyedListSlot { slot: 0, field: None, path: Some(vec!["id".into()]) }]);
    }
}
