use super::*;

fn face() -> Face<'static> {
    Face {
        family: ".SystemUIFont",
        size: 14.,
        weight: 400.,
        flags: 0,
        color: 0xffffffff,
    }
}

struct Probe {
    cache: Paragraphs,
    calls: usize,
}

impl Probe {
    fn new(limit: usize) -> Self {
        Self {
            cache: Paragraphs {
                limit,
                ..Default::default()
            },
            calls: 0,
        }
    }

    fn read(&mut self, source: &str, remember: bool, count: usize) -> Rc<[Cluster]> {
        self.cache.lookup(source, face(), 0., remember, |_| {
            self.calls += 1;
            (0..count)
                .map(|index| Cluster {
                    start: index as u32,
                    length: 1,
                    advance: 10.,
                    color: false,
                })
                .collect()
        })
    }
}

#[test]
fn exact_budget_keeps_both_entries() {
    let mut p = Probe::new(2 + 2 * SWIFT_CLUSTER_STRIDE);
    let first = p.read("a", true, 1);
    let second = p.read("b", true, 1);
    assert_eq!(first, p.read("a", false, 0));
    assert_eq!(p.calls, 2);
    p.read("c", true, 1);
    assert_eq!(first, p.read("a", false, 0));
    assert_eq!(second, p.read("b", false, 0));
    assert_eq!(p.calls, 3);
}

#[test]
fn utf8_and_every_cluster_are_charged() {
    let budget = "яa".len() + 2 * SWIFT_CLUSTER_STRIDE;
    for (limit, calls) in [(budget, 1), (budget - 1, 2)] {
        let mut p = Probe::new(limit);
        let first = p.read("яa", true, 2);
        assert_eq!(first.as_ref(), &[
            Cluster { start: 0, length: 1, advance: 10., color: false },
            Cluster { start: 1, length: 1, advance: 10., color: false },
        ]);
        assert_eq!(p.read("яa", true, 2), first);
        assert_eq!(p.calls, calls);
    }
}

#[test]
fn promotion_precedes_rotation() {
    let mut p = Probe::new(2);
    for text in ["a", "b", "c", "a"] {
        p.read(text, true, 0);
    }
    assert_eq!(p.calls, 3);
    p.read("d", true, 0);
    p.read("a", false, 0);
    assert_eq!(p.calls, 4);
    p.read("b", false, 0);
    assert_eq!(p.calls, 5);
}

#[test]
fn promotion_can_rotate_without_reshaping() {
    let mut p = Probe::new(2);
    for text in ["ab", "c", "ab"] {
        p.read(text, true, 0);
    }
    p.read("c", false, 0);
    assert_eq!(p.calls, 2);
    let style = Style::new(face(), 0.);
    assert!(p.cache.known.get(face().family, style, "ab").is_some());
    assert!(p.cache.kept.get(face().family, style, "c").is_some());
    assert_eq!((p.cache.known.count, p.cache.kept.count), (1, 1));
}

#[test]
fn oversized_entries_leave_both_generations_intact() {
    let mut p = Probe::new(1);
    for text in ["a", "b", "ab", "ab"] {
        p.read(text, true, 0);
    }
    assert_eq!(p.calls, 4);
    p.read("a", false, 0);
    p.read("b", false, 0);
    assert_eq!(p.calls, 4);
}

#[test]
fn bypass_neither_inserts_nor_promotes() {
    let mut p = Probe::new(1);
    p.read("a", true, 0);
    p.read("b", true, 0);
    p.read("a", false, 0);
    assert_eq!(p.calls, 2);
    p.read("c", false, 0);
    p.read("c", false, 0);
    assert_eq!(p.calls, 4);
    p.read("c", true, 0);
    assert_eq!(p.calls, 5);
    p.read("a", false, 0);
    assert_eq!(p.calls, 6);
}

#[test]
fn short_entries_rotate_at_the_count_limit() {
    let mut cache = Paragraphs {
        limit: CAPACITY * 2 + 1,
        ..Default::default()
    };
    let mut calls = 0;
    let mut read = |flags, remember| {
        cache.lookup("a", Face { flags, ..face() }, 0., remember, |_| {
            calls += 1;
            Rc::default()
        });
        calls
    };
    for flags in 0..CAPACITY {
        read(flags as u32, true);
    }
    assert_eq!(read(0, false), CAPACITY);
    for flags in CAPACITY..CAPACITY * 2 {
        read(flags as u32, true);
    }
    assert_eq!(read(0, false), CAPACITY * 2);
    read((CAPACITY * 2) as u32, true);
    assert_eq!(read(0, false), CAPACITY * 2 + 2);
}

