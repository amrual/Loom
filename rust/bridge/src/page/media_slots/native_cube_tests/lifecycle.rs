use super::*;

fn lifecycle_open(hide_children: bool) -> Stage {
    let children = r#"Media("a").frame(width: 200, height: 120).opacity(0.625).id("a")
        Media("b").frame(width: 200, height: 120).opacity(0.625).id("b")"#;
    let (body, modifier) = if hide_children {
        (format!("if on {{ {children} }}"), r#".cube(["progress": progress, "direction": "right", "settle": true])"#)
    } else {
        (children.to_owned(), r#".cube(on ? ["progress": progress, "direction": "right", "settle": true] : nil)"#)
    };
    let mut stage = Stage::open(&format!(r#"state progress = 0.4
        state on = true
        ZStack(alignment: .topLeading) {{
            ZStack(alignment: .topLeading) {{ {body} }}.frame(width: 200, height: 120){modifier}.margin(leading: 50, top: 40).id("cube")
        }}.frame(width: 300, height: 180).opacity(0.75)"#));
    stage.size = [300., 180.];
    stage
}

#[test]
fn disabling_then_reenabling_cube_on_same_native_container_starts_at_new_progress() {
    for mode in ["mediaUpdates", "mediaSlots"] {
        let mut stage = lifecycle_open(false);
        place_at(&mut stage, 0., None);
        let owner = stage.identity("cube");
        let mut host = Host::new(&stage);
        expect_sample(host.observe(&stage, mode), 0.4, [true; 2], false);

        stage.time = 1.;
        stage.set("on", Input::Bool(false));
        place_and_present(&stage, 0);
        let disabled = ask(&stage, mode, true, host.cursor, 7, Some(Input::Bool(true))).unwrap();
        assert_eq!(stage.identity("cube"), owner);
        assert_eq!(["a", "b"].map(|name| stage.identity(name)), host.keys);
        assert!(!disabled.resets && disabled.released.is_empty());
        assert_eq!(disabled.records.len(), 2);
        for id in host.keys {
            assert!(simple_trailer(&disabled.records[&id]).is_empty(), "disabled cube must have no native trailer");
        }

        // Same live owner and players, but a newly attached cube is not a
        // continuation of the old modifier's motion.
        stage.time = 1.1;
        stage.set("progress", Input::Double(1.));
        stage.set("on", Input::Bool(true));
        place_and_present(&stage, 0);
        host.cursor = disabled.cursor;
        host.faces = [None; 2];
        expect_sample(host.observe(&stage, mode), 1., [false, true], false);
        assert_eq!(stage.identity("cube"), owner);
    }
}

#[test]
fn removing_all_native_faces_and_reappearing_does_not_inherit_the_old_settle() {
    for mode in ["mediaUpdates", "mediaSlots"] {
        let mut stage = lifecycle_open(true);
        place_at(&mut stage, 0., None);
        let owner = stage.identity("cube");
        let mut host = Host::new(&stage);
        expect_sample(host.observe(&stage, mode), 0.4, [true; 2], false);
        stage.time = 1.;
        stage.set("on", Input::Bool(false));
        place_and_present(&stage, 0);
        let gone = ask(&stage, mode, true, host.cursor, 7, Some(Input::Bool(true))).unwrap();
        assert_eq!(stage.identity("cube"), owner, "container survives face removal");
        stage.page(|live| assert!(["a", "b"].into_iter().all(|name| live.page.named_instance(name).is_none())));
        assert!(!gone.resets && gone.records.is_empty());
        let mut released = gone.released;
        released.sort_unstable();
        let mut expected = host.keys;
        expected.sort_unstable();
        assert_eq!(released, expected, "only the genuinely removed mounted identities release");

        // This ordinary clock can run Rust internally without a visible
        // renderer. An empty cube must not thereby reacquire a live settle.
        clock(&mut stage, 1.05);
        let empty = ask(&stage, mode, true, gone.cursor, 7, Some(Input::Bool(true))).unwrap();
        assert!(!empty.resets && empty.released.is_empty() && empty.records.is_empty());
        stage.time = 1.1;
        stage.set("progress", Input::Double(1.));
        stage.set("on", Input::Bool(true));
        place_and_present(&stage, 0);
        assert_eq!(stage.identity("cube"), owner);
        let remounted = ask(&stage, mode, true, empty.cursor, 7, Some(Input::Bool(true))).unwrap();
        assert!(!remounted.resets && remounted.released.is_empty());
        let keys = ["a", "b"].map(|name| stage.identity(name));
        assert_eq!(remounted.records.len(), 2, "both extant native mounts are supplied again");
        expect_sample(keys.map(|id| simple_face(&remounted.records[&id])), 1., [false, true], false);
        clock(&mut stage, 1.15);
        let mut host = Host { cursor: remounted.cursor, keys,
            faces: keys.map(|id| Some(simple_face(&remounted.records[&id]))) };
        expect_sample(host.observe(&stage, mode), 1., [false, true], false);
    }
}

#[test]
fn excluding_media_from_a_slot_query_does_not_discard_its_live_cube() {
    let mut stage = open("right", true, false);
    place_at(&mut stage, 0., None);
    let mut host = Host::new(&stage);
    let mode = "mediaUpdates";
    expect_sample(host.observe(&stage, mode), 0., [true, false], false);
    place_at(&mut stage, 1., Some(0.4));
    expect_sample(host.observe(&stage, mode), 0.4, [true; 2], false);
    place_at(&mut stage, 2., Some(1.));
    expect_sample(host.observe(&stage, mode), 0.4, [true; 2], true);

    // An observation that selects only fields has no native media records,
    // but that is a filter change, not removal from the document. Its own
    // slot cursor/cache can legitimately forget those omitted records.
    let kinds = [Input::Int(Kind::TextField as i64)];
    let partial = queries::query(stage.id, &[Input::Text(mode), Input::List(&kinds),
        Input::Int(host.cursor), Input::Bool(true), Input::List(&[]), Input::Bool(false),
        Input::List(&[]), Input::Bool(true)]).unwrap();
    assert_eq!(count(&partial, 8), 0);
    assert_eq!(host.keys, ["a", "b"].map(|name| stage.identity(name)));

    // Ask for media again at the very same time: the physical cube's settle
    // must not have been destroyed by the narrower observation.
    let mut back = Host::new(&stage);
    expect_sample(back.observe(&stage, mode), 0.4, [true; 2], true);
    clock(&mut stage, 2.125);
    let mid = back.observe(&stage, mode);
    assert!(mid[1].alpha > 0.7 && mid[1].alpha < 1.);
    assert!(mid.into_iter().all(|face| face.moving));
}

fn mixed_cube(media: bool) -> Stage {
    let second = if media { r#"Media("b")"# } else { r#"Rect().fill("blue")"# };
    let mut stage = Stage::open(&format!(r#"state progress = 0.4
        state on = true
        ZStack(alignment: .topLeading) {{
            ZStack(alignment: .topLeading) {{
                Rect().fill("blue").frame(width: 200, height: 120).opacity(0.625).id("a")
                if on {{ {second}.frame(width: 200, height: 120).opacity(0.625).id("b") }}
            }}.frame(width: 200, height: 120).cube(["progress": progress, "direction": "right", "settle": true]).margin(leading: 50, top: 40).id("cube")
        }}.frame(width: 300, height: 180).opacity(0.75)"#));
    stage.size = [300., 180.];
    stage
}

#[test]
fn a_real_drawn_sibling_keeps_its_settle_when_native_faces_are_removed() {
    let (mut mixed, mut drawn) = (mixed_cube(true), mixed_cube(false));
    for stage in [&mut mixed, &mut drawn] { stage.draw(0., &[]); }
    let owner = mixed.identity("cube");
    let native = mixed.identity("b");
    let mode = "mediaUpdates";
    let at = ask(&mixed, mode, true, -1, 7, Some(Input::Bool(true))).unwrap();
    assert_eq!(at.records.len(), 1);
    near(simple_face(&at.records[&native]).alpha, 0.4);
    for stage in [&mut mixed, &mut drawn] {
        stage.draw(2., &[("progress", Input::Double(1.))]);
    }
    let release = ask(&mixed, mode, true, at.cursor, 7, Some(Input::Bool(true))).unwrap();
    assert_eq!(release.records.len(), 1);
    assert!(simple_face(&release.records[&native]).moving);
    for stage in [&mut mixed, &mut drawn] {
        stage.draw(2.05, &[("on", Input::Bool(false))]);
    }
    let gone = ask(&mixed, mode, true, release.cursor, 7, Some(Input::Bool(true))).unwrap();
    assert_eq!(gone.released, vec![native]);
    assert!(gone.records.is_empty());
    assert_eq!(mixed.identity("cube"), owner);

    // The remaining actual Rect is still being rendered on the same cube.
    // Forgetting all motion merely because the native selection disappeared
    // would snap it away on the next renderer frame.
    for stage in [&mut mixed, &mut drawn] { stage.draw(2.1, &[]); }
    let (actual, level) = draws(&mixed)[0].expect("remaining real face continues its settle");
    let (expected, opacity) = draws(&drawn)[0].expect("drawn-only twin continues its settle");
    assert!(opacity > 0. && opacity < 0.75 * 0.6);
    assert_corners_near(actual, expected, "native removal did not cancel the actual drawn sibling");
    near(level, opacity);
}

#[test]
fn deferred_native_owner_is_forgotten_when_its_last_drawn_side_disappears() {
    for mode in ["mediaUpdates", "mediaSlots"] {
        let mut stage = Stage::open(r#"state progress = 0.4
            state first = true
            state rect = true
            state second = false
            ZStack(alignment: .topLeading) {
                ZStack(alignment: .topLeading) {
                    if first { Media("a").frame(width: 200, height: 120).opacity(0.625).id("a") }
                    if rect { Rect().fill("blue").frame(width: 200, height: 120).opacity(0.625).id("rect") }
                    if second { Media("b").frame(width: 200, height: 120).opacity(0.625).id("b") }
                }.frame(width: 200, height: 120).cube(["progress": progress, "direction": "right", "settle": true]).margin(leading: 50, top: 40).id("cube")
            }.frame(width: 300, height: 180).opacity(0.75)"#);
        stage.size = [300., 180.];
        place_at(&mut stage, 0., None);
        let owner = stage.identity("cube");
        let rect = stage.identity("rect");
        let first = stage.identity("a");
        let mounted = ask(&stage, mode, true, -1, 7, Some(Input::Bool(true))).unwrap();
        assert_eq!(mounted.records.len(), 1);
        let face = simple_face(&mounted.records[&first]);
        near(face.alpha, 0.6);
        assert!(face.visible && !face.moving);

        // First removal leaves an actual Rect side, so ownership cleanup
        // must be deferred rather than canceling potential drawn motion.
        stage.time = 1.;
        stage.set("first", Input::Bool(false));
        place_and_present(&stage, 0);
        let deferred = ask(&stage, mode, true, mounted.cursor, 7, Some(Input::Bool(true))).unwrap();
        assert!(!deferred.resets && deferred.records.is_empty());
        assert_eq!(deferred.released, vec![first]);
        assert_eq!(stage.identity("cube"), owner);
        assert_eq!(stage.identity("rect"), rect);

        // The last real side then goes away. A complete native observation
        // is empty even though this is still the very same cube modifier.
        stage.time = 1.1;
        stage.set("rect", Input::Bool(false));
        place_and_present(&stage, 0);
        let empty = ask(&stage, mode, true, deferred.cursor, 7, Some(Input::Bool(true))).unwrap();
        assert!(!empty.resets && empty.released.is_empty() && empty.records.is_empty());
        assert_eq!(stage.identity("cube"), owner);
        stage.page(|live| assert!(["a", "rect", "b"].into_iter().all(|name| live.page.named_instance(name).is_none())));

        // No visible renderer or LPI0 intervenes. If the deferred owner were
        // leaked, .4 -> 1 would incorrectly start a new 250ms settle here.
        stage.time = 1.2;
        stage.set("progress", Input::Double(1.));
        stage.set("first", Input::Bool(true));
        stage.set("second", Input::Bool(true));
        place_and_present(&stage, 0);
        assert_eq!(stage.identity("cube"), owner);
        let returned = ask(&stage, mode, true, empty.cursor, 7, Some(Input::Bool(true))).unwrap();
        assert!(!returned.resets && returned.released.is_empty());
        assert_eq!(returned.records.len(), 2);
        let ids = ["a", "b"].map(|name| stage.identity(name));
        expect_sample(ids.map(|id| simple_face(&returned.records[&id])), 1., [false, true], false);
    }
}
