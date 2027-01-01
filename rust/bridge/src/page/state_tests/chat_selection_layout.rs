#![forbid(unsafe_code)]
use super::{host, list, motion_tests::test_document, num};
use crate::page::{Hosted, Measurements};
use loom_runtime::{
    display::{Grid, HostWallpaper},
    layout::{box_model::Size, tree::Kind},
    model::{Frame, SlotId, Trust},
    page::{HostPlacement, Page, Surface},
    session::{Event, HostRows, Input},
};
use std::cell::Cell;

const SCENE: &str = r#"
state messages = []
state selecting = false
state picked = []
ScrollView {
    List(spacing: 0) {
        for m in messages key m.id {
            let on = contains(picked, m.id)
            HStack(spacing: 0) {
                ZStack {
                    Circle().fill(on ? .accent : .clear).border(on ? .accent : .white, 1.5).frame(width: 22, height: 22)
                    if on { Image("checkmark").frame(width: 10, height: 10) }
                }.frame(width: selecting ? 44 : 0, height: 22).opacity(selecting ? 1 : 0).clip().animation(.snappy)
                HStack(spacing: 8, alignment: .bottom) {
                    if m.out { Spacer() } else { Spacer().frame(width: 34, height: 1) }
                    VStack(spacing: 5, alignment: .leading) {
                        if !m.out { Text(m.sender).font(size: 13, weight: "semibold").lineLimit(1) }
                        if m.kind == "voice" {
                            Path("M0 0h2v20h-2z").fill("accent@0.4").frame(width: 180, height: 20)
                        } else if m.kind == "file" {
                            RadialProgress("fetching", progress: m.progress).frame(width: 34, height: 34)
                        } else if m.kind == "sticker" {
                            Media("sticker:1").frame(width: 80, height: 80)
                        }
                        if m.text != "" { Text(m.text).font(size: 14) }
                        HStack(spacing: 6) {
                            if count(m.reactions) > 0 {
                                Text(m.reactions[0].emoji).font(size: 14).keyframes(scale: [1, 1.2, 1], duration: 0.45, restart: m.reactions[0].count)
                            }
                            Spacer()
                            Text(m.time).font(size: 11)
                        }
                    }.padding(h: 12, v: 8).frame(maxWidth: 400)
                        .background(m.out ? .accent : .card)
                        .cornerRadius(18)
                        .shadow(color: .black, radius: 3, y: 1, opacity: 0.08)
                    if !m.out { Spacer() }
                }.padding(h: 12, top: 8, bottom: 2).fillWidth()
                    .background(on ? "accent@0.16" : "clear")
                    .grow().animation(.snappy)
            }.fillWidth()
        }
    }
}.grow()
"#;

thread_local! {
    static TEXTS: Cell<usize> = const { Cell::new(0) };
    static INVALID: Cell<bool> = const { Cell::new(false) };
}

fn measure(bytes: &[u8]) -> Option<(f64, f64)> {
    let width = f64::from_le_bytes(bytes.get(..8)?.try_into().ok()?);
    let properties = bytes.get(8 + 8 + 1 + 4..)?;
    let body = properties.strip_prefix(&[0, 0, 5])?;
    let length = u32::from_le_bytes(body.get(..4)?.try_into().ok()?) as usize;
    let text = std::str::from_utf8(body.get(4..4 + length)?).ok()?;
    TEXTS.set(TEXTS.get() + 1);

    let w = (text.chars().count().max(1) * 7) as f64;
    Some(if width.is_finite() && width > 0. && w > width { (width, 16. * (w / width).ceil()) } else { (w, 16.) })
}

extern "C" fn ask(_: u64, kind: u32, request: u64, _: usize) {
    let size = match kind {
        host::TEXT | host::TEXT_SIZE => {
            let reply = host::with_fast_request(request, measure).flatten();
            if reply.is_none() {
                INVALID.set(true);
            }
            reply
        }
        host::PICTURE => Some((20., 20.)),
        _ => None,
    };
    if let Some((w, h)) = size {
        host::answer(request, Some(&[b"LPI1".to_vec(), list(&[num(w), num(h)])].concat()));
    }
}

fn surface() -> Surface {
    Surface {
        viewport: Size { width: 960., height: 1360. },
        grid: Grid { factor: 1., backing: 2. },
        ..Default::default()
    }
}

struct Chat {
    page: Box<Page<'static>>,
    host: Measurements,
}

struct Node {
    kind: Kind,
    text: String,
    frame: Frame,
}

