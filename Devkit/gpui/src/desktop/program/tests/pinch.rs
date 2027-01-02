use super::*;

struct Dismisses(Heard);

impl Program for Dismisses {
    fn event(&mut self, page: &Page, name: &str, args: &[Input<'_>]) {
        self.0.borrow_mut().push(format!("{name}{}", shown(args)));
        if matches!(args.first(), Some(Input::Bool(true))) {
            assert!(page.handle("dismiss", &[]));
        }
    }

    fn call(&mut self, _: &Page, _: Call, _: &str, _: &[Input<'_>]) {}
}

#[test]
fn finishing_a_pinch_can_dismiss_its_own_screen() {
    let source = r#"
        state shows = true
        on dismiss { shows = false }
        VStack {
            if shows { Rect().frame(width: 100, height: 100).onMagnify { emit("pinch", ended, cancelled) } }
        }
    "#;
    let _guard = exclusive();
    let bytes = loom_compiler::compile(source, &Options {
        trust: loom_compiler::Trust::App, prelude: None, libraries: &Libraries::standard(), resolver: None, source_id: None, lints: false, pixels: false,
    }).unwrap().document.encoded().unwrap();
    let document = Document {
        bytes: &bytes, trust: Trust::App, is_dark: false, is_right_to_left: false, background: None, glass: None,
        state: &[], functions: &[], environment: Environment::new(&[], &[]).unwrap(), pictures: Rc::new(|_| None),
        models: Vec::new(), sounds: None, fonts: None, menu: None, is_fixture: false, checks_words: false,
    };
    let heard = Heard::default();
    picture(document, [100., 100.], 1., Dismisses(heard.clone()), |index, _| {
        if matches!(index, 0 | 1) {
            window::loom_host_send_pinch(50., 50., 1.);
        }
        index < 3
    }).unwrap();
    let heard = heard.take();
    let (last, before) = heard.split_last().unwrap();
    assert_eq!(last, "pinch Bool(true) Bool(false)");
    assert!(!before.is_empty() && before.iter().all(|event| event == "pinch Bool(false) Bool(false)"), "{heard:?}");
}
