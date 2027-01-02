use super::stage::{Reply, Stage};
use loom_runtime::session::Input::{List, Text};

impl Stage {
    fn rendered(&mut self, time: f64) -> Vec<String> {
        self.time = time;
        let reply = self.ask(&[Text("render"), List(&self.surface()), List(&[])]);
        Reply(&reply).emitted()
    }
}

#[test]
fn the_root_appears_once_and_can_create_another_view() {
    let mut stage = Stage::open(r#"state ready = false
        VStack {
            if ready { Text("Loaded").onAppear { emit("child") } }
        }.onAppear { emit("root"); ready = true }"#);
    assert_eq!(stage.rendered(0.), ["root", "child"]);
    assert_eq!(stage.rendered(1.), Vec::<String>::new());
}