#[test]
fn editing_a_long_paragraph_evicts_old_versions() {
    let mut cache = Paragraphs::default();
    let original = "x".repeat(1536);
    let first = cache.clusters(&original, face(), 0., true).unwrap();
    assert!(!first.is_empty());
    let mut edited = original.clone();
    for _ in 0..256 {
        edited.push('x');
        cache.clusters(&edited, face(), 0., true).unwrap();
    }
    let style = Style::new(face(), 0.);
    assert!(cache.known.get(face().family, style, &original).is_none());
    assert!(cache.kept.get(face().family, style, &original).is_none());
    assert!(cache.known.get(face().family, style, &edited).is_some());
    assert_eq!(first, cache.clusters(&original, face(), 0., true).unwrap());
}

#[test]
fn split_lines_keep_utf16_offsets_and_crlf_pairs() {
    let mut cache = Paragraphs::default();
    cache.clusters("a\r\nb", face(), 0., true).unwrap();
    assert_eq!(cache.known.count, 1);
    assert!(cache.known.get(face().family, Style::new(face(), 0.), "a\r\nb").is_some());
    let space = cache.clusters(" ", face(), 0., true).unwrap()[0].advance;
    for (source, parts) in [
        ("", vec![""]),
        ("\n", vec!["", ""]),
        ("\n\n", vec!["", "", ""]),
        ("a\n", vec!["a", ""]),
        ("\nb", vec!["", "b"]),
        ("a\r\nb", vec!["a\r\nb"]),
        ("א\r\n\n🙂\n", vec!["א\r\n", "🙂", ""]),
        ("e\u{301}\n👩🏽‍💻\n\n漢字", vec!["e\u{301}", "👩🏽‍💻", "", "漢字"]),
        ("\r\n\r\n", vec!["\r\n\r\n"]),
    ] {
        let mut expected = Vec::new();
        let mut units = 0;
        for (i, line) in parts.iter().enumerate() {
            if i > 0 {
                expected.push(Cluster {
                    start: units,
                    length: 1,
                    advance: space,
                    color: false,
                });
                units += 1;
            }
            let shaped = cache.clusters(line, face(), 0., true).unwrap();
            expected.extend(shaped.iter().map(|c| Cluster {
                start: c.start + units,
                ..*c
            }));
            units += line.encode_utf16().count() as u32;
        }
        for remember in [true, false] {
            assert_eq!(
                cache
                    .clusters(source, face(), 0., remember)
                    .unwrap()
                    .as_ref(),
                expected
            );
        }
    }
}

#[test]
fn a_shaped_text_is_kept_until_another_shaper_opens_or_a_font_arrives() {
    let shape = |source: &str| shaped(source, face(), 0., "");
    assert!((0..100).any(|_| Rc::ptr_eq(&shape("hello"), &shape("hello"))));
    let first = shape("hello");
    for forget in [|| loom_paragraphs_open(), || text::outdate(&[])] {
        let before = shape("hello");
        forget();
        let again = shape("hello");
        assert!(!Rc::ptr_eq(&before, &again));
        assert_eq!(first, again);
    }
    let result = loom_paragraphs_shape(
        c"hello".into(),
        c".SystemUIFont".into(),
        14.,
        400.,
        0,
        0.,
        c"".into(),
    );
    assert_eq!(
        (result.width, result.retained),
        (first.iter().map(|c| f64::from(c.advance)).sum(), true)
    );
    assert_eq!(shape("a\0b"), shape("a b"));
    let kerned = shaped("hello", face(), 2., "");
    assert_eq!(
        kerned
            .iter()
            .zip(first.iter())
            .filter(|(c, plain)| c.advance > plain.advance + 1.)
            .count(),
        5
    );
}

#[test]
fn a_thread_without_a_window_keeps_fewer_letters() {
    let limit = || {
        forget_letters();
        shaped("hello", face(), 0., "");
        SHAPED.with_borrow(|(_, known)| known.limit)
    };
    assert_eq!(limit(), BYTE_LIMIT / 16);
    assert!(text::loom_ink_begin());
    assert_eq!(limit(), BYTE_LIMIT);
    text::loom_ink_end();
}

#[test]
fn private_paragraphs_skip_both_generations_and_clear_cluster_scratch() {
    let borrowed = text::loom_ink_begin();
    let mut cache = Paragraphs::default();
    cache.lookup("hello", face(), 0., true, |_| Rc::default());
    for previous in [false, true] {
        if previous {
            cache.kept = std::mem::take(&mut cache.known);
        }
        let result = cache.clusters("hello", face(), 0., false).unwrap();
        assert_eq!(text::STATE.with_borrow(|s| s.clusters.first().copied()).unwrap_or_default(), Cluster::default());
        assert_eq!(result.iter().map(|c| c.length).sum::<u32>(), 5);
        let style = Style::new(face(), 0.);
        assert_eq!(
            cache.known.get(face().family, style, "hello").is_some(),
            !previous
        );
        assert_eq!(
            cache.kept.get(face().family, style, "hello").is_some(),
            previous
        );
    }
    if borrowed {
        text::loom_ink_end();
    }
}

