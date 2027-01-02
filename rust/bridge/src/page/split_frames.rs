use super::{
    accessibility_in,
    input::{list, number, packet, text},
    motion,
    stage::Stage,
};
use crate::split::{
    self, LoomSplitAsk, LoomSplitHost, LoomSplitInsets, LoomSplitPlan,
};
use loom_runtime::{
    model::Frame,
    session::Input::{Bool, Double, Int, List, Null, Record, Text as Words},
};

const SPLIT: &str = include_str!("../../../compiler/plans/SplitLayout.loom");
const LIVE: LoomSplitInsets = LoomSplitInsets { top: 0., leading: 0., bottom: 0., trailing: 0., is_live: true };

struct Window {
    id: u64,
    stage: Stage,
    now: f64,
    has_owner: bool,
}

impl Drop for Window {
    fn drop(&mut self) {
        crate::free(self.id);
    }
}

impl Window {
    fn open(now: f64) -> Self {
        let mut window = Self { id: 0, stage: Stage::open(SPLIT), now, has_owner: false };
        window.stage.size = [1000., 300.];
        let plan = split::tell(0, window.stage.id, LoomSplitHost { now, ..split::tests::host(false) }, LoomSplitAsk::default(), None, None);
        let _ = split::decode_acts(plan.acts);
        window.id = plan.state.id;
        for (index, min) in [300., 0.].into_iter().enumerate() {
            window.tell(LoomSplitAsk { kind: 1, pane: index as u64 + 1, index, min, max: min, ..Default::default() });
        }
        window.lay_out();
        window
    }

    fn tell(&self, ask: LoomSplitAsk) -> (LoomSplitPlan, Vec<u32>) {
        let host = LoomSplitHost { now: self.now, has_owner: self.has_owner, ..split::tests::host(false) };
        let plan = split::tell(self.id, self.stage.id, host, ask, Some(&[LIVE; 2]), None);
        let acts = split::decode_acts(plan.acts);
        (plan, acts.iter().map(|act| act.kind).collect())
    }

    fn lay_out(&self) {
        self.tell(LoomSplitAsk { kind: 9, ..Default::default() });
    }

    fn slide_the_list_to(&self, width: f64) {
        self.tell(LoomSplitAsk { kind: 7, animated: true, ..Default::default() });
        self.tell(LoomSplitAsk { kind: 3, pane: 1, sizes: true, min: width, max: width, ..Default::default() });
        self.lay_out();
        self.tell(LoomSplitAsk { kind: 8, ..Default::default() });
    }

    fn list(&self) -> Frame {
        let element = self.stage.element("pane:1");
        self.stage.page(|live| live.page.snapshot().unwrap().layout.layout.tree.n(element).frame)
    }

    fn steps(&self) -> usize {
        self.stage.page(|live| live.page.session().effects().len())
    }

    fn moves(&self) -> bool {
        let answer = motion(self.stage.id);
        let is_moving = crate::find::<Vec<u8>>(answer.id).unwrap()[0] & 1 != 0;
        assert!(crate::free(answer.id));
        is_moving
    }
}

#[test]
fn the_page_places_the_panes_and_rests() {
    let mut window = Window::open(f64::NAN);
    assert_eq!(window.stage.draw(0., &[]), None);
    assert_eq!((window.list(), window.steps()), (Frame { x: 0., y: 0., width: 300., height: 300. }, 0));
    assert!(!window.moves());
}

#[test]
fn the_divider_reports_one_grab_then_movement_and_release() {
    let mut window = Window::open(0.);
    window.tell(LoomSplitAsk {
        kind: 4,
        mode: 1,
        ..Default::default()
    });
    window.lay_out();
    window.stage.draw(0., &[]);
    let stage = &window.stage;
    let press = |point: [f64; 2]| {
        let [x, y] = point.map(Double);
        stage
            .events(point, &[&[Int(0), x, y, Int(1)], &[Int(17), x, y]])
            .1
    };
    let move_pointer = |point: [f64; 2]| {
        let [x, y] = point.map(Double);
        stage
            .events(
                point,
                &[
                    &[Int(18), x, y, Double(3.), Int(0)],
                    &[Int(6), x, y, Double(3.)],
                ],
            )
            .1
    };
    let release = |point: [f64; 2]| {
        let [x, y] = point.map(Double);
        stage
            .events(
                point,
                &[
                    &[Int(19), x, y, Double(3.), Int(0)],
                    &[Int(1), x, y, Null, Bool(false)],
                ],
            )
            .1
    };

    let divider = [300., 100.];
    assert!(press(divider).is_empty());
    assert_eq!(move_pointer([318., 107.]), ["grab 18 7 5 100"]);
    assert_eq!(move_pointer([1020., 114.]), ["drag 720 14"]);
    assert_eq!(move_pointer(divider), ["drag 0 0"]);
    assert_eq!(release(divider), ["release"]);
    assert!(press(divider).is_empty());
    assert_eq!(release(divider), ["release"]);

    assert!(press([200., 100.]).is_empty());
    assert!(move_pointer(divider).is_empty());
    assert!(release(divider).is_empty());
}

