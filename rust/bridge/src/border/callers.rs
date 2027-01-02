use super::*;

#[test]
fn a_retained_drawing_leaves_the_wheel_with_the_live_editor() {
    use loom_motion::Phase;
    let old = crate::text_editor::open(0, &[]).id;
    let event = |value, phase, momentum| scroll::EditorViewport {
        content: 40., height: 20., value, phase, momentum, ..Default::default()
    };
    assert!(loom_editor_wheel(old, event(-5., Phase::BEGAN.0, 0)).handled);
    let live = crate::text_editor::open(old, &[]).id;
    let coast = |id| loom_editor_wheel(id, event(-2., 0, Phase::CHANGED.0));
    assert!(!coast(old).handled);
    assert_eq!(coast(live).offset, 7.);
    assert!(loom_bridge_free(old));
    assert!(loom_bridge_free(live));
}

fn checked(speller: u64, text: &str) -> Vec<u32> {
    let letters = text.encode_utf16().collect::<Vec<u16>>();
    numbers(spelling::check(speller, Some(&letters), &loom_spelling::Turn::whole(&letters), true))
}

fn numbers(answer: LoomBridgeAnswer) -> Vec<u32> {
    whole_words(&read(answer))
}

fn read(answer: LoomBridgeAnswer) -> Vec<u8> {
    assert_eq!(answer.state, DONE);
    let mut bytes = vec![0; answer.length];
    if answer.id != 0 || answer.length != 0 {
        assert!(loom_bridge_read(answer.id, bytes.as_mut_ptr(), bytes.len()));
        assert!(loom_bridge_free(answer.id));
    }
    bytes
}

fn whole_words(bytes: &[u8]) -> Vec<u32> {
    bytes.chunks_exact(4).map(|word| u32::from_le_bytes([word[0], word[1], word[2], word[3]])).collect()
}

fn is_refused(answer: LoomBridgeAnswer) -> bool {
    answer.state == REFUSED && !(1..=15).contains(&answer.reason)
}

#[test]
fn numbers_are_the_whole_words_of_the_bytes() {
    for length in (0..=9usize).chain([254, 255]) {
        let input = (0..length).map(|at| (((at + length) as u64).wrapping_mul(0x9E37_79B9) >> 13) as u8 & 0x7F);
        let input = input.collect::<Vec<u8>>();
        let copied = crate::bytes(|| Some(input.clone()));
        assert_eq!(numbers(copied), whole_words(&input), "{length}");
    }
}

#[test]
fn answers_of_many_threads_stay_apart() {
    let opened = spelling::given(b"SET UTF-8\n", b"1\nhello\n").id;
    assert_eq!(checked(opened, "word ")[6..], [0, 4]);
    std::thread::scope(|scope| {
        for thread in 0..8 {
            scope.spawn(move || {
                for index in (thread..200).step_by(8) {
                    let found = checked(opened, &"word ".repeat(index + 1));
                    assert_eq!(found[6..], (0..=index as u32).flat_map(|at| [at * 5, at * 5 + 4]).collect::<Vec<u32>>());
                }
            });
        }
    });
    assert!(loom_bridge_free(opened));
}

#[test]
fn dictionary_open_check_and_free_cross_the_border_cleanly() {
    let affixes = "SET UTF-8\nTRY aehlorstw\nSFX S Y 1\nSFX S 0 s .\n".as_bytes();
    let list = "2\nhello\nworld/S\n".as_bytes();
    let opened = spelling::given(affixes, list);
    assert_eq!((opened.length, opened.state, opened.reason), (0, DONE, 0));
    let bad = "SET KLINGON\n".as_bytes();
    assert!(is_refused(spelling::given(bad, list)));
    let text = "hello worlds wrold world-wrold привет";
    assert_eq!(checked(opened.id, text), [1, 0, 0, 37, u32::MAX, u32::MAX, 13, 18, 25, 30]);
    let wrold = "wrold".encode_utf16().collect::<Vec<u16>>();
    let search = spelling::search(crate::find(opened.id), wrold.clone());
    while search.get().is_none() {
        std::thread::yield_now();
    }
    let world = "world".encode_utf16().collect::<Vec<u16>>();
    assert_eq!(search.get().map(|(found, meant)| (found.first(), meant)), Some((Some(&world), &world)));
    assert_eq!(spelling::accept(opened.id, &wrold, false), Some(2));
    assert_eq!(checked(opened.id, text)[6..], [19, 30]);
    assert!(loom_bridge_free(opened.id));
}
