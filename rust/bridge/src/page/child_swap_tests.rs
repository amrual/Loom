use super::{queries::query, stage::{Reply, Stage}};
use loom_runtime::session::Input::{self, Int, Text};

const FOCUS: i64 = 16;
const TYPE: i64 = 12;

fn swap(transition: &str, old: &str, new: &str) -> Stage {
    let source = format!(r#"
        state page = 0
        state first = ""
        state second = ""
        ZStack {{
            ZStack {{ if page == 0 {{ {old}.frame(width: 80, height: 40).id("old") }} else {{ {new}.frame(width: 80, height: 40).id("new") }} }}.contentTransition("{transition}").id("host")
        }}
        "#);
    let mut stage = Stage::open(&source);
    stage.size = [200., 120.];
    stage.draw(0., &[]);
    stage
}

fn swapping(stage: &Stage) -> u8 {
    Reply(&query(stage.id, &[Text("swappingChildren"), Text("host")]).unwrap()).byte()
}

fn editing(stage: &Stage) -> bool {
    !query(stage.id, &[Text("editing")]).unwrap().is_empty()
}

fn focus(stage: &Stage, name: &str) {
    stage.events([0., 0.], &[&[Int(FOCUS), Text(name), Int(0)]]);
}

#[test]
fn only_the_new_field_receives_input_during_the_swap() {
    let mut stage = swap("fade", r#"TextField("Name", text: $first)"#, r#"TextField("City", text: $second)"#);
    focus(&stage, "old");
    assert!(editing(&stage));
    stage.draw(1., &[("page", Int(1))]);
    assert_eq!(swapping(&stage), 1);
    assert!(!editing(&stage));
    stage.events([0., 0.], &[&[Int(TYPE), Text("x")]]);
    focus(&stage, "new");
    assert!(editing(&stage));
    stage.events([0., 0.], &[&[Int(TYPE), Text("y")]]);
    assert_eq!(stage.value("first"), "");
    assert_eq!(stage.value("second"), "y");
}

fn is_new_deep(stage: &Stage) -> bool {
    let data = query(stage.id, &[Input::Text("presentedArt")]).unwrap();
    let (mut reply, mut deep) = (Reply(&data), None);
    while !reply.0.is_empty() {
        let name = reply.text();
        reply.numbers::<9>();
        let projected = reply.byte() != 0;
        if name == "new" {
            deep = Some(projected);
        }
    }
    deep.unwrap_or(false)
}

#[test]
fn a_flipping_card_is_drawn_with_depth() {
    let mut stage = swap("flip", r#"Rect().fill(.accent)"#, r#"Image("new")"#);
    stage.draw(1., &[("page", Int(1))]);
    assert!(!is_new_deep(&stage));
    for step in 1..=3 {
        stage.draw(1.2 + f64::from(step) * 0.05, &[]);
        assert!(is_new_deep(&stage), "{step}");
    }
}