#[test]
fn a_slide_runs_with_the_frames_of_the_page_and_the_host_asks_only_for_what_the_app_does() {
    let mut window = Window::open(f64::NAN);
    window.stage.draw(0., &[]);
    window.slide_the_list_to(400.);
    assert!(window.moves());
    let mut seams = vec![300.];
    while window.moves() {
        assert!(seams.len() < 1000, "the slide ends");
        std::thread::sleep(std::time::Duration::from_millis(5));
        let time = window.stage.time + 0.01;
        window.stage.draw(time, &[]);
        assert_eq!(window.steps(), 1, "each frame wakes the host once");
        let (_, acts) = window.tell(LoomSplitAsk::default());
        assert!(acts.iter().all(|kind| [2, 5, 16].contains(kind)), "no pane is placed by the host: {acts:?}");
        if acts.contains(&2) {
            window.lay_out();
        }
        seams.push(window.list().width);
        window.stage.draw(time, &[]);
        assert_eq!((window.list().width, window.steps()), (seams[seams.len() - 1], 0), "one frame is one step");
    }
    assert!(seams.is_sorted() && seams.iter().any(|&seam| seam > 300. && seam < 400.), "{seams:?}");
    window.stage.draw(100., &[]);
    assert_eq!((window.list().width, window.steps()), (400., 0));
}

#[test]
fn a_pane_in_the_page_of_its_owner_slides_in_when_only_the_display_gives_frames() {
    let mut window = Window::open(f64::NAN);
    window.has_owner = true;
    window.stage.on_mac = true;
    window.stage.draw(0., &[]);
    assert_eq!(super::advance_display(window.stage.id, 0.01), Some(true));
    window.tell(split::tests::slide_in(3, 300.));
    window.lay_out();
    window.stage.draw(0.02, &[]);
    assert!(window.moves());
    while window.moves() {
        let time = window.stage.time + 0.01;
        assert!(time < 10., "the slide ends");
        assert_eq!(super::advance_display(window.stage.id, time), Some(false));
        std::thread::sleep(std::time::Duration::from_millis(5));
        window.stage.draw(time, &[]);
        assert_eq!(window.steps(), 1);
        assert!(!window.tell(LoomSplitAsk::default()).1.contains(&19), "a step draws nothing in the page of the split view");
    }
    assert_eq!(super::advance_display(window.stage.id, 20.), Some(true));
}

#[test]
fn a_clock_of_the_host_moves_nothing_on_its_own() {
    let mut window = Window::open(0.);
    window.stage.draw(0., &[]);
    window.slide_the_list_to(400.);
    window.stage.draw(1., &[]);
    assert_eq!((window.list().width, window.moves()), (300., false));
    for now in [0., 9., 9.1] {
        window.now = now;
        window.tell(LoomSplitAsk { kind: 11, ..Default::default() });
    }
    window.stage.draw(1., &[]);
    assert!(window.list().width > 300. && window.list().width < 400.);
}

#[test]
fn a_command_to_the_page_sees_the_panes_that_were_told_before_it() {
    let window = Window::open(f64::NAN);
    window.stage.set("wallpaper", loom_runtime::session::Input::Null);
    assert!(window.stage.value("view").contains("pane:1"));
}

fn told<T>(stage: &Stage, width: f64, read: impl Fn(&[loom_runtime::session::Input<'_>]) -> Option<T>) -> Vec<T> {
    let answer = accessibility_in(stage.id, false, Frame { x: 0., y: 0., width, height: 300. }, &[]);
    assert_eq!(answer.state, crate::DONE);
    let tree = crate::find::<Vec<u8>>(answer.id).unwrap();
    assert!(crate::free(answer.id));
    let end = 12 + u32::from_le_bytes(tree[8..12].try_into().unwrap()) as usize;
    packet(&tree[12..end], |root| list(root)?.iter().map(|&row| read(list(row)?)).collect()).unwrap()
}

#[test]
fn the_access_tree_names_the_mounts_of_the_panes_and_of_nothing_else() {
    let mut window = Window::open(f64::NAN);
    let mut names = |panes: &[(&str, [f64; 4])]| {
        let frames: Vec<_> = panes.iter().map(|&(_, frame)| frame.map(Double)).collect();
        let panes: Vec<_> = panes.iter().zip(&frames).map(|(&(slot, _), frame)| [("slot", Words(slot)), ("z", Int(0)), ("frame", List(frame))]).collect();
        let panes: Vec<_> = panes.iter().map(|pane| Record(pane)).collect();
        window.stage.set("view", Record(&[
            ("panes", List(&panes)),
            ("handle", List(&[Double(300.), Double(0.), Double(8.), Double(300.)])),
            ("backdrop", Record(&[("x", Double(0.)), ("alpha", Double(0.5))])),
            ("trailing", List(&[Double(700.), Double(0.), Double(300.), Double(300.)])),
            ("trailingCorner", Double(8.)),
            ("moves", Bool(false)),
        ]));
        window.stage.time += 1.;
        window.stage.draw(window.stage.time, &[]);
        let mut mounts = told(&window.stage, 1000., |row| Some((text(row[0])?.to_owned(), number(row[4])?)));
        mounts.sort_by(|a, b| a.0.cmp(&b.0));
        mounts
    };
    let (side, chat) = (("pane:1", [0., 0., 300., 300.]), ("pane:2", [300., 0., 400., 300.]));
    let mount = |name: &str, width: f64| (name.to_owned(), width);
    assert_eq!(names(&[side, chat]), [mount("pane:1", 300.), mount("pane:2", 400.), mount("trailing", 300.)]);
    assert_eq!(names(&[("pane:1", [0., 0., 0., 300.]), chat]), [mount("pane:1", 0.), mount("pane:2", 400.), mount("trailing", 300.)]);
    assert_eq!(names(&[side]), [mount("pane:1", 300.), mount("trailing", 300.)]);
}
