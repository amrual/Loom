use super::{NativePage, answer_pages};
use loom_bridge::{Environment, Frame, Input, Opening, Trust, View};
use std::cell::Cell;

thread_local! {
    pub(super) static LAYOUTS: Cell<usize> = const { Cell::new(0) };
}

pub(super) struct Page {
    id: u64,
    view: View,
    native: NativePage,
}

impl Drop for Page {
    fn drop(&mut self) {
        assert!(loom_bridge::loom_bridge_free(self.id));
    }
}

impl Page {
    fn open(source: &str) -> Self {
        Self::open_with_appearance(source, false)
    }

    fn open_with_appearance(source: &str, is_dark: bool) -> Self {
        Self::open_sized(source, [220., 120.], is_dark)
    }

    pub(super) fn open_sized(source: &str, size: [f64; 2], is_dark: bool) -> Self {
        crate::desktop::text::tests::install_bundled();
        answer_pages();
        let options = loom_compiler::Options {
            trust: loom_compiler::Trust::App,
            prelude: None,
            libraries: &loom_compiler::libraries::Libraries::standard(),
            resolver: None,
            source_id: None,
            lints: false,
            pixels: false,
        };
        let bytes = loom_compiler::compile(source, &options)
            .unwrap()
            .document
            .encoded()
            .unwrap();
        let view = View {
            size,
            scale: 1.,
            now: 0.,
            is_dark,
            is_right_to_left: false,
            is_fixture: false,
            is_capturing: false,
            is_active: true,
            is_key: true,
            reduces_transparency: false,
            blurs: false,
            is_spoken: true,
            reduces_motion: true,
            forbids_selection: false,
        };
        let (id, _) = loom_bridge::open_page(Opening {
            bytes: &bytes,
            trust: Trust::App,
            state: &[],
            functions: &[],
            environment: Environment::new(&[], &[]).unwrap(),
            view,
            sounds: None,
            fonts: &[],
        })
        .unwrap();
        let page = Self {
            id,
            view,
            native: NativePage::default(),
        };
        page.render();
        page
    }

    fn render(&self) {
        self.view.with(|settings| {
            loom_bridge::command_page(
                self.id,
                &[Input::Text("render"), settings, Input::List(&[])],
            )
            .unwrap();
        });
    }

    pub(super) fn paint(&mut self) {
        loom_bridge::with_page_snapshot(self.id, |snapshot| {
            self.native.shot_scene(&snapshot).unwrap();
        })
        .unwrap();
    }

    fn link(&self) -> Frame {
        let [width, height] = self.view.size;
        let area = Frame {
            x: 0.,
            y: 0.,
            width,
            height,
        };
        let (_, items) = loom_bridge::spoken_items(self.id, false, area).unwrap();
        let link = items
            .iter()
            .find(|item| item.told.link.as_deref() == Some("https://example.com"))
            .unwrap();
        assert_eq!(link.told.label, "the route");
        link.told.frame
    }
}

const MESSAGE: &str = r#"Text(spans: [
    ["text": "Please check "],
    ["text": "the route", "link": "https://example.com"],
    ["text": " before leaving the station."]
]).selectable("page").onLink { }.lineLimit(5).frame(width: 180)"#;

#[test]
fn spoken_links_use_the_lines_the_page_painted() {
    let _guard = crate::desktop::media::tests::exclusive();
    let mut page = Page::open(MESSAGE);
    LAYOUTS.set(0);
    page.paint();
    let painted = LAYOUTS.replace(0);
    assert!(painted > 0);
    let frame = page.link();
    assert!(frame.width > 0. && frame.height > 0.);
    assert_eq!(page.link(), frame);
    assert_eq!(LAYOUTS.get(), 0);
}

#[test]
#[ignore]
fn repeated_spoken_link_readings() {
    let _guard = crate::desktop::media::tests::exclusive();
    let mut page = Page::open(MESSAGE);
    page.paint();
    let frame = page.link();
    for _ in 0..7 {
        LAYOUTS.set(0);
        let start = std::time::Instant::now();
        for _ in 0..2000 {
            assert_eq!(page.link(), frame);
        }
        eprintln!(
            "2000 spoken link reads, {} layouts, {:?}, {frame:?}",
            LAYOUTS.get(),
            start.elapsed()
        );
    }
}

