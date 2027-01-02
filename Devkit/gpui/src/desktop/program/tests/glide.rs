use std::cell::{Cell, RefCell};
use super::{super::{super::media::tests::exclusive, enter, invite, leave, running}, *};

thread_local! {
    static ASKED: RefCell<Vec<(u8, u8, f64)>> = RefCell::default();
    static ANSWERS: Cell<[u8; 2]> = Cell::default();
}

extern "C" fn host(_: u64, kind: u32, request: u64, length: usize) {
    if kind != 33 {
        return;
    }
    let mut about = vec![0; length];
    assert!(loom_bridge::loom_bridge_read(request, about.as_mut_ptr(), length));
    let answer = match about[..] {
        [4, ..] => vec![0, 0, 0, 0, 1, 0, 0, 0, 0],
        [5, 1, turn, flags, ..] => {
            let down = f64::from_le_bytes(about[about.len() - 8..].try_into().unwrap());
            ASKED.with_borrow_mut(|asked| asked.push((turn, flags, down)));
            vec![ANSWERS.get()[usize::from(turn == 4)]]
        }
        _ => return,
    };
    loom_bridge::loom_page_answer(request, answer.as_ptr(), answer.len());
}

fn swept(first: u8, step: u8) -> (Vec<(u8, u8, f64)>, Vec<bool>) {
    let _guard = exclusive();
    ASKED.take();
    ANSWERS.set([first, step]);
    let options = Options { trust: loom_compiler::Trust::App, prelude: None, libraries: &Libraries::standard(), resolver: None, source_id: None, lints: false, pixels: false };
    let bytes = loom_compiler::compile("Rect().fillWidth().fillHeight()", &options).unwrap().document.encoded().unwrap();
    let int = |value: i64| [vec![3], value.to_le_bytes().to_vec()].concat();
    let list = |items: &[Vec<u8>]| [vec![6], (items.len() as u32).to_le_bytes().to_vec(), items.concat()].concat();
    let surface = list(&[int(200), int(100), int(0), int(1), int(1), int(4096 | 512), vec![0], int(1)]);
    let config = [b"LPI1".to_vec(), list(&[surface, list(&[]), list(&[]), vec![7, 0, 0, 0, 0], vec![0]])].concat();
    let opened = loom_bridge::loom_page_open_hosted(bytes.as_ptr(), bytes.len(), 2, config.as_ptr(), config.len(), 1, Some(host)).answer;
    assert!(invite(0, opened.id, [200., 100.]));
    enter(0);
    let page = running().unwrap();
    page.gather();
    let at = [100., 50.];
    page.scroll(at, [0., -3.], true, 0);
    let taken = [-5., -2., 0.].map(|down| page.glide(at, [0., down])).to_vec();
    leave();
    drop(page);
    loom_bridge::loom_bridge_free(opened.id);
    (ASKED.take().into_iter().filter(|asked| asked.0 == 4).collect(), taken)
}

#[test]
fn a_listener_hears_the_glide_that_the_page_does_not_take_as_it_begins_moves_and_ends() {
    assert_eq!(swept(8, 1), (vec![(4, 3, -5.), (4, 1, -2.), (4, 1, 0.)], vec![true, true, false]));
    assert_eq!(swept(9, 1), (vec![(4, 3, -5.), (4, 1, -2.), (4, 1, 0.)], vec![true, true, false]), "the gesture was taken by the host");
}

#[test]
fn a_glide_that_the_listener_turns_down_is_not_told_as_ended() {
    assert_eq!(swept(8, 0), (vec![(4, 3, -5.), (4, 3, -2.)], vec![false, false, false]));
}

#[test]
fn a_glide_that_nobody_listens_to_is_not_asked() {
    assert_eq!(swept(0, 1), (Vec::new(), vec![false, false, false]));
}