#[test]
fn private_lines_and_counters_never_enter_either_generation() {
    let mut cache = Paragraphs::default();
    let source = "e\u{301}\nسري\n🙂\n你好";
    for text in [source, "private", "abandon", "1234", "1734", "7"] {
        assert!(!cache.clusters(text, face(), 0., false).unwrap().is_empty());
        assert_eq!((cache.known.count, cache.kept.count), (0, 0));
    }
    cache.clusters(source, face(), 0., true).unwrap();
    let style = Style::new(face(), 0.);
    for part in ["e\u{301}", "سري", "🙂", "你好", " "] {
        assert!(cache.known.get(face().family, style, part).is_some());
    }
}

#[test]
fn a_grown_paragraph_has_the_clusters_of_a_fresh_one() {
    crate::desktop::text::tests::install_bundled();
    let words = [
        "alpha",
        "To",
        "AV",
        "Yo.",
        "office",
        "(a)",
        "«b»",
        "кто-то",
        "مرحبا",
        "بكم،",
        "שלום",
        "12",
        "3.5%",
        "नमस्ते",
        "क्षि",
        "👍",
        "👨‍👩‍👧",
        "🇦🇪",
        "日本語",
        "テキスト",
        "e\u{301}",
        "-",
        "...",
        "f(x)",
        "\u{200b}",
        "ก่อน",
    ];
    let joints = [" ", " ", " ", "  ", "", "\u{a0}", "\r\n", "\n"];
    let bold = Face { weight: 700., ..face() };
    let mut state = 7_u64;
    let mut next = |count: usize| {
        state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
        (state >> 33) as usize % count
    };
    let mut reused = 0;
    for case in 0..160 {
        let mut cache = Paragraphs::default();
        let mut text = String::new();
        let split = case % 2 == 0;
        for _ in 0..30 {
            text += joints[next(if case % 5 == 0 { joints.len() } else { 4 })];
            text += words[next(words.len())];
            let head = text.char_indices().nth(12).map_or(text.len(), |(at, _)| at) as u32;
            let spans = [
                Span { bytes: TableRange { start: 0, count: head }, face: bold, gap: 0., kern: 0., attachment: None },
                Span { bytes: TableRange { start: head, count: text.len() as u32 - head }, face: face(), gap: 0., kern: 0., attachment: None },
            ];
            let read = |cache: &mut Paragraphs| match split {
                true => cache.joined(&text, &spans).unwrap(),
                false => cache.clusters(&text, face(), 0., true).unwrap(),
            };
            text::SHAPED.take();
            let grown = read(&mut cache);
            let shaped: usize = text::SHAPED.take().iter().map(String::len).sum();
            reused += usize::from(text.len() > 128 && !text.contains('\n') && shaped < text.len() / 2);
            let fresh = read(&mut Paragraphs::default());
            let letters = |clusters: &[Cluster]| clusters.iter().map(|c| (c.start, c.length, (c.advance * 100.).round(), c.color)).collect::<Vec<_>>();
            let (grown, fresh) = (letters(&grown), letters(&fresh));
            if grown != fresh {
                let at = grown.iter().zip(&fresh).position(|(a, b)| a != b).unwrap_or(grown.len().min(fresh.len()));
                let units: Vec<u16> = text.encode_utf16().collect();
                let start = fresh.get(at).map_or(0, |c| c.0 as usize);
                panic!(
                    "DIFF case {case} split {split} at {at}/{} {:?} {:?} before {:?} after {:?}",
                    fresh.len(),
                    grown.get(at),
                    fresh.get(at),
                    String::from_utf16_lossy(&units[start.saturating_sub(30)..start]),
                    String::from_utf16_lossy(&units[start..])
                );
            }
        }
    }
    assert!(reused > 800, "{reused}");
}