impl Page {
    fn input(&self, x: f64, y: f64, kind: i64, tail: &[Input<'_>]) {
        use Input::{Bool, Double, Int, List};
        let at = [Double(x), Double(y), Int(0), Bool(true)];
        let event = [&[Int(kind), Double(x), Double(y)][..], tail].concat();
        self.view.with(|settings| {
            loom_bridge::input_page(
                self.id,
                &[settings, List(&[]), List(&at), List(&[List(&event)])],
            )
            .unwrap();
        });
    }

    fn drawn(
        &self,
        s: &super::Snapshot<'_, '_>,
        at: u32,
    ) -> (&[loom_render::list::TextLine], loom_render::runtime::Rgba) {
        use loom_render::{drawing::Step, runtime::Op};
        let (layer, color) = if let Some(scene) = s.display.drawing() {
            let mut shown = None;
            super::PagePaint::new(s.session)
                .visit_texts(s.layout, scene, |layer, _, opacity, _| {
                    if layer.instance == at && opacity > 0. {
                        shown = Some(layer);
                    }
                })
                .unwrap();
            let layer = shown.expect("painted text in scene");
            let color = scene
                .commands
                .iter()
                .find_map(|command| match command.step {
                    Step::Content(Op::Text { color, .. })
                        if command.instance == at && command.element == layer.element =>
                    {
                        Some(color)
                    }
                    _ => None,
                })
                .expect("text command");
            (layer, color)
        } else {
            s.display
                .layers
                .iter()
                .enumerate()
                .find_map(|(i, layer)| {
                    if layer.instance != at {
                        return None;
                    }
                    s.display.ops(i).iter().find_map(|op| match op {
                        Op::Text { color, .. } => Some((*layer, *color)),
                        _ => None,
                    })
                })
                .expect("painted text in display list")
        };
        (self.native.resources.text.lines(&layer).unwrap(), color)
    }

    fn line(&self, nth: usize, number: usize) -> loom_render::list::TextLine {
        loom_bridge::with_page_snapshot(self.id, |snapshot| {
            let (at, _) = snapshot
                .session
                .instances()
                .iter()
                .enumerate()
                .filter(|(_, item)| item.kind == loom_render::Kind::Text as u8)
                .nth(nth)
                .expect("text instance");
            self.drawn(&snapshot, at as u32).0[number]
        })
        .unwrap()
    }

    fn select(&self, nth: usize, point: [f64; 2], mode: i64) -> Option<String> {
        let frame = self.text(nth).1;
        let (on_text, selected) = self.marked(nth, [point[0] - frame.x, point[1] - frame.y], mode)?;
        assert!(on_text);
        Some(selected)
    }

    fn text(&self, nth: usize) -> (Vec<Input<'static>>, loom_bridge::Frame) {
        use Input::{Int, Null};
        loom_bridge::with_page_snapshot(self.id, |snapshot| {
            let items = snapshot.session.instances();
            let index = items
                .iter()
                .enumerate()
                .filter(|(_, item)| item.kind == loom_render::Kind::Text as u8)
                .nth(nth)
                .unwrap()
                .0;
            let frame = snapshot
                .layout
                .shifted_frame(snapshot.layout.element(index).unwrap());
            let mut steps = Vec::new();
            let mut at = Some(index);
            while let Some(index) = at {
                steps.push([Int(items[index].node.0.into()), Int(0), Null]);
                at = items[index].parent.map(|parent| parent as usize);
            }
            steps.reverse();
            (steps.concat(), frame)
        })
        .unwrap()
    }

    pub(super) fn marked(&self, nth: usize, [x, y]: [f64; 2], mode: i64) -> Option<(bool, String)> {
        use Input::{Double, Int, List, Null, Text};
        let way = self.text(nth).0;
        let query = [
            Int(mode),
            Double(x),
            Double(y),
            Null,
            Null,
        ];
        let reply = loom_bridge::ask_page(self.id, &[Text("markText"), List(&way), List(&query)])?;
        let read = |at: usize| u32::from_le_bytes(reply[at..at + 4].try_into().unwrap()) as usize;
        let body = std::str::from_utf8(&reply[13..13 + read(9)]).unwrap();
        Some((reply[0] == 1, body[read(1)..read(5)].to_owned()))
    }
}

fn inside(line: loom_render::list::TextLine, start: u32, end: u32) -> [f64; 2] {
    let edge = |byte| crate::desktop::text::loom_text_x(line.block, line.line, byte);
    [
        f64::from(line.x + (edge(start) + edge(end)) / 2.),
        f64::from(line.baseline - 1.),
    ]
}

#[test]
fn the_first_spoken_query_supplies_the_paint_and_later_queries() {
    let _guard = crate::desktop::media::tests::exclusive();
    let mut page = Page::open(MESSAGE);
    LAYOUTS.set(0);
    let first = page.link();
    assert_eq!(LAYOUTS.get(), 1);
    page.paint();
    assert_eq!(page.link(), first);
    assert_eq!(LAYOUTS.get(), 1);
}

#[test]
fn protected_links_are_spoken_without_disturbing_page_selection() {
    let _guard = crate::desktop::media::tests::exclusive();
    let mut page = Page::open(
        r#"VStack(alignment: .leading, spacing: 0) {
        Text("one two").selectable("page").frame(height: 32)
        Text(spans: [["text": "open "], ["text": "the route", "link": "https://example.com"]])
            .selectable("never").onLink { emit("open", url) }.frame(height: 32)
        Text("three four").selectable("page").frame(height: 32)
    }"#,
    );
    page.paint();
    let link = page.link();
    let protected = inside(page.line(1, 0), 5, 8);
    assert!(link.x <= protected[0] && protected[0] < link.x + link.width);
    assert!(link.y <= protected[1] && protected[1] < link.y + link.height);
    assert_eq!(page.select(1, protected, 2), None);
    assert_eq!(loom_bridge::selected_text(page.id), None);
    let first = page.line(0, 0);
    let last = page.line(2, 0);
    let [x, y] = inside(first, 4, 4);
    let [u, v] = inside(last, 5, 5);
    page.input(x, y, 0, &[Input::Int(1)]);
    page.input(u, v, 6, &[Input::Double(2.)]);
    page.input(u, v, 1, &[Input::Null, Input::Bool(false)]);
    assert_eq!(
        loom_bridge::selected_text(page.id).as_deref(),
        Some("two\nthree")
    );
    LAYOUTS.set(0);
    assert_eq!(page.select(1, protected, 0).as_deref(), Some("the"));
    assert_eq!(page.link(), link);
    assert_eq!(
        loom_bridge::selected_text(page.id).as_deref(),
        Some("two\nthree")
    );
    assert_eq!(LAYOUTS.get(), 0);
}

