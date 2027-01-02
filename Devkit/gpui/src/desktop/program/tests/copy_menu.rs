use super::*;

struct Copies(Heard);

impl Program for Copies {
    fn note(&mut self, note: Note<'_>) {
        if let Note::Copied(text) = note {
            self.0.borrow_mut().push(format!("copied {text}"));
        }
    }

    fn event(&mut self, _: &Page, name: &str, _: &[Input<'_>]) {
        self.0.borrow_mut().push(name.to_owned());
    }

    fn call(&mut self, _: &Page, _: Call, _: &str, _: &[Input<'_>]) {}
}

fn selecting(source: &str, mut step: impl FnMut(u32, &Page, &Heard) -> bool) -> Vec<String> {
    let _guard = exclusive();
    let libraries = Libraries::standard();
    let options = Options { trust: loom_compiler::Trust::App, prelude: None, libraries: &libraries, resolver: None, source_id: None, lints: false, pixels: false };
    let bytes = loom_compiler::compile(source, &options).unwrap().document.encoded().unwrap();
    let document = Document {
        bytes: &bytes, trust: Trust::App, is_dark: false, is_right_to_left: false, background: None, glass: None,
        state: &[], functions: &[], environment: Environment::new(&[], &[]).unwrap(), pictures: Rc::new(|_| None),
        models: Vec::new(), sounds: None, fonts: None, menu: None, is_fixture: false, checks_words: false,
    };
    let heard = Heard::default();
    let told = heard.clone();
    picture(document, [400., 100.], 1., Copies(heard.clone()), |index, page| step(index, page, &told)).unwrap();
    heard.take()
}

fn twice(page: &Page, at: [f64; 2]) {
    page.mouse(Mouse::Moved, at, false, 1);
    page.mouse(Mouse::Pressed, at, false, 2);
    page.mouse(Mouse::Released, at, false, 2);
}

fn word(source: &str, word: &str) -> [f64; 2] {
    const PROBES: u32 = 100;
    let spot = |probe: u32| [f64::from(probe) * 4., 50.];
    let mut found = Vec::new();
    selecting(source, |index, page, _| {
        if index > 1 && loom_bridge::selected_text(page.0.id).is_some_and(|text| text.trim() == word) {
            found.push(spot(index - 1));
        }
        page.click([2., 5.], false);
        twice(page, spot(index));
        index < PROBES
    });
    *found.get(found.len() / 2).unwrap_or_else(|| panic!("no {word}"))
}

fn rows(page: &Page) -> Vec<String> {
    loom_bridge::with_page(page.0.id, |page| page.edit_menus().open().map_or_else(Vec::new, |menu| menu.rows.iter().map(|row| row.title.clone()).collect())).unwrap()
}

const HELLO: &str = r#"Text("Hello brave world").selectable().frame(width: 400, height: 100)"#;

#[test]
fn a_selection_is_copied_from_another_word_of_its_text() {
    let [brave, world] = ["brave", "world"].map(|name| word(HELLO, name));
    let heard = selecting(HELLO, |index, page, _| {
        match index {
            0 => page.click(world, true),
            1 => {
                assert!(!page.shows_menu());
                twice(page, brave);
            }
            2 => page.click(brave, true),
            3 | 6 => {
                assert_eq!(rows(page), ["Copy"]);
                pick(page, "Copy");
            }
            4 | 7 => {
                assert!(!page.shows_menu());
                assert_eq!(loom_bridge::selected_text(page.0.id).as_deref(), Some("brave"));
            }
            5 => page.click(world, true),
            _ => return false,
        }
        true
    });
    assert_eq!(heard, ["copied brave", "copied brave"]);
}

#[test]
fn a_click_that_closes_a_copy_menu_opens_no_link() {
    let source = r#"Text("Our [terms](https://example.com/terms) are long").markdown().selectable().frame(width: 400, height: 100).onLink { emit("link") }"#;
    let [terms, long] = ["terms", "long"].map(|name| word(source, name));
    let heard = selecting(source, |index, page, heard| {
        match index {
            0 => twice(page, long),
            1 => page.click(long, true),
            2 => {
                assert!(page.shows_menu());
                page.click(terms, false);
            }
            3 => {
                assert!(!page.shows_menu());
                assert!(heard.borrow().is_empty(), "{:?}", heard.borrow());
                page.wait(1.);
            }
            4 => page.click(terms, false),
            _ => return index < 6,
        }
        true
    });
    assert_eq!(heard, ["link"]);
}

#[test]
fn a_row_keeps_its_menu_until_its_text_has_a_selection() {
    let source = r#"ZStack { Text("Hello world").selectable().frame(width: 400, height: 100) }.frame(width: 400, height: 100).onMenu { emit("row") }"#;
    let world = word(source, "world");
    let heard = selecting(source, |index, page, heard| {
        match index {
            0 => page.click(world, true),
            1 => {
                assert!(!page.shows_menu());
                assert_eq!(*heard.borrow(), ["row"]);
                twice(page, world);
            }
            2 => page.click(world, true),
            3 => {
                assert!(page.shows_menu());
                pick(page, "Copy");
            }
            4 => {}
            _ => return false,
        }
        true
    });
    assert_eq!(heard, ["row", "copied world"]);
}

#[test]
fn an_open_copy_menu_takes_the_keys_and_copies_with_them() {
    let source = format!("on key(name) {{ emit(\"key\") }}\n{HELLO}");
    let world = word(&source, "world");
    let heard = selecting(&source, |index, page, heard| {
        match index {
            0 => twice(page, world),
            1 | 4 => page.click(world, true),
            2 => {
                assert!(page.shows_menu());
                press(page, "escape");
            }
            3 => {
                assert!(!page.shows_menu());
                assert!(heard.borrow().is_empty(), "{:?}", heard.borrow());
            }
            5 => {
                assert!(page.shows_menu());
                ["down", "enter"].into_iter().for_each(|key| press(page, key));
            }
            6 => assert!(!page.shows_menu()),
            _ => return false,
        }
        true
    });
    assert_eq!(heard, ["copied world"]);
}