impl Chat {
    fn open() -> Self {
        let bytes = test_document(SCENE);
        let reaction = [("emoji", Input::Text("🔥")), ("count", Input::Int(3))];
        let reactions = [Input::Record(&reaction)];
        let peaks = [Input::Double(0.4); 8];
        let times: Vec<_> = (1..=10).map(|i| format!("12:0{}", i % 10)).collect();
        let records: Vec<_> = (1..=10)
            .zip(&times)
            .map(|(i, time)| {
                let kind = match i % 5 {
                    0 => "voice",
                    1 => "file",
                    2 => "sticker",
                    _ => "text",
                };
                [
                    ("id", Input::Int(i)),
                    ("out", Input::Bool(i % 2 == 0)),
                    ("kind", Input::Text(kind)),
                    ("sender", Input::Text("Ada")),
                    (
                        "text",
                        Input::Text(if kind == "sticker" {
                            ""
                        } else {
                            "A longer message body that still fits in the bubble"
                        }),
                    ),
                    ("time", Input::Text(time)),
                    ("peaks", Input::List(&peaks)),
                    ("progress", Input::Double(0.5)),
                    ("reactions", Input::List(if i % 3 == 0 { &reactions } else { &[] })),
                ]
            })
            .collect();
        let messages: Vec<_> = records.iter().map(|r| Input::Record(r)).collect();
        let initial =
            [(SlotId(0), Input::List(&messages)), (SlotId(1), Input::Bool(false)), (SlotId(2), Input::List(&[]))];
        INVALID.set(false);
        TEXTS.set(0);
        let mut host =
            Measurements { hosted: Some(Hosted::new(host::Asker::new(0, ask), true)), ..Default::default() };
        let page = Page::prepare_hosted(
            &bytes,
            Trust::App,
            &initial,
            None,
            &[],
            Default::default(),
            surface(),
            None,
            vec![],
            (HostWallpaper::Plain, 0),
            true,
            true,
            true,
            Default::default(),
            &mut host,
        )
        .unwrap();
        let mut chat = Self { page, host };
        chat.layout();
        let s = chat.page.session();
        let list = s.instances().iter().find(|i| s.lazy_rows(i.identity).is_some()).unwrap();
        let rows = HostRows { node: list.node.0, range: 0..10, retained: vec![] };
        chat.page.project_changes(vec![rows], Some(list.identity)).unwrap();
        chat.layout();
        chat
    }

    fn layout(&mut self) {
        let options = HostPlacement {
            heights: vec![],
            curve: None,
            holds_hidden_pages: false,
            resize: false,
            reflow: false,
            fractional: false,
            margin: 250.,
            least_pass_limit: 16_384,
            measures_per_view: 64,
        };
        self.host.hosted.as_mut().unwrap().prepare(&mut self.page, &surface());
        self.page.place_host_frames(&mut self.host, surface(), options, &[], vec![], (false, 0, None)).unwrap();
        assert!(!INVALID.get(), "unrecognized text request");
    }

    fn set(&mut self, slot: u32, value: Input<'_>) {
        self.page.with_session(|s| s.step(&[Event::Set(SlotId(slot), value)])).unwrap();
        self.layout();
    }

    fn nodes(&self) -> Vec<Node> {
        let layout = self.page.snapshot().unwrap().layout;
        let mut stack = vec![layout.root()];
        let mut nodes = vec![];
        let tree = &layout.layout.tree;
        while let Some(e) = stack.pop() {
            let n = tree.n(e);
            let text = if n.kind == Kind::Text {
                layout.content(self.page.session(), layout.instance(e).unwrap()).unwrap().0
            } else {
                String::new()
            };
            nodes.push(Node { kind: n.kind, text, frame: n.frame });
            stack.extend(tree.children(e).iter().rev());
        }
        nodes
    }
}

#[test]
fn selecting_slides_wrappers_without_resizing_bubble_text() {
    let mut chat = Chat::open();
    let before = chat.nodes();
    assert!(TEXTS.get() > 0);
    let texts = TEXTS.get();
    chat.host.hosted.as_mut().unwrap().texts.clear();
    chat.set(1, Input::Bool(true));
    let after = chat.nodes();
    assert_eq!(before.len(), after.len());
    assert_eq!(TEXTS.get(), texts);
    let mut wrappers = 0;
    let mut bubbles = 0;
    for (old, new) in before.iter().zip(&after) {
        assert_eq!(old.kind, new.kind);
        let size = (old.frame.width, old.frame.height);
        let next = (new.frame.width, new.frame.height);
        if old.kind == Kind::Text {
            assert_eq!(old.frame, new.frame);
            assert_eq!(old.text, new.text);
        }
        if matches!(old.kind, Kind::Rect | Kind::Media | Kind::RadialProgress) {
            assert_eq!(size, next);
        }
        if size != next {
            wrappers += 1;
        }
        if old.kind == Kind::VStack && old.frame.width == 400. {
            bubbles += 1;
            assert_eq!(size, next);
        }
    }
    assert!(wrappers > 0);
    assert!(bubbles > 0);
}

#[test]
fn picking_a_row_leaves_other_bubble_text_frames_unchanged() {
    let mut chat = Chat::open();
    chat.set(1, Input::Bool(true));
    let before = chat.nodes();
    assert!(TEXTS.get() > 0);
    let texts = TEXTS.get();
    chat.host.hosted.as_mut().unwrap().texts.clear();
    chat.set(2, Input::List(&[Input::Int(10)]));
    let after = chat.nodes();
    assert_eq!(TEXTS.get(), texts);
    let labels = |nodes: Vec<Node>| {
        nodes.into_iter().filter(|n| n.kind == Kind::Text).map(|n| (n.text, n.frame)).collect::<Vec<_>>()
    };
    assert_eq!(labels(before), labels(after));
}