#[test]
fn the_block_editors_button_row_uses_the_widths_of_its_shaped_labels() {
    use loom_render::text::blocks::{ButtonAlignment, button_row, fit_buttons};
    use loom_runtime::{controls::Point, layout::host_text::HostTextStep};
    use std::sync::Arc;

    loom_paragraphs_open();
    let mut cache = Paragraphs::default();
    let face = Face {
        weight: 600.,
        ..face()
    };
    let metrics = face.metrics().unwrap();
    let font = Arc::new(editor::Font {
        face: face.family.into(),
        size: face.size.into(),
        weight: face.weight.into(),
        ascender: metrics.ascent.into(),
        descender: -f64::from(metrics.descent),
        ..editor::Font::default()
    });
    let style = Arc::new(editor::Style {
        font: font.clone(),
        ..editor::Style::default()
    });
    let titles = ["Open", "Open the settings"];
    let mut measured = |text: &str| {
        cache
            .clusters(text, face, 0., false)
            .unwrap()
            .iter()
            .map(|cluster| f64::from(cluster.advance))
            .sum::<f64>()
    };
    let [short, long] = titles.map(&mut measured);
    let label = |text: &str| {
        let mut label = editor::Layout::new(editor::Settings {
            plain: font.clone(),
            ..editor::Settings::default()
        });
        let units = text.encode_utf16().collect::<Vec<_>>();
        label.replace(0..0, &units, [(units.len(), style.clone())]);
        label
    };
    let mut labels = titles.map(&label);
    let row = button_row::ButtonRow {
        height: 32.,
        spacing: 6.,
        limit: 8,
        padding: 7.,
        minimum_padding: 6.,
    };
    let fit = |labels: &mut [editor::Layout], width, badge| {
        fit_buttons(&row, labels, ButtonAlignment::Left, width, false, |index| {
            button_row::Style {
                is_link: false,
                badge_reserve: if index == 0 { badge } else { 0. },
            }
        })
    };
    let packed = fit(&mut labels, 368., 28.);
    let first = packed.frames[0];
    let second = packed.frames[1];
    assert!(short > 0. && long > short);
    assert_eq!(packed.attachments[0].width, short);
    assert_eq!(packed.attachments[1].width, long);
    assert_eq!(first.width, short + 56.);
    assert_eq!(second.width, long + 14.);
    assert!(second.width > first.width && first.width > 14.);
    assert_eq!((first.x, first.y), (0., 0.));
    assert_eq!((second.x, second.y), (first.width + row.spacing, 0.));
    assert_eq!(packed.total_height, row.height);
    let narrow = fit(&mut labels, long + 13., 28.);
    let second = narrow.frames[1];
    assert_eq!((second.x, second.y), (0., row.height + row.spacing));
    assert_eq!(second.width, long + 12.);
    assert_eq!(narrow.attachments[1].padding, 6.);
    assert!(!narrow.attachments[1].truncated);
    assert_eq!(narrow.total_height, row.height * 2. + row.spacing);
    let mut spaced = label("Open");
    let emoji = Arc::new(editor::Style {
        attachment: Some(editor::Attachment {
            width: 16.75,
            height: font.ascender - font.descender,
            offset: -font.descender,
        }),
        ..(*style).clone()
    });
    spaced.replace(0..0, &[0xfffc; 2], [(1, emoji.clone()), (1, emoji)]);
    let packed = fit(std::slice::from_mut(&mut spaced), 368., 0.);
    assert_eq!(packed.attachments[0].width, 33.5 + short);
    assert_eq!(spaced.glyph(2).x, 33.5);
    let titles = ["Open\nthe settings", "\nOpen", "Open\u{2028}the settings"];
    let mut labels = titles.map(&label);
    let packed = fit(&mut labels, 368., 0.);
    assert_eq!(packed.attachments[2].width, long);
    assert_eq!(packed.frames[2].width, long + 14.);
    assert!(!packed.attachments[2].truncated);
    for (index, width) in [long, measured(" Open")].into_iter().enumerate() {
        assert_eq!(packed.attachments[index].width, width);
        assert_eq!(packed.frames[index].width, width + 14.);
        assert!(!packed.attachments[index].truncated);
        let split = measured(titles[index]);
        let rounded = width as f32;
        assert!((width - split).abs() <= f64::from(rounded.next_up() - rounded));
    }
    let mut rtl = label("אבגדהוז");
    let clipped = fit(std::slice::from_mut(&mut rtl), 40., 0.);
    let mut steps = Vec::new();
    let drawn = rtl.used().unwrap();
    rtl.draw(drawn, 1., Point::default(), &[], &[], &mut steps)
        .unwrap();
    let [HostTextStep::Letters(mark), HostTextStep::Letters(letters)] = steps.as_slice() else {
        panic!("{steps:?}")
    };
    assert!(mark.text.ends_with('…'));
    assert_eq!(mark.x, 0.);
    assert!(letters.x > 0. && letters.x < drawn.width);
    assert!(clipped.attachments[0].truncated);
    assert_eq!(clipped.attachments[0].width, drawn.width);
    assert_eq!(
        clipped.attachments[0].visible,
        letters.text.encode_utf16().count()
    );
    text::SHAPED.take();
    let mut again = Vec::new();
    rtl.draw(drawn, 1., Point::default(), &[], &[], &mut again)
        .unwrap();
    assert_eq!(again, steps);
    assert!(text::SHAPED.take().is_empty());
}
