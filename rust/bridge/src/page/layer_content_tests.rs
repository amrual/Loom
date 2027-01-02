use super::{
    queries::query,
    stage::{Reply, Stage},
};
use loom_runtime::{
    controls::Point,
    model::Value,
    session::Input::{Double, Text},
};

#[test]
fn clicks_follow_offset_views() {
    let mut page = Stage::open(
        r#"
        state n = 0
        HStack { Rect().frame(width: 20, height: 20).fill("red").offset(x: 40).onTap { n += 1 }.id("r") }
    "#,
    );
    page.size = [100., 20.];
    page.draw(0., &[]);
    let id = page.instance("r");
    let frame = page.page(|live| live.page.unposed_frame(id).unwrap());
    let x = frame.x + frame.width / 2.;
    let y = frame.y + frame.height / 2.;
    let takes = |x| query(page.id, &[Text("takesClick"), Double(x), Double(y)]).unwrap();
    assert_eq!(takes(x), [0]);
    assert_eq!(takes(x + 40.), [1]);
    page.click([x + 40., y]);
    page.page(|live| {
        let hits = live.page.transformed_hits_at(Point { x: x + 40., y }, &[]).unwrap();
        assert_eq!(hits[0].instance, id);
    });
    assert_eq!(page.value("n"), "1");
}

#[test]
fn clicking_a_toggle_runs_its_handlers() {
    let mut page = Stage::open(
        r#"
        state on = false
        state seen = false
        state taps = 0
        VStack(spacing: 0) {
            Toggle(value: on).onChange { seen = newValue }.id("plain")
            Toggle(isOn: $on).onTap { taps += 1 }.id("bound")
        }
    "#,
    );
    page.size = [100., 100.];
    page.draw(0., &[]);
    for name in ["plain", "bound"] {
        let frame = page.look(name).frame;
        let x = frame.x + frame.width / 2.;
        let y = frame.y + frame.height / 2.;
        assert_eq!(
            query(page.id, &[Text("takesClick"), Double(x), Double(y)]).unwrap(),
            [1]
        );
        page.click([x, y]);
        let bound = name == "bound";
        page.page(|live| {
            let state = live.page.session().state();
            assert_eq!(state[1], Value::Bool(true));
            assert_eq!(state[0], Value::Bool(bound));
        });
        assert_eq!(page.value("taps"), if bound { "1" } else { "0" });
    }
}

#[test]
fn shader_modifiers_compile_to_one_property() {
    let mut page = Stage::open(include_str!("../../../../Tests/Fixtures/shader-modifiers.loom"));
    page.draw(0., &[]);
    page.page(|live| {
        let s = live.page.snapshot().unwrap();
        let values = s.session.values();
        let shaders: Vec<_> = s
            .session
            .instances()
            .iter()
            .enumerate()
            .filter_map(|(index, view)| {
                let props = view.properties.slice(s.session.properties()).unwrap();
                let mut matches = props.iter().filter(|p| p.key == loom_compiler::PropKey::Shader as u16);
                let shader = matches.next()?.value;
                assert!(matches.next().is_none());
                Some((index, shader))
            })
            .collect();
        assert_eq!(shaders.len(), 3);
        let (index, wave) = shaders[0];
        assert_eq!(values.text(values.lookup(wave, "value").unwrap()).unwrap(), "wave");
        assert_eq!(values.lookup(wave, "animated").unwrap(), Value::Bool(true));
        let Value::List(args) = values.lookup(wave, "args").unwrap() else {
            panic!()
        };
        assert_eq!(values.list(args).unwrap().len(), 4);
        assert_eq!(values.lookup(shaders[2].1, "fill").unwrap(), Value::Bool(true));
        assert!(s.layout.element_needs_layer(s.layout.element(index).unwrap()));
    });
}

#[test]
fn overlapping_segments_include_the_icon_in_their_frames() {
    let widths = |source| {
        let mut page = Stage::open(source);
        page.size = [600., 200.];
        page.reduces_motion = true;
        page.draw(0., &[]);
        let selection = query(page.id, &[Text("segmentSelection"), Text("s")]).unwrap();
        let mut selected = Reply(&selection);
        selected.count();
        selected.byte();
        selected.numbers::<4>();
        let slots = query(page.id, &[Text("segmentSlots"), Text("s")]).unwrap();
        let mut reply = Reply(&slots);
        reply.numbers::<4>();
        assert_eq!(reply.count(), 2);
        let widths = [reply.numbers::<4>()[2], reply.numbers::<4>()[2]];
        assert!(reply.0.is_empty());
        widths
    };
    let plain = widths(
        r#"VStack(alignment: .leading) { Segments(titles: [["id": "a", "title": "One"], ["id": "b", "title": "Two"]], selected: 0, overlapping: true).id("s") }"#,
    );
    let icons = widths(
        r#"VStack(alignment: .leading) { Segments(titles: [["id": "a", "title": "One", "icon": "icon:a"], ["id": "b", "title": "Two"]], selected: 0, overlapping: true).id("s") }"#,
    );
    assert_eq!(icons, [plain[0] + 20., plain[1]]);
}

#[test]
fn a_document_sets_the_host_options_of_its_view() {
    for (source, delay, follows) in [
        (
            "meta imageReleaseDelay = 5\nmeta nativesFollowAncestorScale = true\nRect()",
            Some(5.),
            true,
        ),
        ("Rect()", None, false),
    ] {
        Stage::ready(source).page(|live| {
            let session = live.page.session();
            let values = session.values();
            let meta = session.document().meta.unwrap_or(Value::Null);
            let option = |name| values.lookup(meta, name).unwrap();
            assert_eq!(values.double(option("imageReleaseDelay")), delay);
            assert_eq!(values.truth(option("nativesFollowAncestorScale")).unwrap(), follows);
        });
    }
}

#[test]
fn image_content_mode_survives_document_encoding() {
    let page = Stage::ready(r#"Image("x").frame(width: 20, height: 20).contentMode("fill").crossfade()"#);
    page.page(|live| {
        let session = live.page.session();
        let image = session
            .instances()
            .iter()
            .find(|i| {
                use loom_runtime::layout::tree::Kind;
                Kind::from_code(i.kind) == Some(Kind::Image)
            })
            .unwrap();
        let props = image.properties.slice(session.properties()).unwrap();
        let mode = props
            .iter()
            .find(|p| p.key == loom_compiler::PropKey::ContentMode as u16)
            .unwrap();
        assert_eq!(session.values().text(mode.value).unwrap(), "fill");
    });
}