#[test]
fn a_link_moves_before_repaint_when_its_prefix_changes() {
    use Input::{Bool, Int, List, Text};
    let _guard = crate::desktop::media::tests::exclusive();
    let mut page = Page::open(
        r#"state prefix = "A "
        Text(spans: [["text": prefix], ["text": "the route", "link": "https://example.com"]])
            .selectable("page").onLink { }.fillWidth().lineLimit(5)"#,
    );
    page.paint();
    let first = page.link();
    let set = [Int(0), Int(0), Text("At the next stop follow ")];
    loom_bridge::command_page(page.id, &[Text("send"), Int(0), List(&set), Bool(false)]).unwrap();
    page.render();
    let second = page.link();
    assert_ne!(first, second);
    page.paint();
    assert_eq!(page.link(), second);
    page.view.size[0] = 100.;
    page.view.scale = 2.;
    page.render();
    let narrow = page.link();
    assert_ne!(narrow, second);
    page.paint();
    assert_eq!(page.link(), narrow);
    LAYOUTS.set(0);
    page.paint();
    assert_eq!(page.link(), narrow);
    assert_eq!(LAYOUTS.get(), 0);
}

#[test]
fn a_protected_press_follows_the_painted_link_without_selecting_it() {
    let _guard = crate::desktop::media::tests::exclusive();
    let mut page = Page::open(&MESSAGE.replace(
        r#"selectable("page").onLink { }"#,
        r#"selectable("never").onLink { emit("open", url) }"#,
    ));
    page.paint();
    let [x, y] = inside(page.line(0, 0), 13, 16);
    LAYOUTS.set(0);
    page.input(x, y, 0, &[Input::Int(1)]);
    page.input(x, y, 1, &[Input::Null, Input::Bool(false)]);
    let calls = loom_bridge::page_calls(page.id);
    let links = calls
        .iter()
        .filter(|call| call.name == "open")
        .collect::<Vec<_>>();
    assert_eq!(links.len(), 1);
    assert_eq!(
        links[0].with(|args| matches!(args, [Input::Text("https://example.com")])),
        Some(true)
    );
    assert_eq!(loom_bridge::selected_text(page.id), None);
    assert_eq!(LAYOUTS.get(), 0);
}

#[test]
fn closed_spoilers_stay_out_of_a_selection_made_on_the_painted_line() {
    let _guard = crate::desktop::media::tests::exclusive();
    let mut page = Page::open(
        r#"Text(spans: [
        ["text": "Café "],
        ["text": "hidden", "spoiler": true],
        ["text": " שלום 👩🏽‍💻"]
    ]).firstLineIndent(12).selectable("page").frame(width: 200)"#,
    );
    page.paint();
    let line = page.line(0, 0);
    LAYOUTS.set(0);
    assert_eq!(
        page.select(0, inside(line, 0, 3), 2).as_deref(),
        Some("Café")
    );
    assert_eq!(
        page.select(0, inside(line, 14, 18), 0).as_deref(),
        Some("שלום")
    );
    assert_eq!(loom_bridge::selected_text(page.id).as_deref(), Some("Café"));
    assert_eq!(
        page.select(0, inside(line, 0, 3), 3).as_deref(),
        Some("Café hidden שלום 👩🏽‍💻")
    );
    assert_eq!(
        loom_bridge::selected_text(page.id).as_deref(),
        Some("Café  שלום 👩🏽‍💻")
    );
    assert_eq!(LAYOUTS.get(), 0);
}

