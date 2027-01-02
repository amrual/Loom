use super::guard;
use crate::{LoomBridgeAnswer, border::lend_mut, find, keep, navigation};
use loom_motion::pages::{PageMetrics, StageGeometry, SwipeBackPlan};
use loom_motion::stack::{Change, Command, Departure, Outcome, Plan, Push, Stack, Style};
use std::sync::{Mutex, PoisonError};

fn with<T: Default>(stack: u64, work: impl FnOnce(&mut Stack) -> T) -> T {
    find::<Mutex<Stack>>(stack)
        .map(|stack| work(&mut stack.lock().unwrap_or_else(PoisonError::into_inner)))
        .unwrap_or_default()
}

fn insert(stack: u64, screen: u64, index: isize, replace_root: bool, out: Option<&mut [u64]>) -> OutcomeOutput {
    let (stack, state) = if stack == 0 {
        let state = keep(|_: &Mutex<Stack>| 0, || Some(Mutex::new(Stack::new(screen))));
        (state.id, state)
    } else {
        (stack, LoomBridgeAnswer::default())
    };
    with(stack, |stack| {
        let mut outcome = Outcome::default();
        if replace_root && let Some(&root) = stack.screens().first() && root != screen {
            outcome = stack.apply(Command::Drop(root));
        }
        stack.apply(Command::Insert(screen, index));
        OutcomeOutput { state, ..output(stack, outcome, out) }
    })
}

#[repr(C)]
struct PushInput {
    animated: bool,
    clears: bool,
    shows_default: bool,
    immediate: bool,
    always: bool,
    primary: bool,
    main: bool,
    requested: bool,
    style: u8,
}

impl From<PushInput> for Push {
    fn from(push: PushInput) -> Self {
        Self {
            animated: push.animated,
            clears: push.clears,
            shows_default: push.shows_default,
            immediate: push.immediate,
            always: push.always,
            primary: push.primary,
            main: push.main,
            requested: push.requested.then(|| Style::from(push.style)),
        }
    }
}

#[repr(C)]
#[derive(Default)]
struct OutcomeOutput {
    state: LoomBridgeAnswer,
    show: u64,
    drop_after: u64,
    count: usize,
    removed: usize,
    style: u8,
    release: u8,
    empty_back: bool,
    unchanged: bool,
}

fn output(stack: &Stack, outcome: Outcome, out: Option<&mut [u64]>) -> OutcomeOutput {
    let screens = stack.screens();
    let removed = outcome.removed.screens();
    let mut written = 0;
    if let Some((kept, rest)) = out.and_then(|out| out.split_at_mut_checked(screens.len())) {
        kept.copy_from_slice(screens);
        if let Some(retired) = rest.get_mut(..removed.len()) {
            retired.copy_from_slice(removed);
            written = removed.len();
        }
    }
    OutcomeOutput {
        state: LoomBridgeAnswer::default(),
        show: outcome.show,
        drop_after: outcome.drop_after,
        count: screens.len(),
        removed: written,
        style: outcome.style as u8,
        release: outcome.release as u8,
        empty_back: outcome.empty_back,
        unchanged: false,
    }
}

fn apply(stack: u64, command: Command, out: Option<&mut [u64]>) -> OutcomeOutput {
    with(stack, |stack| {
        let outcome = stack.apply(command);
        output(stack, outcome, out)
    })
}

#[repr(C)]
#[derive(Default)]
struct Target {
    root: u64,
    close: bool,
    empty: bool,
    shows_root: bool,
    animated: bool,
}

fn retain(stack: u64, index: isize, target: Target, out: Option<&mut [u64]>) -> OutcomeOutput {
    if target.root == 0 {
        return apply(stack, Command::Keep(index.max(0) as usize), out);
    }
    with(stack, |stack| {
        let destination = navigation::target(
            target.close, target.empty, index, !target.close && !target.empty,
            stack.screens().len() as isize, stack.locked(), target.shows_root,
        );
        let outcome = match destination {
            -2 => {
                let mut outcome = stack.to_root(target.root);
                if target.animated {
                    outcome.style = Style::Pop;
                }
                outcome
            }
            -1 => return OutcomeOutput { unchanged: true, count: stack.screens().len(), ..Default::default() },
            i => {
                let show = stack.screens()[i as usize];
                Outcome { show, ..stack.apply(Command::Keep(i as usize + 1)) }
            }
        };
        output(stack, outcome, out)
    })
}

