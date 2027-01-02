use super::*;
use gpui::{ClipboardEntry, ClipboardItem, ExternalContentKinds, FileDropEvent, Image, ImageFormat};

thread_local! {
    static WRITTEN: RefCell<Vec<(bool, Option<Vec<u8>>)>> = const { RefCell::new(Vec::new()) };
}

extern "C" fn written(has_text: bool, _: safer_ffi::char_p::Raw, has_picture: bool, _: safer_ffi::char_p::Raw, count: usize) {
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