#[test]
fn replacing_and_disposing_of_a_protected_text_releases_its_block() {
    use Input::{Bool, Int, List, Text};
    let _guard = crate::desktop::media::tests::exclusive();
    let mut page = Page::open(
        r#"state prefix = "first protected value "
        Text(spans: [["text": prefix], ["text": "the route", "link": "https://example.com"]])
            .selectable("never").onLink { }.fillWidth().lineLimit(5)"#,
    );
    let weak = |page: &Page| {
        let handle = page.line(0, 0).block;
        std::sync::Arc::downgrade(&crate::desktop::text::block(handle).unwrap())
    };
    page.paint();
    let first = weak(&page);
    let key = |page: &Page| {
        loom_bridge::with_page_snapshot(page.id, |snapshot| {
            super::desktop_text_cache::PageText::of(snapshot.session).content()
        })
        .unwrap()
    };
    let old_key = key(&page);
    page.link();
    let set = [Int(0), Int(0), Text("replacement ")];
    loom_bridge::command_page(page.id, &[Text("send"), Int(0), List(&set), Bool(false)]).unwrap();
    page.render();
    assert!(old_key.upgrade().is_none());
    page.link();
    page.paint();
    assert!(first.upgrade().is_none());
    crate::desktop::text::tests::assert_private("first protected value");
    let last = weak(&page);
    let last_key = key(&page);
    page.link();
    drop(page);
    assert!(last.upgrade().is_none());
    assert!(last_key.upgrade().is_none());
    crate::desktop::text::tests::assert_private("replacement ");
}

#[test]
fn another_window_leaves_the_lines_and_a_font_change_retires_them() {
    use crate::desktop::text;
    fn send<T: Send>() {}
    send::<super::desktop_text_cache::PageText>();
    let _guard = crate::desktop::media::tests::exclusive();
    let mut page = Page::open(MESSAGE);
    page.paint();
    let frame = page.link();
    let old = page.line(0, 0).block;
    let fonts: std::sync::Arc<gpui::TextSystem> = (**text::system().unwrap()).clone();
    text::install(std::rc::Rc::new(gpui::WindowTextSystem::new(fonts)));
    LAYOUTS.set(0);
    assert_eq!(page.link(), frame);
    assert_eq!(LAYOUTS.get(), 0);
    text::tests::install_bundled();
    assert_eq!(page.link(), frame);
    assert_eq!(LAYOUTS.get(), 1);
    page.render();
    loom_bridge::with_page(page.id, |live| live.fonts_changed()).unwrap();
    page.render();
    page.paint();
    assert_ne!(page.line(0, 0).block, old);
    assert_eq!(page.link(), frame);
    assert_eq!(LAYOUTS.get(), 2);
}

#[test]
fn identical_rows_share_the_block_and_keep_their_own_origins() {
    let _guard = crate::desktop::media::tests::exclusive();
    let mut page = Page::open(
        r#"VStack(spacing: 0) {
        Text("same words").selectable("page").frame(width: 150, height: 30)
        Text("same words").selectable("page").frame(width: 150, height: 30)
    }"#,
    );
    LAYOUTS.set(0);
    page.paint();
    assert_eq!(LAYOUTS.replace(0), 1);
    let first = page.line(0, 0);
    let second = page.line(1, 0);
    let block =
        |line: loom_render::list::TextLine| crate::desktop::text::block(line.block).unwrap();
    assert!(std::sync::Arc::ptr_eq(&block(first), &block(second)));
    assert_eq!(second.baseline - first.baseline, 30.);
    assert_eq!(
        page.select(1, inside(second, 5, 8), 0).as_deref(),
        Some("words")
    );
    assert_eq!(LAYOUTS.get(), 0);
    assert_eq!(
        page.select(0, inside(first, 0, 3), 0).as_deref(),
        Some("same")
    );
    assert_eq!(LAYOUTS.get(), 0);
}

#[test]
fn a_reader_can_reenter_the_same_page_and_see_the_painted_block() {
    let _guard = crate::desktop::media::tests::exclusive();
    let mut page = Page::open(MESSAGE);
    page.paint();
    let painted = crate::desktop::text::block(page.line(0, 0).block).unwrap();
    LAYOUTS.set(0);
    loom_bridge::with_page_snapshot(page.id, |snapshot| {
        let session = snapshot.session;
        let index = session
            .instances()
            .iter()
            .position(|item| item.kind == loom_render::Kind::Text as u8)
            .unwrap();
        let spot = snapshot
            .layout
            .text_spot(session, index as u32, Default::default())
            .unwrap()
            .unwrap();
        let owner = super::desktop_text_cache::PageText::of(session);
        let mut reader = super::DesktopMeasurer::new(1.);
        reader
            .at_spot(spot.clone(), session, |laid, request| {
                owner.check_available();
                let block = crate::desktop::text::block(laid.block.handle()).unwrap();
                assert!(std::sync::Arc::ptr_eq(&painted, &block));
                let letters = laid.page_letters(request)?;
                let shown = super::DesktopMeasurer::new(1.)
                    .at_spot(spot, session, |other, request| {
                        owner.check_available();
                        other.shown_letters(request)
                    })
                    .unwrap();
                assert_eq!(
                    letters
                        .lines
                        .iter()
                        .map(|line| line.letters.len())
                        .sum::<usize>(),
                    shown.len()
                );
                Ok(())
            })
            .unwrap();
    })
    .unwrap();
    assert_eq!(LAYOUTS.get(), 0);
}

