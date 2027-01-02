use super::*;
use gpui::{ClipboardEntry, ClipboardItem, ExternalContentKinds, FileDropEvent, Image, ImageFormat};

thread_local! {
    static WRITTEN: RefCell<Vec<(bool, Option<Vec<u8>>)>> = const { RefCell::new(Vec::new()) };
}

extern "C" fn written(has_text: bool, _: safer_ffi::prelude::char_p::Raw, has_picture: bool, _: safer_ffi::prelude::char_p::Raw, count: usize) {
    let mut bytes = vec![0; count];
    let is_read = crate::desktop::drops::loom_host_drop_picture_read(bytes.as_mut_slice().into());
    WRITTEN.with_borrow_mut(|all| all.push((has_text, (has_picture && is_read).then_some(bytes))));
}

#[test]
fn what_another_program_drops_is_on_the_drag_board_only_while_a_view_takes_it() {
    let source = r#"
        VStack(spacing: 0) {
            Rect().frame(width: 100, height: 50).dropKinds("text,image").onDrop { emit("drop", kinds, text, pasteboard) }
            Rect().frame(width: 100, height: 50)
        }.frame(width: 100, height: 100)
    "#;
    for (y, is_taken) in [(25., true), (75., false)] {
        WRITTEN.take();
        let (heard, _) = film(source, [100., 100.], |index, page| {
            let position = at(50., y);
            match index {
                0 => {
                    crate::desktop::drops::loom_host_on_drop_content(written);
                    let kinds = ExternalContentKinds { image: true, text: true };
                    page.input(PlatformInput::FileDrop(FileDropEvent::ContentEntered { position, kinds }));
                    page.input(PlatformInput::FileDrop(FileDropEvent::Pending { position }));
                }
                1 => {
                    let picture = Image::from_bytes(ImageFormat::PNG, vec![1, 2]);
                    let item = ClipboardItem { entries: vec![ClipboardEntry::String("a cat".to_owned().into()), ClipboardEntry::Image(picture)] };
                    page.input(PlatformInput::FileDrop(FileDropEvent::ContentSubmit { position, item }));
                }
                _ => return false,
            }
            true
        });
        let dropped = [(true, Some(vec![1, 2])), (false, None)];
        assert_eq!(WRITTEN.take(), if is_taken { &dropped[..] } else { &[] }, "{y}");
        assert_eq!(heard.len(), usize::from(is_taken), "{heard:?}");
        assert!(heard.iter().all(|event| event.ends_with(r#"Text("Apple CFPasteboard drag")"#)), "{heard:?}");
    }
}

#[test]
fn a_picture_and_a_text_of_another_program_reach_the_places_that_take_them() {
    let place = |name: &str| format!(r#"Rect().frame(width: 80, height: 20).dropKinds("{name}").onDropHover {{ emit("{name}", hovering, kinds, text) }}.onDrop {{ emit("{name} drop", kinds, files, text, pasteboard) }}"#);
    let source = format!(r#"VStack(spacing: 0) {{ {}; {}; {}; Media("hosted").frame(width: 80, height: 20) }}.frame(width: 80, height: 80)"#, place("files"), place("image"), place("text"));
    let hosted = r#"Rect().fillWidth().fillHeight().dropKinds("text").onDrop { emit("drop", kinds, text) }"#;
    let enter = |page: &Page, y: f32, image: bool| {
        page.input(PlatformInput::FileDrop(FileDropEvent::ContentEntered { position: at(40., y), kinds: ExternalContentKinds { image, text: true } }));
        page.input(PlatformInput::FileDrop(FileDropEvent::Pending { position: at(40., y) }));
    };
    let submit = |page: &Page, y: f32, image: bool| {
        let mut entries = vec![ClipboardEntry::String("a cat".to_owned().into())];
        entries.extend(image.then(|| ClipboardEntry::Image(Image::from_bytes(ImageFormat::PNG, vec![1, 2]))));
        page.input(PlatformInput::FileDrop(FileDropEvent::ContentSubmit { position: at(40., y), item: ClipboardItem { entries } }));
    };
    let pending = |page: &Page, y: f32| page.input(PlatformInput::FileDrop(FileDropEvent::Pending { position: at(40., y) }));
    let board = "Apple CFPasteboard drag";
    let steps: Vec<(Box<dyn Fn(&Page)>, Vec<String>, bool)> = vec![
        (Box::new(|page| enter(page, 10., true)), vec![], false),
        (Box::new(|page| pending(page, 30.)), vec!["image true [image, text]".into()], false),
        (Box::new(|page| pending(page, 50.)), vec!["image false [image, text]".into(), "text true [image, text]".into()], false),
        (Box::new(|page| page.input(PlatformInput::FileDrop(FileDropEvent::Exited))), vec!["text false [image, text]".into()], false),
        (Box::new(|page| enter(page, 30., true)), vec!["image true [image, text]".into()], false),
        (Box::new(|page| submit(page, 30., true)), vec![format!("image drop [image, text] [] a cat {board}"), "image false [image, text] a cat".into()], true),
        (Box::new(|page| enter(page, 50., true)), vec!["text true [image, text]".into()], false),
        (Box::new(|page| submit(page, 50., true)), vec![format!("text drop [image, text] [] a cat {board}"), "text false [image, text] a cat".into()], true),
        (Box::new(|page| enter(page, 70., true)), vec![], false),
        (Box::new(|page| submit(page, 70., true)), vec!["hosted drop [image, text] a cat".into()], true),
        (Box::new(|page| enter(page, 10., true)), vec![], false),
        (Box::new(|page| submit(page, 10., true)), vec![], false),
        (Box::new(|page| enter(page, 30., true)), vec!["image true [image, text]".into()], false),
        (Box::new(|page| submit(page, 30., false)), vec!["image false [text] a cat".into()], false),
        (Box::new(|page| pending(page, 30.)), vec![], false),
    ];
    let heard = Heard::default();
    let mut seen = Vec::new();
    watched(&source, [80., 80.], |index, page, outer| {
        page.wait(1. / 60.);
        if index == 0 {
            crate::desktop::drops::loom_host_on_drop_content(written);
            put_inside(page, "hosted", hosted, &heard, "hosted");
            return true;
        }
        let events: Vec<String> = outer.take().into_iter().chain(heard.take()).map(|event| {
            event.replace("Bool(", "").replace("Text(\"", "").replace("List([", "[").replace(['"', ')'], "").trim().to_string()
        }).collect();
        if index > 1 {
            seen.push((events, !WRITTEN.take().is_empty()));
        }
        let Some((step, ..)) = steps.get(index as usize - 1) else { return false };
        step(page);
        true
    });
    let expected: Vec<(Vec<String>, bool)> = steps.into_iter().map(|(_, events, writes)| (events, writes)).collect();
    assert_eq!(seen, expected);
}
