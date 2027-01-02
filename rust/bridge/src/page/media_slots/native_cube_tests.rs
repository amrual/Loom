use super::{assert_corners_near, project_corners, Matrix, Input, Kind};
use super::super::{queries, stage::Stage, step, Output, with_page_snapshot};
use loom_runtime::display::{Effect, Step};
use std::collections::BTreeMap;

fn count(bytes: &[u8], at: usize) -> usize {
    u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()) as usize
}
fn word(bytes: &[u8], at: usize) -> u64 { u64::from_le_bytes(bytes[at..at + 8].try_into().unwrap()) }
fn number(bytes: &[u8], at: usize) -> f64 { f64::from_bits(word(bytes, at)) }
fn near(got: f64, expected: f64) { assert!((got - expected).abs() < 1e-6, "{got} != {expected}"); }

#[derive(Clone, Copy, Debug)]
struct NativeFace {
    matrix: Option<Matrix>,
    q: [f64; 2],
    alpha: f64,
    visible: bool,
    moving: bool,
}
fn native_face(trailer: &[u8]) -> NativeFace {
    assert_eq!(trailer[0], 0xc1);
    let flags = trailer[1];
    assert_eq!(flags & !7, 0);
    assert_eq!(trailer.len(), 26 + if flags & 1 != 0 { 128 } else { 0 });
    let q = [number(trailer, 2), number(trailer, 10)];
    let alpha = number(trailer, 18);
    assert!(q.into_iter().all(f64::is_finite) && (0. ..=1.).contains(&alpha));
    let matrix = (flags & 1 != 0).then(|| Matrix(std::array::from_fn(|i| number(trailer, 26 + i * 8))));
    assert!(matrix.is_none_or(|m| m.0.into_iter().all(f64::is_finite)));
    NativeFace { matrix, q, alpha, visible: flags & 2 != 0, moving: flags & 4 != 0 }
}

struct Packet {
    cursor: i64,
    resets: bool,
    released: Vec<u64>,
    records: BTreeMap<u64, Vec<u8>>,
}
fn ask(stage: &Stage, mode: &str, controls: bool, cursor: i64, old_arity: usize, opt_in: Option<Input<'_>>) -> Option<Packet> {
    let kinds = [Input::Int(Kind::Media as i64)];
    let args = [Input::Text(mode), Input::List(&kinds), Input::Int(cursor), Input::Bool(controls),
        Input::List(&[]), Input::Bool(false), Input::List(&[])];
    let mut args = args[..old_arity].to_vec();
    args.extend(opt_in);
    let bytes = queries::query(stage.id, &args)?;
    let removed = count(&bytes, 12);
    let resets = removed == u32::MAX as usize;
    let released = if resets { Vec::new() } else { (0..removed).map(|i| word(&bytes, 16 + i * 8)).collect::<Vec<_>>() };
    let mut records = BTreeMap::new();
    let mut at = 16 + released.len() * 8;
    for _ in 0..count(&bytes, 8) {
        let end = at + 4 + count(&bytes, at);
        let r = &bytes[at + 4..end];
        at = end;
        assert_ne!(count(r, 0), u32::MAX as usize, "these fixtures have stationary layout frames");
        assert_eq!(r[4], Kind::Media as u8);
        assert!(records.insert(word(r, 5), r.to_vec()).is_none());
    }
    assert_eq!(at, bytes.len());
    Some(Packet { cursor: word(&bytes, 0) as i64, resets, released, records })
}