#[test]
fn the_media_callback_can_enter_the_owner_and_new_widths_move_the_letters() {
    use super::{
        desktop_measure, desktop_rows, desktop_text_cache::PageText, resources::Paragraphs,
    };
    use loom_render::{
        page_images::ImageAsset,
        runtime::{Size, Theme},
    };
    let _guard = crate::desktop::media::tests::exclusive();
    let page = Page::open(r#"Text { Span("x").image("photo") Span("next") }.frame(width: 200)"#);
    loom_bridge::with_page_snapshot(page.id, |snapshot| {
        let session = snapshot.session;
        let owner = PageText::of(session);
        let at = session
            .instances()
            .iter()
            .position(|item| item.kind == loom_render::Kind::Text as u8)
            .unwrap();
        let spot = snapshot
            .layout
            .text_spot(session, at as u32, Default::default())
            .unwrap()
            .unwrap();
        desktop_measure::at_spot(spot, session, |request| {
            let mut paragraphs = Paragraphs::default();
            let mut theme = Theme::standard(false);
            let mut position = |width| {
                let laid = desktop_rows::resolve_layout(
                    &mut paragraphs,
                    desktop_rows::Flow::Drawn,
                    request,
                    &mut theme,
                    None,
                    |batch| {
                        owner.check_available();
                        batch.answer_inline(|item| {
                            assert_eq!(item.name, "photo");
                            Ok(Some(ImageAsset {
                                handle: 1,
                                size: Size { width, height: 16. },
                                tint: None,
                                time: 0.,
                                grows: 0.,
                                viewport: None,
                            }))
                        })?;
                        Ok(())
                    },
                    |_, _| Err(super::Error::Resource),
                    owner.query(request, snapshot.layout.theme.generation()).as_mut(),
                )
                .unwrap();
                let letters = laid.shown_letters(request).unwrap();
                assert_eq!(letters.len(), 4);
                letters[0].frame.x
            };
            LAYOUTS.set(0);
            let first = position(12.);
            assert_eq!(position(12.), first);
            assert_eq!(LAYOUTS.get(), 1);
            let next = position(34.);
            assert!(next > first);
            assert_eq!(position(34.), next);
            assert_eq!(LAYOUTS.get(), 2);
            Some(())
        })
        .unwrap();
    })
    .unwrap();
}

#[test]
fn a_cut_line_exposes_only_the_clusters_the_block_drew() {
    let _guard = crate::desktop::media::tests::exclusive();
    let mut page = Page::open(
        r#"Text("Café 👩🏽‍💻 is followed by a long sentence").selectable("page").lineLimit(1).frame(width: 110)"#,
    );
    page.paint();
    let painted = page.line(0, 0);
    LAYOUTS.set(0);
    loom_bridge::with_page_snapshot(page.id, |snapshot| {
        let session = snapshot.session;
        let at = session
            .instances()
            .iter()
            .position(|item| item.kind == loom_render::Kind::Text as u8)
            .unwrap();
        let spot = snapshot
            .layout
            .text_spot(session, at as u32, Default::default())
            .unwrap()
            .unwrap();
        let mut reader = super::DesktopMeasurer::new(1.);
        reader
            .at_spot(spot, session, |laid, request| {
                let cut = laid.rows[0].cut.unwrap();
                let letters = laid.page_letters(request)?;
                let [line] = letters.lines.as_slice() else {
                    panic!("expected a single cut line")
                };
                assert!(
                    line.letters
                        .iter()
                        .all(|letter| letter.bytes.end <= cut.start as usize)
                );
                for cluster in ["é", "👩🏽‍💻"] {
                    let letter = line
                        .letters
                        .iter()
                        .find(|letter| &letters.text[letter.bytes.clone()] == cluster)
                        .unwrap();
                    let edges = cluster.char_indices().map(|(offset, _)| {
                        crate::desktop::text::loom_text_glyph(
                            painted.block,
                            painted.line,
                            (letter.bytes.start + offset) as u32,
                        )
                        .edges()
                    });
                    let left = edges.clone().flatten().fold(f32::INFINITY, f32::min);
                    let right = edges.flatten().fold(f32::NEG_INFINITY, f32::max);
                    assert_eq!(
                        [letter.left, letter.right],
                        [f64::from(left), f64::from(right)]
                    );
                }
                Ok(())
            })
            .unwrap();
    })
    .unwrap();
    assert_eq!(LAYOUTS.get(), 0);
}

impl Page {
    fn shielded_paint(&mut self) {
        self.native.shielded = true;
        loom_bridge::with_page_snapshot(self.id, |snapshot| {
            self.native.prepare(&snapshot, |_| false).unwrap();
        })
        .unwrap();
    }

    fn key(&self) -> std::sync::Weak<[u8]> {
        loom_bridge::with_page_snapshot(self.id, |snapshot| {
            super::desktop_text_cache::PageText::of(snapshot.session).content()
        })
        .unwrap()
    }

    fn is_forgotten(&self) -> bool {
        loom_bridge::with_page_snapshot(self.id, |snapshot| {
            super::desktop_text_cache::PageText::of(snapshot.session).is_empty()
        })
        .unwrap()
    }

    fn read_text(&self, expected: &str) {
        loom_bridge::with_page_snapshot(self.id, |snapshot| {
            let session = snapshot.session;
            let index = session
                .instances()
                .iter()
                .position(|item| item.kind == loom_render::Kind::Text as u8)
                .unwrap();
            let spot = snapshot
                .layout
                .text_spot(session, index as u32, Default::default())
                .unwrap()
                .unwrap();
            super::DesktopMeasurer::new(1.)
                .at_spot(spot, session, |laid, request| {
                    assert_eq!(request.text, expected);
                    assert!(!laid.rows.is_empty());
                    Ok(())
                })
                .unwrap();
        })
        .unwrap();
    }

    fn protect_parent(&self, enabled: bool) {
        let id = loom_bridge::with_page_snapshot(self.id, |s| {
            let items = s.session.instances();
            let text = items
                .iter()
                .find(|i| i.kind == loom_render::Kind::Text as u8)
                .unwrap();
            items[text.parent.unwrap() as usize].identity.0
        })
        .unwrap();
        let reply = loom_bridge::command_page(
            self.id,
            &[
                Input::Text("protectFromCapture"),
                Input::Int(id as i64),
                Input::Bool(enabled),
            ],
        )
        .unwrap();
        assert_eq!(reply, [1]);
    }

    fn replace_text(&self) {
        use Input::{Bool, Int, List, Text};
        let set = [Int(0), Int(0), Text("replacement guarded text")];
        loom_bridge::command_page(self.id, &[Text("send"), Int(0), List(&set), Bool(false)])
            .unwrap();
        self.render();
    }
}

#[test]
fn capture_on_a_parent_retires_the_first_read_and_the_shielded_paint() {
    let _guard = crate::desktop::media::tests::exclusive();
    let mut page = Page::open(
        r#"state message = "inherited guard"
        ZStack { Text(message).frame(width: 180) }.preventsCapture()"#,
    );
    page.read_text("inherited guard");
    let first = page.key();
    LAYOUTS.set(0);
    page.shielded_paint();
    assert!(first.ptr_eq(&page.key()));
    assert_eq!(LAYOUTS.get(), 0);
    page.replace_text();
    assert!(
        first.upgrade().is_none(),
        "inherited protected key survived replacement"
    );
    page.shielded_paint();
    let last = page.key();
    assert_eq!(last.upgrade().unwrap()[0], 1);
    page.read_text("replacement guarded text");
    drop(page);
    assert!(last.upgrade().is_none());
    crate::desktop::text::tests::assert_private("inherited guard");
    crate::desktop::text::tests::assert_private("replacement guarded text");
}

#[test]
fn host_protection_retires_the_old_binding_and_the_replacement() {
    let _guard = crate::desktop::media::tests::exclusive();
    let mut page = Page::open(
        r#"state message = "ordinary at first"
        ZStack { Text(message).frame(width: 180) }"#,
    );
    page.shielded_paint();
    let ordinary = page.key();
    assert_eq!(ordinary.upgrade().unwrap()[0], 0);
    page.protect_parent(true);
    assert!(page.is_forgotten(), "host protection kept the ordinary key");
    page.render();
    page.shielded_paint();
    assert!(ordinary.upgrade().is_none());
    let private = page.key();
    assert_eq!(private.upgrade().unwrap()[0], 1);
    LAYOUTS.set(0);
    page.read_text("ordinary at first");
    assert_eq!(LAYOUTS.get(), 0);
    page.replace_text();
    assert!(
        private.upgrade().is_none(),
        "host protected key survived replacement"
    );
    page.read_text("replacement guarded text");
    let changed = page.key();
    assert_eq!(changed.upgrade().unwrap()[0], 1);
    page.shielded_paint();
    assert!(changed.ptr_eq(&page.key()));
    page.protect_parent(false);
    assert!(changed.upgrade().is_none());
    page.render();
    page.shielded_paint();
    let public = page.key();
    assert_eq!(public.upgrade().unwrap()[0], 0);
    drop(page);
    assert!(public.upgrade().is_none());
}

#[test]
fn changing_capture_on_an_ancestor_does_not_rebind_the_old_paint() {
    use Input::{Bool, Int, List, Text};
    let _guard = crate::desktop::media::tests::exclusive();
    let mut page = Page::open(
        r#"state closed = false
        ZStack { Text("same text").frame(width: 180) }.preventsCapture(closed)"#,
    );
    page.shielded_paint();
    let mut previous = page.key();
    assert_eq!(previous.upgrade().unwrap()[0], 0);
    for closed in [true, false] {
        let set = [Int(0), Int(0), Bool(closed)];
        loom_bridge::command_page(page.id, &[Text("send"), Int(0), List(&set), Bool(false)])
            .unwrap();
        page.render();
        page.shielded_paint();
        assert!(previous.upgrade().is_none());
        previous = page.key();
        assert_eq!(previous.upgrade().unwrap()[0], u8::from(closed));
        LAYOUTS.set(0);
        page.read_text("same text");
        assert_eq!(LAYOUTS.get(), 0);
    }
}

impl Page {
    fn link_palette(&self, rgb: [f64; 3]) {
        use Input::{Double, List, Null, Record, Text};
        let [r, g, b] = rgb;
        let color = [r, g, b, 1.].map(Double);
        let tokens = [("link", List(&color))];
        loom_bridge::command_page(self.id, &[Text("theme"), Record(&tokens), Null]).unwrap();
        self.render();
    }

    fn glyph_colors(&self) -> Vec<gpui::Hsla> {
        use crate::desktop::text::{Mark, block};
        loom_bridge::with_page_snapshot(self.id, |snapshot| {
            let at = snapshot
                .session
                .instances()
                .iter()
                .position(|i| i.kind == loom_render::Kind::Text as u8)
                .unwrap();
            let mut glyphs = Vec::new();
            for line in self.drawn(&snapshot, at as u32).0 {
                assert!(line.tint.is_none());
                let marks = block(line.block)
                    .unwrap()
                    .marks(
                        line.line as usize,
                        line.x,
                        line.baseline,
                        line.scale,
                        line.opacity,
                        None,
                    )
                    .unwrap();
                glyphs.extend(marks.into_iter().filter_map(|mark| match mark {
                    Mark::Glyph { color, .. } => Some(color),
                    Mark::Rect(..) => None,
                }));
            }
            glyphs
        })
        .unwrap()
    }
}

fn compare_link_ink(override_link: bool) {
    let _guard = crate::desktop::media::tests::exclusive();
    let open = || {
        let page = Page::open_with_appearance(MESSAGE, true);
        if override_link {
            page.link_palette([1., 0., 0.]);
        }
        page
    };
    let expected = if override_link {
        0xff0000ff
    } else {
        0x3e88f7ff
    };
    let (frame, painted) = {
        let mut page = open();
        page.paint();
        let colors = page.glyph_colors();
        assert!(colors.contains(&gpui::rgba(expected).into()));
        (page.link(), colors)
    };
    let mut page = open();
    LAYOUTS.set(0);
    assert_eq!(page.link(), frame);
    assert_eq!(LAYOUTS.get(), 1);
    page.paint();
    assert_eq!(page.glyph_colors(), painted);
    assert_eq!(page.link(), frame);
    assert_eq!(LAYOUTS.get(), 1);
}

#[test]
fn a_spoken_query_before_paint_keeps_the_dark_link_ink() {
    compare_link_ink(false);
}

#[test]
fn a_spoken_query_before_paint_keeps_the_host_link_ink() {
    compare_link_ink(true);
}

#[test]
fn a_new_host_palette_reaches_the_measurer_before_repaint() {
    let _guard = crate::desktop::media::tests::exclusive();
    let mut page = Page::open_with_appearance(MESSAGE, true);
    page.paint();
    let first = page.link();
    let old = page.key();
    page.link_palette([0., 1., 0.]);
    LAYOUTS.set(0);
    page.read_text("Please check the route before leaving the station.");
    assert_eq!(LAYOUTS.get(), 1);
    page.paint();
    assert!(old.upgrade().is_none());
    let colors = page.glyph_colors();
    assert!(colors.contains(&gpui::rgba(0x00ff00ff).into()));
    assert!(!colors.contains(&gpui::rgba(0x3e88f7ff).into()));
    assert_eq!(page.link(), first);
    assert_eq!(LAYOUTS.get(), 1);
}

impl Page {
    fn text_spot(&self) -> loom_render::text::TextSpot {
        loom_bridge::with_page_snapshot(self.id, |snapshot| {
            let at = snapshot
                .session
                .instances()
                .iter()
                .position(|i| i.kind == loom_render::Kind::Text as u8)
                .unwrap();
            snapshot
                .layout
                .text_spot(snapshot.session, at as u32, Default::default())
                .unwrap()
                .unwrap()
        })
        .unwrap()
    }

    fn shown(&self, spot: loom_render::text::TextSpot) -> Option<loom_render::text::ShownText> {
        use loom_render::text::TextHost;
        loom_bridge::with_page_snapshot(self.id, |snapshot| {
            super::DesktopMeasurer::new(1.).shown_text(spot, snapshot.session)
        })
        .unwrap()
    }

    fn first_glyphs(&self) -> Vec<(gpui::GlyphId, [f32; 2])> {
        use crate::desktop::text::{Mark, block};
        let line = self.line(0, 0);
        block(line.block)
            .unwrap()
            .marks(
                line.line as usize,
                line.x,
                line.baseline,
                line.scale,
                line.opacity,
                None,
            )
            .unwrap()
            .into_iter()
            .filter_map(|mark| match mark {
                Mark::Glyph {
                    glyph_id, origin, ..
                } => Some((glyph_id, origin)),
                Mark::Rect(..) => None,
            })
            .collect()
    }
}

#[test]
fn a_saved_spot_cannot_supply_the_replacement_letters_or_ink() {
    use Input::{Bool, Int, List, Text};
    let _guard = crate::desktop::media::tests::exclusive();
    let (letters, glyphs) = {
        let mut clean = Page::open(
            r#"state message = "WW"
            Text(message).frame(width: 180)"#,
        );
        clean.paint();
        (
            clean.shown(clean.text_spot()).unwrap(),
            clean.first_glyphs(),
        )
    };
    assert_eq!(letters.letters.len(), 2);
    assert_eq!(glyphs.len(), 2);
    let mut page = Page::open(
        r#"state message = "ii"
        Text(message).frame(width: 180)"#,
    );
    let saved = page.text_spot();
    let set = [Int(0), Int(0), Text("WW")];
    loom_bridge::command_page(page.id, &[Text("send"), Int(0), List(&set), Bool(false)]).unwrap();
    page.render();
    LAYOUTS.set(0);
    let late = page.shown(saved);
    let late_layouts = LAYOUTS.get();
    let fresh = page.shown(page.text_spot()).unwrap();
    page.paint();
    let painted = page.first_glyphs();
    assert_eq!((fresh, painted), (letters, glyphs));
    assert!(late.is_none());
    assert_eq!(late_layouts, 0);
    assert_eq!(LAYOUTS.get(), 1);
}

#[test]
fn a_saved_spot_cannot_cross_the_release_of_host_protection() {
    let _guard = crate::desktop::media::tests::exclusive();
    let page = Page::open(r#"ZStack { Text("unchanged").frame(width: 180) }"#);
    page.protect_parent(true);
    page.render();
    let saved = page.text_spot();
    page.protect_parent(false);
    page.render();
    LAYOUTS.set(0);
    assert!(page.shown(saved).is_none());
    assert_eq!(LAYOUTS.get(), 0);
    assert_eq!(page.shown(page.text_spot()).unwrap().text, "unchanged");
}

#[test]
fn a_changed_spot_cannot_supply_other_text_or_spans_in_the_same_revision() {
    let _guard = crate::desktop::media::tests::exclusive();
    let page = Page::open(MESSAGE);
    let mut other_text = page.text_spot();
    let mut other_spans = other_text.clone();
    other_text.text.replace_range(0..1, "X");
    other_spans.spans = loom_render::text::Value::Null;
    LAYOUTS.set(0);
    let altered = [page.shown(other_text), page.shown(other_spans)];
    assert!(altered.iter().all(Option::is_none));
    assert_eq!(LAYOUTS.get(), 0);
}

#[test]
fn a_direct_spot_answers_before_a_palette_without_seeding_the_page() {
    use loom_render::text::{TextSpot, Value};
    let _guard = crate::desktop::media::tests::exclusive();
    let page = Page::open(r#"Text("WW").frame(width: 180)"#);
    let direct = loom_bridge::with_page_snapshot(page.id, |snapshot| {
        let at = snapshot
            .session
            .instances()
            .iter()
            .position(|i| i.kind == loom_render::Kind::Text as u8)
            .unwrap();
        TextSpot {
            layout: [0; 3],
            press_index: None,
            instance: at as u32,
            text: "WW".into(),
            spans: Value::Null,
            inner: loom_render::Frame {
                width: 180.,
                height: 36.,
                ..Default::default()
            },
            color: [0., 0., 0., 1.],
            align: loom_render::runtime::Align::Start,
            natural: false,
            indents_from_right: false,
            uncovered: 0.,
            point: Default::default(),
        }
    })
    .unwrap();
    LAYOUTS.set(0);
    let before = page.shown(direct.clone());
    let first = LAYOUTS.get();
    let _ = page.text_spot();
    let supplied = page.shown(direct).unwrap();
    assert_eq!(supplied.letters.len(), 2);
    assert_eq!(before, Some(supplied));
    assert_eq!(first, 1);
    assert_eq!(LAYOUTS.get(), 2);
}

#[test]
fn measuring_page_texts_and_fields_skips_shaping_blocks() {
    let _guard = crate::desktop::media::tests::exclusive();
    crate::desktop::text::tests::install_bundled();
    let before = crate::desktop::text::shaped_blocks();
    let page = Page::open(
        r#"VStack(spacing: 4) {
        Text("short title").frame(width: 120)
        Text("alpha bravo gamma delta epsilon zeta").lineLimit(2).frame(width: 80)
        Text("indented preview text that wraps over two lines").firstLineIndent(16).lineLimit(2).frame(width: 90)
        Text("").frame(width: 60)
        TextField("placeholder").frame(width: 120)
    }"#,
    );
    assert_eq!(crate::desktop::text::shaped_blocks(), before);
    let quoted_before = crate::desktop::text::shaped_blocks();
    let quoted = Page::open(
        r#"VStack { Text(spans: [["text": "one", "quote": ["id": "a", "header": "First"]]]).frame(width: 140) }"#,
    );
    assert!(crate::desktop::text::shaped_blocks() > quoted_before);
    let mut page = page;
    page.paint();
    assert!(crate::desktop::text::shaped_blocks() > quoted_before);
    let mut quoted = quoted;
    quoted.paint();
}