fn lock(stack: u64, locked: bool) -> u64 {
    with(stack, |stack| {
        stack.apply(Command::Lock(locked));
        stack.displayed()
    })
}

#[repr(C)]
#[derive(Default)]
struct FinishOutput {
    current: bool,
    left: bool,
    departure: u8,
}

fn finish(
    stack: u64,
    turn: u64,
    animated: bool,
    keeps: bool,
    previous_keeps: bool,
) -> FinishOutput {
    with(stack, |stack| FinishOutput {
        current: stack.is_current(turn),
        left: stack.has_left(turn),
        departure: match stack.depart(turn, animated, keeps, previous_keeps) {
            Departure::Release => 0,
            Departure::Detach => 1,
            Departure::Stay => 2,
        },
    })
}

#[repr(C)]
struct PageInput {
    keep: f64,
    inset: f64,
    full: bool,
}

impl From<PageInput> for PageMetrics {
    fn from(page: PageInput) -> Self {
        Self {
            keep_left: page.keep,
            inset_left: page.inset,
            full_slide: page.full,
            ..Self::default()
        }
    }
}

#[repr(C)]
struct StageInput {
    width: f64,
    exit_x: f64,
    leading: f64,
    trailing: f64,
    depth: f64,
}

impl From<StageInput> for StageGeometry {
    fn from(stage: StageInput) -> Self {
        Self {
            width: stage.width,
            exit_x: stage.exit_x,
            leading: stage.leading,
            trailing: stage.trailing,
            depth: stage.depth,
        }
    }
}

fn given(value: f64) -> Option<f64> {
    (!value.is_nan()).then_some(value)
}

#[repr(C)]
struct ChangeInput {
    stage: StageInput,
    incoming: PageInput,
    outgoing: PageInput,
    base: f64,
    section: f64,
    shift: f64,
    from: f64,
    finger: f64,
    push: bool,
    attached: bool,
}

#[repr(C)]
#[derive(Default)]
struct PlanOutput {
    turn: u64,
    incoming_from: f64,
    incoming_to: f64,
    outgoing_from: f64,
    outgoing_to: f64,
    duration: f64,
    fade_duration: f64,
    incoming_backdrop: f32,
    outgoing_backdrop: f32,
    alpha: f32,
    fades_incoming: bool,
    parks_first: bool,
    covers: bool,
}

fn plan(stack: u64, screen: u64, input: ChangeInput) -> PlanOutput {
    let stage = StageGeometry::from(input.stage);
    let section = given(input.section);
    let shift = given(input.shift);
    if stack == 0 {
        let swipe = SwipeBackPlan::new(stage, input.incoming.into(), input.outgoing.into(), shift);
        let duration = section.unwrap_or_else(|| stage.scaled(input.base));
        return PlanOutput {
            incoming_to: swipe.active_rest_x,
            outgoing_to: swipe.previous_rest_x(),
            duration,
            fade_duration: duration / 2.,
            alpha: 1.,
            covers: swipe.covers_previous,
            ..Default::default()
        };
    }
    let finger = given(input.finger);
    let plan = Plan::new(
        stage,
        Change {
            push: input.push,
            interactive: finger.is_some(),
            attached: input.attached,
            base: input.base,
            section,
            shift,
            from: input.from,
            finger,
        },
        input.incoming.into(),
        input.outgoing.into(),
    );
    PlanOutput {
        turn: with(stack, |stack| stack.transition(screen)),
        incoming_from: plan.incoming_from,
        incoming_to: plan.incoming_to,
        outgoing_from: plan.outgoing_from,
        outgoing_to: plan.outgoing_to,
        duration: plan.duration,
        fade_duration: plan.fade_duration,
        incoming_backdrop: plan.incoming_backdrop.unwrap_or(-1.),
        outgoing_backdrop: plan.outgoing_backdrop.unwrap_or(-1.),
        alpha: plan.alpha,
        fades_incoming: plan.fades_incoming,
        parks_first: plan.parks_first,
        covers: false,
    }
}