fn open(direction: &str, media: bool, decorated: bool) -> Stage {
    let (a, b) = if media { (r#"Media("a")"#, r#"Media("b")"#) } else { (r#"Rect().fill("blue")"#, r#"Rect().fill("blue")"#) };
    let (side, container, extra, window) = if decorated {
        (".offset(x: 12, y: 17).cornerRadius(5)", ".cornerRadius(9).clip().rotation(7).anchor(.topLeading)",
         r#"Media("other").frame(width: 20, height: 15).id("other").margin(leading: 260, top: 15)"#,
         r#", "box": [16, 8, 151, 60]"#)
    } else { ("", "", "", "") };
    let mut stage = Stage::open(&format!(r#"state progress = 0.0
        ZStack(alignment: .topLeading) {{
            ZStack(alignment: .topLeading) {{
                {a}.frame(width: 200, height: 120).opacity(0.625){side}.id("a")
                {b}.frame(width: 200, height: 120).opacity(0.625){side}.id("b")
            }}.frame(width: 200, height: 120).cube(["progress": progress, "direction": "{direction}", "settle": true{window}]){container}.margin(leading: 50, top: 40).id("cube")
            {extra}
        }}.frame(width: 300, height: 180).opacity(0.75)"#));
    stage.size = [300., 180.];
    stage
}

// Exact plain LoomHostLayout.placePage packet for this non-lazy, left-to-right
// fixture (presentsPlacement=true): notably no RendersFrames or LayoutOnly bit.
// Do not use Stage::place() (it has different flags/options), Stage::draw(),
// perform(), or a renderer fallback here.
fn place_and_present(stage: &Stage, flags: i64) {
    use Input::{Bool, Double, Int, List, Null, Text};
    let surface = [Double(stage.size[0]), Double(stage.size[1]), Double(stage.time), Double(1.),
        Double(2.), Int(flags), Null, Int(1)];
    let options = [Bool(false), Bool(false), Bool(false), Double(250.), Int(16384), Int(64), Bool(false), List(&[]), Null];
    let _ = stage.ask(&[Text("place"), List(&surface), List(&options), List(&[]), List(&[]), Bool(false), Int(0), Null]);
    let scope = queries::query(stage.id, &[Text("scope")]).unwrap();
    assert_eq!(scope.len(), 24);
    let (generation, revision) = (word(&scope, 0), word(&scope, 8));
    assert_eq!(generation, stage.id);
    // The Swift host adopts placedFrames before marking the revision presented.
    // The prefix of that reply is session counters, not a PageScope.
    assert!(queries::query(stage.id, &[Text("placedFrames"), Text("revision")]).unwrap().len() > 24);
    let commit = stage.ask(&[Text("present"), Int(generation as i64), Int(revision as i64), Bool(true)]);
    assert_eq!(commit, [generation, revision, revision].map(u64::to_le_bytes).concat());
    assert_eq!(queries::query(stage.id, &[Text("scope"), Bool(true)]).unwrap(), commit);
}
fn place_at(stage: &mut Stage, time: f64, progress: Option<f64>) {
    stage.time = time;
    if let Some(p) = progress { stage.set("progress", Input::Double(p)); }
    place_and_present(stage, 0);
}
fn clock(stage: &mut Stage, time: f64) {
    let bytes = [b"LPI0".as_slice(), &time.to_le_bytes()].concat();
    assert_eq!(step(stage.id, Some(&bytes), Output::Advance).state, crate::DONE);
    stage.time = time;
}

// No clip, scroll, ordinary transform or tracks in the simple fixture. The
// ordinary bytes must remain authored: the C1 trailer carries cube data only.
fn simple_trailer(r: &[u8]) -> &[u8] {
    assert_eq!(r[65], 0);
    assert_eq!((count(r, 66), count(r, 70)), (0, 0));
    assert_eq!([25, 33, 41, 49].map(|i| number(r, i)), [50., 40., 200., 120.]);
    near(number(r, 57), 0.75);
    for a in [74, 82] { near(number(r, a), 0.625); }
    let locals = count(r, 90);
    assert!(r[94..94 + locals].iter().all(|&b| b == 0));
    let leaf = 94 + locals;
    &r[leaf + 4 + count(r, leaf)..]
}
fn simple_face(r: &[u8]) -> NativeFace {
    let face = native_face(simple_trailer(r));
    assert_eq!(face.q, [150., 100.]);
    face
}
struct Host {
    cursor: i64,
    keys: [u64; 2],
    faces: [Option<NativeFace>; 2],
}
impl Host {
    fn new(stage: &Stage) -> Self {
        Self { cursor: -1, keys: ["a", "b"].map(|name| stage.identity(name)), faces: [None; 2] }
    }
    fn observe(&mut self, stage: &Stage, mode: &str) -> [NativeFace; 2] {
        let packet = ask(stage, mode, true, self.cursor, 7, Some(Input::Bool(true))).expect("opted-in control placement query");
        assert_eq!(packet.resets, self.cursor == -1, "an animation cannot reset live mounts");
        assert!(packet.released.is_empty(), "a live cube slot was released");
        self.cursor = packet.cursor;
        for (key, r) in packet.records {
            let at = self.keys.iter().position(|&id| id == key).expect("same media identity");
            self.faces[at] = Some(simple_face(&r));
        }
        // Unchanged packets retain faces. They do not release or hide a host.
        assert_eq!(self.keys, ["a", "b"].map(|name| stage.identity(name)));
        self.faces.map(Option::unwrap)
    }
}
fn corners(face: NativeFace) -> [[f64; 2]; 4] {
    project_corners([50., 40., 200., 120.], face.matrix.unwrap_or(Matrix::IDENTITY))
}
fn expect_sample(faces: [NativeFace; 2], progress: f64, visible: [bool; 2], moving: bool) {
    near(faces[0].alpha, 1. - progress);
    near(faces[1].alpha, progress);
    assert_eq!(faces.map(|face| face.visible), visible);
    assert_eq!(faces.map(|face| face.moving), [moving; 2]);
}

#[test]
fn plain_placement_promises_native_cube_settling_before_its_first_clock_tick() {
    for direction in ["right", "left"] {
        for mode in ["mediaUpdates", "mediaSlots"] {
            let mut stage = open(direction, true, false);
            place_at(&mut stage, 0., None);
            let mut host = Host::new(&stage);
            expect_sample(host.observe(&stage, mode), 0., [true, false], false);
            place_at(&mut stage, 1., Some(0.3));
            let drag = host.observe(&stage, mode);
            expect_sample(drag, 0.3, [true; 2], false);
            place_at(&mut stage, 2., Some(1.));
            // No renderer call and no clock tick between release placement
            // and this query. The host needs to know NOW that it must tick.
            let initial = host.observe(&stage, mode);
            expect_sample(initial, 0.3, [true; 2], true);
            for (prev, now) in drag.into_iter().zip(initial) {
                assert_corners_near(corners(now), corners(prev), "release starts at drag pose");
            }
            clock(&mut stage, 2.125);
            let mid = host.observe(&stage, mode);
            assert!(mid[1].alpha > 0.65 && mid[1].alpha < 1., "fade really advances: {mid:?}");
            expect_sample(mid, mid[1].alpha, [true; 2], true);
            assert!(super::max_corner_shift(corners(initial[0]), corners(mid[0])) > 5., "turn really advances");
            clock(&mut stage, 2.25);
            let end = host.observe(&stage, mode);
            expect_sample(end, 1., [false, true], false);
            assert_corners_near(corners(end[1]), corners(NativeFace { matrix: None, ..end[1] }), "flat endpoint");
            clock(&mut stage, 2.3);
            expect_sample(host.observe(&stage, mode), 1., [false, true], false);
        }
    }
}

// Locate the raw legacy trailer independently of clip/transform lengths. The
// known cube identity, side and bounds form the old wire marker.
fn legacy_boundary(r: &[u8], owner: u64, side: u32) -> usize {
    let marker = [&owner.to_le_bytes()[..], &side.to_le_bytes(),
        &[50., 40., 200., 120.].map(f64::to_le_bytes).concat()].concat();
    let at: Vec<_> = r.windows(marker.len()).enumerate().filter_map(|(i, b)| (b == marker).then_some(i)).collect();
    assert_eq!(at.len(), 1, "legacy raw owner/index/bounds marker occurs exactly once");
    assert_eq!(r[at[0] + marker.len()], 7, "legacy raw cube dictionary");
    at[0]
}

#[test]
fn native_cube_opt_in_replaces_only_the_trailer_and_keeps_legacy_arities() {
    let mut stage = open("right", true, true);
    place_at(&mut stage, 0., None);
    place_at(&mut stage, 1., Some(0.5));
    let ids = ["a", "b"].map(|name| stage.identity(name));
    let other = stage.identity("other");
    let owner = stage.identity("cube");
    for mode in ["mediaSlots", "mediaUpdates"] {
        for controls in [false, true] {
            let old = ask(&stage, mode, controls, -1, 4, None).unwrap();
            assert!(old.resets);
            for arity in 5..=7 {
                let more = ask(&stage, mode, controls, -1, arity, None).unwrap();
                assert_eq!(old.records, more.records, "legacy 4–7 item replies unchanged");
            }
            for (i, id) in ids.into_iter().enumerate() { legacy_boundary(&old.records[&id], owner, i as u32); }
        }
        let old = ask(&stage, mode, true, -1, 7, None).unwrap();
        assert_eq!(old.records.len(), 3);
        let explicit_legacy = ask(&stage, mode, true, -1, 7, Some(Input::Bool(false))).unwrap();
        assert_eq!(old.records, explicit_legacy.records);
        let new = ask(&stage, mode, true, explicit_legacy.cursor, 7, Some(Input::Bool(true))).unwrap();
        assert!(!new.resets);
        assert_eq!(new.records.len(), 2, "only cube trailer changes; the other mounted record is unchanged");
        for (i, id) in ids.into_iter().enumerate() {
            let r = &old.records[&id];
            assert!(count(r, 70) >= 1, "ordinary clip is actually present");
            let boundary = legacy_boundary(r, owner, i as u32);
            let updated = &new.records[&id];
            assert_eq!(&updated[..boundary], &r[..boundary], "ordinary frame, clips, transforms, own opacity and slot bytes are legacy verbatim");
            let face = native_face(&updated[boundary..]);
            assert_eq!(face.q, [141.5, 78.], "authored off-center box in root coordinates");
            near(face.alpha, 0.5);
            assert!(face.visible && face.matrix.is_some() && !face.moving);
        }
        let legacy_again = ask(&stage, mode, true, new.cursor, 7, None).unwrap();
        assert!(!legacy_again.resets);
        assert_eq!(legacy_again.records.len(), 2, "mode switch invalidates cube delta cache");
        for id in ids { assert_eq!(legacy_again.records[&id], old.records[&id]); }
        let full = ask(&stage, mode, true, -1, 7, Some(Input::Bool(true))).unwrap();
        assert_eq!(full.records[&other], old.records[&other], "noncube full payload unchanged");
        assert!(ask(&stage, mode, true, -1, 7, Some(Input::Int(1))).is_none());
        assert!(ask(&stage, mode, false, -1, 7, Some(Input::Bool(true))).is_none());
        assert!(ask(&stage, "movingMedia", true, -1, 7, Some(Input::Bool(true))).is_none());
    }
}

// Independent drawn reference: read renderer groups and actual fill commands.
// No runtime cube geometry helpers used by the expected side.
fn draws(stage: &Stage) -> [Option<([[f64; 2]; 4], f64)>; 2] {
    with_page_snapshot(stage.id, |s| {
        let scene = s.display.drawing().unwrap();
        let mut stack: Vec<(usize, Matrix, f64)> = Vec::new();
        let mut faces = [None; 2];
        for (i, cmd) in scene.commands.iter().enumerate() {
            while stack.last().is_some_and(|group| group.0 <= i) { stack.pop(); }
            match cmd.step {
                Step::Group { effect, end } => {
                    let (matrix, opacity) = match effect {
                        Effect::Transform(t) => (Matrix([t.a, t.b, 0., 0., t.c, t.d, 0., 0., 0., 0., 1., 0., t.tx, t.ty, 0., 1.]), 1.),
                        Effect::Project { matrix, anchor: [x, y] } => (
                            scene.matrices[matrix as usize].translated(-x, -y, 0.).concat(Matrix::IDENTITY.translated(x, y, 0.)), 1.),
                        Effect::Opacity(by) => (Matrix::IDENTITY, by),
                        _ => continue,
                    };
                    stack.push((end as usize, matrix, opacity));
                }
                Step::Fill { shell, color } => {
                    let Some(side) = ["a", "b"].iter().position(|&name| s.layout.id(s.session, cmd.element) == name) else { continue };
                    let (pose, level) = stack.iter().rev().fold((Matrix::IDENTITY, color[3]), |(m, a), &(_, outer, by)| (m.concat(outer), a * by));
                    let f = shell.frame;
                    assert!(faces[side].replace((project_corners([f.x, f.y, f.width, f.height], pose), level)).is_none());
                }
                _ => {}
            }
        }
        faces
    }).unwrap()
}

#[test]
fn native_cube_sample_matches_drawn_cube_without_ordinary_transforms() {
    for direction in ["right", "left"] {
        let (mut media, mut reference) = (open(direction, true, false), open(direction, false, false));
        for stage in [&mut media, &mut reference] { stage.draw(0., &[]); }
        let mut host = Host::new(&media);
        for (time, progress, visible) in [
            (0., None, [true, false]), (1., Some(0.01), [true, false]),
            (1.1, Some(0.5), [true; 2]), (1.2, Some(0.99), [false, true]),
            (1.3, Some(0.4), [true; 2]), (2., Some(1.), [true; 2]),
            (2.125, None, [true; 2]), (2.25, None, [false, true]),
            (3., Some(0.), [false, true]), (3.1, Some(0.2), [true; 2]),
        ] {
            for stage in [&mut media, &mut reference] {
                if let Some(p) = progress { stage.draw(time, &[("progress", Input::Double(p))]); }
                else { stage.draw(time, &[]); }
            }
            let actual = host.observe(&media, "mediaUpdates");
            let drawn = draws(&reference);
            assert_eq!(drawn.map(|s| s.is_some()), visible);
            assert_eq!(actual.map(|s| s.visible), visible);
            near(actual[0].alpha + actual[1].alpha, 1.);
            for (face, twin) in actual.into_iter().zip(drawn) {
                if let Some((want, opacity)) = twin {
                    assert_corners_near(corners(face), want, &format!("{direction} at {time}"));
                    near(face.alpha * 0.75, opacity);
                }
            }
            if time < 2. || time == 3.1 {
                // Raw face alpha survives culling; the visibility bit is separate.
                if let Some(p) = progress { expect_sample(actual, p, visible, false); }
            } else if time == 2. || time == 2.125 || time == 3. {
                assert!(actual.into_iter().all(|face| face.moving));
            }
        }
    }
}

// The presence marker distinguishes a modern host explicitly clearing the
// accessibility preference from an older host that never supplied the bit.
#[test]
fn explicit_reduce_motion_on_plain_place_preserves_unmarked_hosts_and_can_clear() {
    const HAS_REDUCE_MOTION: i64 = 1 << 29;
    const REDUCE_MOTION: i64 = 4;
    for direction in ["right", "left"] {
        let mut stage = open(direction, true, false);
        // Existing render-style callers already supply the accessibility flag.
        stage.reduces_motion = true;
        stage.draw(0., &[]);
        stage.page(|live| assert!(live.surface.reduces_motion));
        let mut host = Host::new(&stage);
        let mode = "mediaUpdates";
        expect_sample(host.observe(&stage, mode), 0., [true, false], false);
        // An older plain host does not supply the preference at all. It must
        // not clear the true value from that earlier render.
        place_at(&mut stage, 1., Some(0.3));
        stage.page(|live| assert!(live.surface.reduces_motion));
        expect_sample(host.observe(&stage, mode), 0.3, [true; 2], false);
        place_at(&mut stage, 2., Some(1.));
        stage.page(|live| assert!(live.surface.reduces_motion));
        expect_sample(host.observe(&stage, mode), 1., [false, true], false);

        // A modern plain host can explicitly clear the flag. The next normal
        // release again needs a frame, before calling the renderer or LPI0.
        stage.time = 2.1;
        place_and_present(&stage, HAS_REDUCE_MOTION);
        stage.page(|live| assert!(!live.surface.reduces_motion));
        expect_sample(host.observe(&stage, mode), 1., [false, true], false);
        stage.time = 3.;
        stage.set("progress", Input::Double(0.6));
        place_and_present(&stage, HAS_REDUCE_MOTION);
        expect_sample(host.observe(&stage, mode), 0.6, [true; 2], false);
        stage.time = 4.;
        stage.set("progress", Input::Double(0.));
        place_and_present(&stage, HAS_REDUCE_MOTION);
        expect_sample(host.observe(&stage, mode), 0.6, [true; 2], true);

        // Turning Reduce Motion on via only placement cancels the shared
        // settle; neither an old unmarked packet nor a subsequent explicit
        // clear resurrects the canceled animation.
        stage.time = 4.1;
        place_and_present(&stage, HAS_REDUCE_MOTION | REDUCE_MOTION);
        stage.page(|live| assert!(live.surface.reduces_motion));
        expect_sample(host.observe(&stage, mode), 0., [true, false], false);
        stage.time = 4.15;
        place_and_present(&stage, 0);
        stage.page(|live| assert!(live.surface.reduces_motion));
        expect_sample(host.observe(&stage, mode), 0., [true, false], false);
        stage.time = 4.2;
        place_and_present(&stage, HAS_REDUCE_MOTION);
        stage.page(|live| assert!(!live.surface.reduces_motion));
        expect_sample(host.observe(&stage, mode), 0., [true, false], false);

        // A genuinely new release still settles, using the explicit false.
        stage.time = 5.;
        stage.set("progress", Input::Double(0.3));
        place_and_present(&stage, HAS_REDUCE_MOTION);
        expect_sample(host.observe(&stage, mode), 0.3, [true; 2], false);
        stage.time = 6.;
        stage.set("progress", Input::Double(1.));
        place_and_present(&stage, HAS_REDUCE_MOTION);
        expect_sample(host.observe(&stage, mode), 0.3, [true; 2], true);
    }
}

mod lifecycle;
mod reduce_motion;
