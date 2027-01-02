use super::{queries::query, stage::Stage};
use loom_runtime::{
    identity::InstanceId,
    layout::{rows::known, tree::NIL},
    model::SlotId,
    session::{Input, Input::{Bool, Double, Int, List, Null, Text}, ListOp},
};
use std::{collections::{BTreeMap, BTreeSet}, ops::Range};

const HEIGHT: f64 = 600.;

#[test]
fn lazy_margin_sets_the_settled_list_window() {
    use loom_runtime::{binary::DecodeProfile, document::decode, layout::{box_model::Size, page::PageLayout}, model::Trust, session::Session};
    for (meta, margin) in [("meta lazyMargin = 0.5", 0.5), ("", 1.5)] {
        let bytes = super::motion_tests::test_document(&format!(r#"{meta}
            ScrollView {{
                List(spacing: 0) {{
                    for i in range(200) key i {{ Rect().frame(height: 50).fillWidth() }}.rowHeight(50)
                }}
            }}.fillHeight()
        "#));
        let mut session = Session::open(decode(&bytes, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
        let mut layout = PageLayout::default();
        let size = Size { width: 300., height: 800. };
        let mut host = super::Measurements::default();
        layout.show(&mut session, &mut host, size).unwrap();
        layout.build_settled_rows();
        layout.show(&mut session, &mut host, size).unwrap();
        let (_, range) = session.instances().iter().find_map(|item| session.lazy_rows(item.identity)).unwrap();
        assert_eq!(range, 0..1 + (size.height * (1. + margin) / 50.) as u32, "{meta}");
    }
}

struct Built {
    index: usize,
    identity: InstanceId,
    top: f64,
    height: f64,
    is_drawn: bool,
}

impl Stage {
    fn list(&self) -> (usize, u32, InstanceId) {
        self.page(|live| {
            let session = live.page.session();
            let at = session.instances().iter().position(|item| session.lazy_rows(item.identity).is_some()).unwrap();
            (at, session.instances()[at].node.0, session.instances()[at].identity)
        })
    }

    #[track_caller]
    fn built(&self, context: &str) -> Vec<Built> {
        let (at, ..) = self.list();
        let offset = self.offset("scroll");
        self.page(|live| {
            let shown = live.page.snapshot().unwrap();
            let (layout, tree) = (shown.layout, &shown.layout.layout.tree);
            let list = layout.element(at).unwrap();
            let rows = tree.rows(list);
            let drawn: BTreeSet<_> = shown.display.drawing().unwrap().commands.iter().filter_map(|command| {
                std::iter::successors(Some(command.element), |&e| Some(tree.n(e).parent).filter(|&e| e != NIL)).find(|&e| tree.n(e).parent == list)
            }).collect();
            let mut built = vec![];
            for (index, &row) in rows.elements.iter().enumerate() {
                let (top, height) = (rows.offsets[index] - offset, known(rows.heights[index], rows.estimate));
                let is_seen = top < self.size[1] && top + height > 0.;
                if row == NIL {
                    assert!(!is_seen, "{context}: row {index} is on screen and is not built");
                    continue;
                }
                let view = std::iter::successors(Some(row), |&e| tree.children(e).first().copied()).find(|&e| !tree.n(e).kind.transparent()).unwrap();
                assert_eq!(tree.n(view).frame.y, rows.offsets[index], "{context}: row {index}");
                built.push(Built { index, identity: layout.identity(row), top, height, is_drawn: drawn.contains(&row) });
            }
            built
        })
    }

    #[track_caller]
    fn draws_what_is_in_sight(&self, context: &str) -> Vec<Built> {
        let built = self.built(context);
        for row in &built {
            assert!(row.is_drawn || row.top >= self.size[1] || row.top + row.height <= 0., "{context}: row {} is on screen and is not drawn", row.index);
        }
        built
    }

    fn scroll_by(&mut self, distance: f64) {
        self.scroll("scroll", self.offset("scroll") + distance);
        self.draw(self.time + 0.01, &[]);
    }

    fn change(&mut self, name: &str, value: Input<'_>) {
        self.draw(self.time + 0.01, &[(name, value)]);
    }
}

fn is_ahead(row: &Built) -> bool {
    row.top + row.height < -HEIGHT * 0.3 || row.top > HEIGHT * 1.3
}

type Record = Vec<(&'static str, Input<'static>)>;

fn station(id: i64, text: &'static str) -> Record {
    let title = format!("{} {id}", if id % 3 == 0 { "Station" } else { "Chat station" }).leak();
    vec![("id", Int(id)), ("title", Text(title)), ("text", Text(text)), ("height", Int(40 + id % 4 * 10))]
}

fn stations(count: i64) -> Stage {
    let mut stage = Stage::open(r#"
        meta lazyMargin = 1.5
        state query = ""
        state items = []
        ScrollView {
            List(spacing: 0) {
                for item in filter(items, i => query == "" || contains(i.title, query)) key item.id {
                    VStack(spacing: 2) {
                        Text(query == "" ? item.title : "\(query): \(item.title)")
                        Text(item.text)
                    }.frame(height: item.height).fillWidth().background("card").id("row\(item.id)")
                }
            }
        }.id("scroll")
    "#);
    stage.size = [320., HEIGHT];
    show(&mut stage, (0..count).map(|id| station(id, "Later tonight")).collect());
    stage
}

fn show(stage: &mut Stage, records: Vec<Record>) {
    let items: Vec<_> = records.iter().map(|record| Input::Record(record)).collect();
    stage.change("items", List(&items));
}

fn apply(stage: &Stage, ops: &[ListOp<'_>]) {
    assert!(stage.page(|live| live.page.with_session(|session| session.apply_list_ops(SlotId(1), None, ops)).unwrap()));
}

#[test]
fn a_moved_row_keeps_the_rows_that_are_ready_out_of_sight() {
    let mut stage = stations(300);
    stage.scroll_by(4_000.);
    let before = stage.draws_what_is_in_sight("before");
    let known: BTreeSet<_> = before.iter().map(|row| row.identity.0).collect();
    let ahead: BTreeSet<_> = before.iter().filter(|row| is_ahead(row)).map(|row| row.identity.0).collect();
    apply(&stage, &[ListOp::Move { key: Int(200), to: 0, from: Some(200) }]);
    stage.draw(stage.time + 0.01, &[]);
    let after: BTreeSet<_> = stage.draws_what_is_in_sight("after").iter().map(|row| row.identity.0).collect();
    assert!(ahead.len() > 20 && after.is_superset(&ahead));
    assert!(after.difference(&known).count() < 12);
}

#[test]
fn rows_out_of_sight_are_ready_after_a_filter_changes() {
    let mut stage = stations(300);
    for text in ["tation", "Station", ""] {
        stage.change("query", Text(text));
        stage.draws_what_is_in_sight(text);
        stage.scroll_by(HEIGHT * 2.);
        let ahead = stage.draws_what_is_in_sight(text).iter().filter(|row| is_ahead(row)).count();
        assert!(ahead > 10, "{text}: {ahead}");
    }
}

#[test]
fn rows_stand_and_are_drawn_at_their_offsets_after_random_updates() {
    for seed in 0..12_u64 {
        let mut state = seed;
        let mut below = |bound: i64| {
            state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (state >> 33) as i64 % bound
        };
        let mut stage = stations(160);
        let mut next = 1_000;
        for step in 0..40 {
            match below(7) {
                0 | 1 => stage.change("query", Text(["", "s", "tation", "Chat", "Station", "nothing"][below(6) as usize])),
                2 => {
                    next += 1;
                    let record = station(next, "Later tonight");
                    apply(&stage, &[ListOp::Insert { at: below(100), record: Input::Record(&record) }]);
                }
                3 => show(&mut stage, (0..below(199) + 1).map(|id| station(id, "Another round")).collect()),
                4 => stage.scroll_by((below(2_300) - 900) as f64),
                5 => (),
                _ => {
                    stage.scroll_by((below(600) - 300) as f64);
                    stage.change("query", Text(["", "s", "hat"][below(3) as usize]));
                }
            }
            stage.draw(stage.time + 0.01, &[]);
            stage.draws_what_is_in_sight(&format!("seed {seed} step {step}"));
        }
    }
}

struct Feed {
    stage: Stage,
    heights: Vec<f64>,
    posts: Vec<bool>,
}

impl Feed {
    fn open(heights: Vec<f64>, posts: usize, size: [f64; 2]) -> Self {
        let mut stage = Stage::open(r##"
            state rows = []
            ScrollView {
                List(spacing: 0) {
                    for row in rows key row.key {
                        if row.kind == "post" {
                            ZStack(alignment: .topLeading) {
                                Rect().fill(row.color).frame(height: row.height).fillWidth()
                            }.fillWidth().id("row_\(row.key)")
                        } else {
                            ZStack {}.frame(height: row.height).fillWidth().id("stub_\(row.key)")
                        }
                    }
                }.fillWidth()
            }.fillWidth().fillHeight().id("scroll")
        "##);
        stage.size = size;
        let posts = (0..heights.len()).map(|at| at < posts).collect();
        let mut feed = Self { stage, heights, posts };
        feed.show();
        feed
    }

    fn show(&mut self) {
        let records: Vec<_> = self.heights.iter().zip(&self.posts).zip(0..).map(|((&height, &post), at)| {
            [("key", Int(at)), ("kind", Text(if post { "post" } else { "stub" })), ("height", Double(height)), ("color", Text(if at % 2 == 0 { "#3366cc" } else { "#66cc33" }))]
        }).collect();
        let rows: Vec<_> = records.iter().map(|record| Input::Record(record)).collect();
        let heights: Vec<_> = self.heights.iter().map(|&height| Double(height)).collect();
        self.stage.ask(&[Text("rowHeights"), List(&[List(&[Int(self.stage.list().1.into()), List(&heights)])])]);
        self.stage.change("rows", List(&rows));
    }

    fn top(&self, row: usize) -> f64 {
        self.heights[..row].iter().sum()
    }

    fn post(&mut self, seen: Range<f64>) {
        for row in 0..self.heights.len() {
            let top = self.top(row);
            self.posts[row] |= top < seen.end && top + self.heights[row] > seen.start;
        }
    }

    #[track_caller]
    fn check(&self, context: &str) -> Vec<Built> {
        let built = self.stage.built(context);
        for row in &built {
            assert_eq!(row.height, self.heights[row.index], "{context}: {}", row.index);
            let is_seen = row.top < self.stage.size[1] && row.top + row.height > 0.;
            assert!(row.is_drawn == self.posts[row.index] || !is_seen, "{context}: {}", row.index);
        }
        built
    }

    fn glide(&mut self, target: f64, duration: f64, mut on_the_way: impl FnMut(&mut Self, i32)) {
        let start = self.stage.offset("scroll");
        for frame in 1..=20 {
            self.stage.scroll("scroll", start + (target - start) * f64::from(frame) / 20.);
            self.stage.draw(self.stage.time + duration / 20., &[]);
            on_the_way(self, frame);
            self.check(&format!("frame {frame}"));
        }
    }
}

#[test]
fn a_far_jump_lands_on_drawn_rows_when_they_arrive_on_the_way() {
    for landing in [792, 770, 640] {
        let mut state = 0x9e37_79b9_7f4a_7c15_u64;
        let heights = (0..800).map(|_| {
            state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            [96., 132., 203., 427., 473., 577., 160.][(state >> 33) as usize % 7]
        }).collect();
        let mut feed = Feed::open(heights, 12, [640., 708.]);
        let end = (feed.top(landing) - 12.).min(feed.top(800) - 708.);
        let start = end - 708. * 0.6;
        feed.post(start..start + 708.);
        feed.show();
        feed.stage.scroll("scroll", start);
        feed.stage.draw(feed.stage.time + 0.01, &[]);
        feed.check("start");
        feed.glide(end, 0.22, |feed, frame| {
            if frame == 1 {
                feed.post(start + 708. ..end + 708. + 600.);
                feed.show();
            }
        });
        assert_eq!(feed.stage.offset("scroll"), end, "{landing}");
        feed.stage.scroll_by(1.);
        feed.check("after one more point");
    }
}

#[test]
fn a_row_replaced_out_of_sight_is_drawn_when_it_comes_into_sight() {
    let mut feed = Feed::open(vec![144.; 400], 400, [400., 600.]);
    feed.stage.scroll("scroll", 3_100.);
    feed.stage.draw(feed.stage.time + 0.01, &[]);
    let row = |built: &[Built]| built.iter().find(|row| row.index == 27).map(|row| (row.top, row.is_drawn));
    assert_eq!(row(&feed.check("before")), Some((788., true)));
    feed.glide(2_950., 0.3, |feed, frame| {
        if frame == 1 || frame == 3 {
            feed.posts[27] = frame == 3;
            feed.show();
            let (top, is_drawn) = row(&feed.check("on the way")).unwrap();
            assert!(top > 600. && is_drawn == (frame == 3));
        }
    });
    for _ in 0..12 {
        feed.stage.scroll_by(40.);
        feed.check("scrolled");
    }
    assert_eq!(row(&feed.check("in sight")), Some((458., true)));
}

#[test]
fn a_reveal_finds_a_row_by_its_present_place_and_name() {
    let mut stage = Stage::open(&include_str!("../../../../Tests/Fixtures/platform-scroll-reveal.loom").replacen("\n}\n", "\n}.id(\"scroll\")\n", 1));
    stage.size = [347., 400.];
    let names: Vec<_> = (0..640).map(|key| format!("row-{key}")).collect();
    let mut rows: Vec<(i64, &str)> = names.iter().zip(0..).map(|(name, key)| (key, name.as_str())).collect();
    let show = |stage: &mut Stage, rows: &[(i64, &str)]| {
        let records: Vec<_> = rows.iter().map(|&(key, id)| [("key", Int(key)), ("id", Text(id))]).collect();
        let items: Vec<_> = records.iter().map(|record| Input::Record(record)).collect();
        stage.ask(&[Text("rowHeights"), List(&[List(&[Int(stage.list().1.into()), List(&[Double(40.); 640])])])]);
        stage.change("rows", List(&items));
    };
    let reveal = |stage: &mut Stage, name: &str| {
        let taken = query(stage.id, &[Text("revealRow"), Text(name), Double(1.), Bool(false), Bool(false)]);
        stage.draw(stage.time + 0.01, &[]);
        taken == Some(vec![1])
    };
    let is_built = |stage: &Stage, name: &str| stage.page(|live| live.page.named_instance(name)).is_some();
    show(&mut stage, &rows);
    assert!(!reveal(&mut stage, "absent-1") && !reveal(&mut stage, "absent-2"));
    rows.swap(160, 512);
    show(&mut stage, &rows);
    assert!(!is_built(&stage, "row-160"));
    assert!(reveal(&mut stage, "row-160"));
    assert_eq!(stage.offset("scroll"), 512. * 40. - 180.);
    assert!(!reveal(&mut stage, "absent-3") && !reveal(&mut stage, "absent-4"));
    rows[160] = (512, "updated-row");
    show(&mut stage, &rows);
    assert!(!reveal(&mut stage, "row-512"));
    assert!(!is_built(&stage, "updated-row"));
    assert!(reveal(&mut stage, "updated-row"));
    assert_eq!(stage.offset("scroll"), 160. * 40. - 180.);
    let list = stage.list().2;
    assert_eq!(stage.page(|live| live.page.session().lazy_rows(list).unwrap().0), 640);
}

#[test]
fn a_nested_row_returns_with_its_pictures_and_controls_after_a_live_resize() {
    let mut stage = Stage::open(r#"
        meta lazyMargin = 0
        state items = range(80)
        ScrollView {
            List(spacing: 0) {
                for i in items key i {
                    HStack {
                        Media("clip").frame(width: 10, height: 10)
                        Text("row \(i)").id("label\(i)")
                        for k in [1, 2] key k { Image("spot").frame(width: 6, height: 6).id("spot\(i)-\(k)") }
                        Toggle(value: false).id("switch\(i)")
                    }.frame(height: 40).fillWidth().id("row\(i)")
                }.rowHeight(40)
            }
        }.id("scroll")
    "#);
    stage.size = [320., 160.];
    stage.draw(0., &[]);
    let check = |stage: &Stage| {
        let row = stage.element("row1");
        let parts = ["label1", "spot1-1", "spot1-2", "switch1"].map(|name| stage.element(name));
        stage.page(|live| {
            let page = live.page.snapshot().unwrap();
            let commands = &page.display.drawing().unwrap().commands;
            for part in parts {
                let tree = &page.layout.layout.tree;
                let parent = |&element: &u32| Some(tree.n(element).parent).filter(|&e| e != NIL);
                assert!(std::iter::successors(Some(part), parent).any(|e| e == row));
                assert!(commands.iter().any(|command| command.element == part), "missing element {part}");
            }
        });
    };
    check(&stage);
    stage.scroll_by(1800.);
    assert!(stage.draws_what_is_in_sight("away").iter().all(|item| item.index != 1 || !item.is_drawn));
    stage.change("items", List(&super::stage::numbers(1..80)));
    stage.size[0] = 410.;
    stage.draw(0.1, &[]);
    assert!(stage.draws_what_is_in_sight("resized").iter().all(|item| item.index != 0 || !item.is_drawn));
    stage.size[1] = 40.;
    stage.scroll_by(-1800.);
    check(&stage);
    for width in [240., 320., 390.] {
        stage.size[0] = width;
        stage.draw(stage.time + 0.01, &[]);
        check(&stage);
        let rows = stage.draws_what_is_in_sight("back");
        assert!(rows.iter().any(|item| item.index == 0 && item.is_drawn));
        assert!(rows.iter().all(|item| item.index < 12));
    }
}