#[repr(C)]
#[derive(Default)]
struct SwipeOutput {
    active: f64,
    previous: f64,
    travelled: f64,
    active_rest: f64,
    previous_rest: f64,
    opacity: f32,
    covers: bool,
}

fn swipe(
    stage: StageInput,
    active: PageInput,
    previous: PageInput,
    shift: f64,
    delta: f64,
) -> SwipeOutput {
    let plan = SwipeBackPlan::new(stage.into(), active.into(), previous.into(), given(shift));
    let frame = plan.frame(delta);
    SwipeOutput {
        active: frame.active_x,
        previous: frame.previous_x,
        travelled: frame.travelled,
        active_rest: plan.active_rest_x,
        previous_rest: plan.previous_rest_x(),
        opacity: frame.active_opacity,
        covers: plan.covers_previous,
    }
}

control_calls! {
    fn loom_stack_insert(stack:u64,screen:u64,index:isize,replace_root:bool,screens:*mut u64,capacity:usize) -> OutcomeOutput = OutcomeOutput::default(),
        lend_mut(screens,capacity,|out|insert(stack,screen,index,replace_root,out));
    fn loom_stack_remove(stack:u64,screen:u64,root:u64,up_next:bool,screens:*mut u64,capacity:usize) -> OutcomeOutput = OutcomeOutput::default(),
        lend_mut(screens,capacity,|out|apply(stack,Command::Remove { screen, empty: root, up_next },out));
    fn loom_stack_keep(stack:u64,index:isize,target:Target,screens:*mut u64,capacity:usize) -> OutcomeOutput = OutcomeOutput::default(),
        lend_mut(screens,capacity,|out|retain(stack,index,target,out));
    fn loom_stack_push(stack:u64,screen:u64,root:u64,push:PushInput,screens:*mut u64,capacity:usize) -> OutcomeOutput = OutcomeOutput::default(),
        lend_mut(screens,capacity,|out|apply(stack,Command::Push(screen,root,push.into()),out));
    fn loom_stack_back(stack:u64,style:u8,default_empty:u64,animated:bool,main:bool,always:bool,forced:bool,screens:*mut u64,capacity:usize) -> OutcomeOutput = OutcomeOutput::default(),
        lend_mut(screens,capacity,|out|apply(stack,Command::Back { style: Style::from(style), animated, default_empty, main, always, forced },out));
    fn loom_stack_lock(stack:u64,locked:bool,request:navigation::Request) -> navigation::Transition = Default::default(),
        request.transition(if stack == 0 { 0 } else { lock(stack,locked) });
    fn loom_stack_plan(stack:u64,screen:u64,input:ChangeInput) -> PlanOutput = PlanOutput::default(), plan(stack,screen,input);
    fn loom_stack_finish(stack:u64,turn:u64,animated:bool,keeps:bool,previous_keeps:bool) -> FinishOutput = FinishOutput::default(), finish(stack,turn,animated,keeps,previous_keeps);
    fn loom_stack_unlock(stack:u64,turn:u64) -> bool = false, with(stack,|stack|{stack.unlock(turn); stack.locked()});
    fn loom_stack_swipe(stage:StageInput,active:PageInput,previous:PageInput,shift:f64,delta:f64) -> SwipeOutput = SwipeOutput::default(), swipe(stage,active,previous,shift,delta);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transition_resolves_attachment_swipe_interruption_and_departure_together() {
        let stack = insert(0, 9, 0, false, None).state.id;
        let step = |style: Style, attached, swiping, leaves, keep| {
            let request = navigation::Request { style: style as u8, attached, swiping, leaves, keep };
            loom_stack_lock(stack, true, request)
        };
        let detached = step(Style::Push, false, true, true, 0.);
        assert_eq!((detached.displayed, detached.motion), (9, Style::None as u8));
        assert!(!detached.animated && !detached.aborts_swipe && detached.removes_previous);
        let push = step(Style::Push, true, true, false, 10.);
        assert!(push.animated && push.aborts_swipe && push.removes_previous);
        let pop = step(Style::Pop, true, true, false, 0.);
        assert!(pop.animated && !pop.aborts_swipe && !pop.removes_previous);
        let instant = step(Style::None, true, false, false, 0.);
        assert!(!instant.animated && instant.aborts_swipe);
        assert!(crate::free(stack));
    }

    #[test]
    fn destinations_distinguish_close_empty_and_index_while_locked() {
        let stack = insert(0, 1, 0, false, None).state.id;
        insert(stack, 2, 1, false, None);
        insert(stack, 3, 2, false, None);
        lock(stack, true);
        let mut screens = [0; 3];
        let close = Target { root: 1, close: true, animated: true, ..Default::default() };
        let stayed = retain(stack, 0, close, Some(&mut screens));
        assert!(stayed.unchanged);
        assert_eq!((stayed.show, stayed.count), (0, 3));
        assert!(with(stack, |s| s.screens() == [1, 2, 3]));
        for index in [3, isize::MAX, -1] {
            let target = Target { root: 1, shows_root: true, ..Default::default() };
            let stayed = retain(stack, index, target, None);
            assert_eq!((stayed.show, stayed.count), (0, 3));
        }
        let indexed = retain(stack, 1, Target { root: 1, ..Default::default() }, Some(&mut screens));
        assert_eq!((indexed.show, indexed.count, indexed.release, indexed.style), (2, 2, 0, Style::None as u8));
        assert_eq!((screens, indexed.removed), ([1, 2, 3], 1));
        let target = Target { root: 4, empty: true, animated: true, ..Default::default() };
        let reset = retain(stack, 0, target, Some(&mut screens));
        assert_eq!((reset.show, reset.count, reset.release, reset.style), (4, 1, 2, Style::Pop as u8));
        assert_eq!((screens, reset.removed), ([4, 1, 2], 2));
        assert!(crate::free(stack));
    }

    #[test]
    fn replacing_a_root_and_revisiting_a_screen_preserve_identity() {
        let stack = insert(0, 1, 0, false, None).state.id;
        insert(stack, 2, 1, false, None);
        insert(stack, 3, 2, false, None);
        let mut screens = [0; 3];
        let replaced = insert(stack, 3, 0, true, Some(&mut screens));
        assert_eq!(replaced.count, 2);
        assert_eq!((screens, replaced.removed), ([3, 2, 1], 1));
        with(stack, |s| s.transition(2));
        let indexed = retain(stack, 1, Target { root: 3, ..Default::default() }, None);
        assert_eq!((indexed.show, indexed.count), (2, 2));
        let root = retain(stack, isize::MIN, Target { root: 3, ..Default::default() }, None);
        assert_eq!((root.show, root.count, root.style), (3, 1, Style::None as u8));
        assert!(crate::free(stack));
    }

    #[test]
    fn retained_and_retired_screens_share_the_original_buffer() {
        let stack = insert(0, 1, 0, false, None).state.id;
        let mut screens = [0; 6];
        for i in 2..=4 {
            insert(stack, i, isize::MAX, false, None);
        }
        let mut check = |command, kept: &[u64], removed: &[u64]| {
            let result = apply(stack, command, Some(&mut screens));
            assert_eq!(result.count, kept.len());
            assert_eq!(result.removed, removed.len());
            assert_eq!(&screens[..kept.len()], kept);
            assert_eq!(&screens[kept.len()..kept.len() + removed.len()], removed);
        };
        check(Command::Insert(2, 3), &[1, 3, 4, 2], &[]);
        check(Command::Remove { screen: 2, empty: 1, up_next: true }, &[1, 3, 4, 2], &[]);
        check(Command::Remove { screen: 2, empty: 1, up_next: false }, &[1, 3, 4], &[2]);
        check(Command::Push(4, 5, Push { clears: true, ..Push::default() }), &[5, 4], &[1, 3]);
        let back = Command::Back {
            style: Style::Pop, animated: true, default_empty: 5, main: true, always: false, forced: false,
        };
        check(back, &[5], &[4]);
        check(back, &[5], &[]);
        check(Command::Remove { screen: 5, empty: 1, up_next: true }, &[1], &[5]);
        check(Command::Keep(0), &[], &[1]);
        check(Command::Push(2, 1, Push { primary: true, ..Push::default() }), &[1, 2], &[]);
        assert!(crate::free(stack));
    }

    #[test]
    fn cancelling_a_swipe_settles_both_pages_without_starting_a_turn() {
        let settle = |keep, section, shift| loom_stack_plan(0, 0, ChangeInput {
            stage: StageInput { width: 800., exit_x: 800., leading: 240., trailing: 0., depth: 3. },
            incoming: PageInput { keep, inset: 4., full: false },
            outgoing: PageInput { keep: 0., inset: 2., full: false },
            base: 0.4, section, shift, from: 0., finger: f64::NAN, push: false, attached: true,
        });
        let normal = settle(0., f64::NAN, f64::NAN);
        assert_eq!((normal.turn, normal.incoming_to, normal.outgoing_to), (0, 4., -185.));
        assert_eq!((normal.duration, normal.fade_duration, normal.alpha), (0.52, 0.26, 1.));
        assert!(normal.covers);
        let section = settle(800., 0.25, 60.);
        assert_eq!((section.duration, section.fade_duration, section.outgoing_to), (0.25, 0.125, -58.));
        assert!(section.covers);
        let pinned = settle(200., 0., 60.);
        assert_eq!((pinned.duration, pinned.incoming_to, pinned.outgoing_to), (0., 204., 2.));
        assert!(!pinned.covers);
    }

    #[test]
    fn navigation_plan_commits_the_turn_finished_by_the_host() {
        let stack = insert(0, 1, 0, false, None).state.id;
        insert(stack, 2, 1, false, None);
        let page = || PageInput { keep: 0., inset: 0., full: false };
        let plan = loom_stack_plan(stack, 2, ChangeInput {
            stage: StageInput { width: 400., exit_x: 400., leading: 0., trailing: 0., depth: 4. },
            incoming: page(), outgoing: page(), base: 0.4, section: f64::NAN, shift: f64::NAN,
            from: 0., finger: f64::NAN, push: true, attached: false,
        });
        assert_eq!((plan.incoming_from, plan.outgoing_to, plan.duration), (400., -100., 0.4));
        assert_eq!(with(stack, |s| (s.displayed(), s.locked())), (2, true));
        assert!(loom_stack_finish(stack, plan.turn, true, false, false).current);
        assert!(!loom_stack_unlock(stack, plan.turn));
        assert!(crate::free(stack));
    }

    #[test]
    fn every_command_answers_with_the_screens_it_left() {
        let mut screens = [0; 4];
        let count = |outcome: OutcomeOutput| outcome.count;
        let opened = insert(0, 1, 0, false, None);
        let stack = opened.state.id;
        assert_eq!(count(opened), 1);
        assert_eq!(count(insert(stack, 2, isize::MAX, false, Some(&mut screens))), 2);
        assert_eq!(screens[..2], [1, 2]);
        assert_eq!(count(apply(stack, Command::Keep(1), Some(&mut screens))), 1);
        assert_eq!(screens[..1], [1]);
        assert_eq!(loom_stack_lock(stack, true, navigation::Request::default()).displayed, 1);
        assert!(with(stack, |stack| stack.locked()));
        assert_eq!(count(apply(stack, Command::Keep(0), Some(&mut screens))), 0);
        assert!(crate::free(stack));
    }
}
