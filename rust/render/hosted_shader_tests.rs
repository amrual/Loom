use super::*;
use loom_render::text::{NamedPicture, PictureLook, PictureSource};
use std::rc::Rc;

const SIZE: [f64; 2] = [96., 64.];
const RED: [u8; 4] = [220, 30, 20, 255];

fn with_snapshot<T>(work: impl FnOnce() -> T) -> T {
    let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="96" height="64"><path d="M0 0h96v64H0z" fill="#dc1e14"/></svg>"##;
    let vector: Rc<[u8]> = loom_svg::compile(svg, &loom_svg::Limits::APP).unwrap().vector.encoded().into();
    let source: PictureSource = Rc::new(move |name| (name == "snapshot").then(|| NamedPicture::Vector(vector.clone(), PictureLook::default())));
    crate::desktop::media::named_pictures::set_own(Some(source));
    let made = work();
    crate::desktop::media::named_pictures::set_own(None);
    made
}

thread_local! {
    static MEDIA: std::cell::Cell<f64> = const { std::cell::Cell::new(5000.) };
}

extern "C" fn app(page: u64, kind: u32, request: u64, length: usize) {
    const FUNCTION: u32 = 2;
    if kind != FUNCTION {
        return answer(page, kind, request, length);
    }
    let packet = [b"LPI1".to_vec(), num(MEDIA.get())].concat();
    assert!(loom_bridge::loom_page_answer(request, packet.as_ptr(), packet.len()));
}

fn open(source: &str) -> Page {
    Page::hosted(&format!("meta structuralAnimation = 0\n{source}"), SIZE, &[], vec![0], app)
}

fn place(page: &Page, name: &str) -> Option<Vec<u8>> {
    loom_bridge::with_page_snapshot(page.id, |shown| {
        let (session, mut steps) = (shown.session, Vec::new());
        let items = session.instances();
        let mut next = items.iter().position(|item| {
            let properties = item.properties.slice(session.properties()).unwrap();
            properties.iter().any(|property| property.key == 48 && session.values().text(property.value).unwrap() == name)
        });
        while let Some(at) = next {
            let item = &items[at];
            let nth = items[..at].iter().filter(|other| (other.parent, other.node) == (item.parent, item.node)).count();
            steps.splice(0..0, [Some(i64::from(item.node.0)), Some(nth as i64), None]);
            next = item.parent.map(|parent| parent as usize);
        }
        (!steps.is_empty()).then(|| way(&steps))
    })?
}

fn counts<const N: usize>(page: &mut Page, names: [&str; N]) -> [u64; N] {
    names.map(|name| match place(page, name) {
        Some(place) => u64::from_le_bytes(page.observe(&[text("shownShaderFrames"), place]).try_into().unwrap()),
        None => 0,
    })
}

fn counted<const N: usize>(mut page: Page, names: [&'static str; N], changes: &[(&'static str, Vec<u8>)]) -> (Vec<[u64; N]>, image::RgbaImage) {
    let seen = Rc::new(RefCell::new(Vec::new()));
    page.next = 1.;
    let steps = changes.iter().cloned().map(|(slot, value)| {
        let seen = seen.clone();
        Box::new(move |page: &mut Page| {
            seen.borrow_mut().push(counts(page, names));
            page.next = page.now + 1. / 60.;
            if !slot.is_empty() {
                page.set(slot, value.clone());
            }
        }) as Step
    });
    let (mut page, _, picture) = film(page, steps.collect());
    let mut seen = seen.take();
    seen.push(counts(&mut page, names));
    (seen, pixels(&picture))
}

#[test]
fn a_dissolve_starts_from_the_first_covered_frame_and_finishes() {
    let _guard = exclusive();
    let source = r##"
        state since = 0.0
        state covered = true
        on start(at) {
            since = at
            covered = false
            after(0.38 + 0.6) { emit("finished") }
        }
        ZStack(alignment: .topLeading) {
            Image("snapshot").frame(width: 96, height: 64)
                .layerEffect("scatter", [2, 0, 480000], [0.38, 0.16, 0.18, 9], [-1, 0],
                             [125, 0.35, -0.3, -0.45], [-1500, -870, 0.8, 3.9], [0.32, 0.6, 0.3, 0],
                             [1.5, 0.25, 0.22, 0.35], [0.96, 0.09],
                             animated: true, clock: ["since": since > 0 ? since : 1000000000000.0])
                .id("effect")
            Image("snapshot").frame(width: 96, height: 64).opacity(covered ? 1 : 0).id("still")
        }.frame(width: 96, height: 64).background("#ffffff")"##;
    let moves = |page: &Page| read(loom_bridge::loom_page_motion(page.id))[0] & 1 != 0;
    let show = |count: usize| {
        let seen = Rc::new(RefCell::new(Vec::new()));
        let mut page = open(source);
        seen.borrow_mut().push(counts(&mut page, ["effect", "still"]));
        page.next = 0.125;
        MEDIA.set(5000. + page.next);
        let steps = [0.1875, 0.4375, 1.125, 1.1875].into_iter().enumerate().take(count).map(|(index, time)| {
            let seen = seen.clone();
            Box::new(move |page: &mut Page| {
                let look = |page: &mut Page| seen.borrow_mut().push(counts(page, ["effect", "still"]));
                look(page);
                page.next = time;
                MEDIA.set(5000. + time);
                if index == 0 {
                    page.now = time;
                    page.send(&[int(1), text("start"), list(&[num(MEDIA.get())])]);
                    look(page);
                }
            }) as Step
        });
        let (mut page, _, picture) = film(page, steps.collect());
        let mut seen = seen.take();
        seen.push(counts(&mut page, ["effect", "still"]));
        (seen, moves(&page), page.heard.clone(), pixels(&picture))
    };
    let frames: Vec<_> = (0..5).map(|count| with_snapshot(|| show(count))).collect();
    let (seen, moving, told, _) = &frames[4];
    assert_eq!(seen[..], [[0, 0], [1, 0], [1, 0], [2, 0], [3, 0], [4, 0], [5, 0]]);
    assert_eq!((frames[2].1, *moving), (true, false));
    assert_eq!((frames[3].2.len(), &told[..]), (0, &["finished".to_owned()][..]));
    let shown: Vec<_> = frames.iter().map(|frame| &frame.3).collect();
    let white = |at: usize| shown[at].pixels().filter(|pixel| pixel.0[1] > 250).count();
    assert_eq!((shown[0].get_pixel(48, 32).0, white(0)), (RED, 0));
    assert!(shown[0] == shown[1]);
    assert!(white(2) > 0 && white(2) < white(4));
    assert_eq!(white(4), 96 * 64);
}

#[test]
fn an_effect_is_counted_only_while_its_picture_has_content() {
    let _guard = exclusive();
    let page = open(r#"
        state picture = "snapshot"
        Image(picture).frame(width: 96, height: 64)
            .layerEffect("scatter", [2], [0.5], animated: true, clock: ["since": 1000000000000.0])
            .id("effect")"#);
    let changes = [("picture", text("")), ("picture", text("snapshot")), ("", vec![0])];
    let (frames, shown) = with_snapshot(|| counted(page, ["effect"], &changes));
    assert_eq!(frames, [[1], [1], [2], [3]]);
    assert_eq!(shown.get_pixel(48, 32).0, RED);
}

#[test]
fn a_picture_used_again_counts_each_effect_and_a_removed_one_starts_over() {
    let _guard = exclusive();
    let page = open(r##"
        state on = true
        state hidden = false
        HStack(spacing: 0) {
            for i in [7, 42] key i {
                Rect().fill("#c02020").frame(width: 32, height: 32)
                    .layerEffect(i == 7 || on ? "scatter" : null, [4], [0.5], [1, 0], [40], null, [0.2, 0.3],
                                 animated: true, clock: ["name": "shared", "speed": 0])
                    .opacity(i == 42 && hidden ? 0 : 1).id("tile" + str(i))
            }
            Rect().fill("#208040").frame(width: 32, height: 32).layerEffect("grayscale", [1]).id("static")
        }"##);
    let changes = [("", vec![0]), ("hidden", flag(true)), ("hidden", flag(false)), ("on", flag(false)), ("on", flag(true))];
    let (frames, _) = counted(page, ["tile7", "tile42", "static", "missing"], &changes);
    assert_eq!(frames, [[1, 1, 0, 0], [2, 2, 0, 0], [3, 2, 0, 0], [4, 3, 0, 0], [5, 0, 0, 0], [6, 1, 0, 0]]);
}

#[test]
fn a_protected_view_is_not_given_to_a_shader() {
    let _guard = exclusive();
    let shown = |look: &str| {
        let mut page = Page::open(&format!(r##"
            shader paint """
            LOOM_FILL(paint) {{ return half4(inputs.sample0(position / u.size)); }}
            """
            HStack(spacing: 0) {{
                ZStack {{
                    HStack(spacing: 0) {{
                        Rect().fill("#FF0000").frame(width: 10, height: 20)
                        Rect().fill("#0000FF").frame(width: 10, height: 20)
                    }}.frame(width: 20, height: 20).id("art"){look}
                }}.frame(width: 20, height: 20).opacity(0)
                MetalView("paint", textures: [["element": "art"]]).frame(width: 20, height: 20)
            }}.frame(width: 40, height: 20).background("#000000")"##), [40., 20.]);
        page.flags = SHARP;
        let picture = pixels(&play(page, Vec::new()).1);
        [25, 35].map(|x| picture.get_pixel(x, 10).0)
    };
    assert_eq!(shown(""), [[255, 0, 0, 255], [0, 0, 255, 255]]);
    assert_eq!(shown(".preventsCapture()"), [[0, 0, 0, 255]; 2]);
}

#[test]
fn bodies_beside_a_panel_are_drawn_as_without_it() {
    let _guard = exclusive();
    let shot = |node: &str, body: &str, links: &str| {
        let mut page = Page::open(&format!(r##"
            VStack(spacing: 0) {{
                Physics(gravity: [0, 0], paused: true) {{
                    VStack {{ }}.frame(width: 60, height: 60).background("#ff0000").offset(x: 20, y: 20){body}
                    Circle().fill("#00ff00").frame(width: 20, height: 20).offset(x: 150, y: 70).body(.dynamic).joint(kind: .rope, anchor: [120, 10]{links})
                }}.frame(width: 200, height: 100)
                Scene3D(camera: .ortho(size: 4)) {{ {node}.visible(false) }}.frame(width: 200, height: 100)
            }}"##), [200.; 2]);
        page.flags = SHARP;
        pixels(&play(page, Vec::new()).1)
    };
    let (beside, soft, links) = ("Panel3D(.texture, width: 2) { Rect() }.frame(width: 100, height: 100)", ".body(.soft)", ", links: 6, width: 8");
    let drawn = shot(beside, soft, links);
    assert!(drawn == shot("Mesh(.box)", soft, links), "the panel changes the bodies");
    assert!(drawn != shot(beside, "", links), "the body is not soft");
    assert!(drawn != shot(beside, soft, ""), "the rope is not drawn");
}
