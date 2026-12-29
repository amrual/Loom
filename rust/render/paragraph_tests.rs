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
        self.cache.lookup(source, face(), 0., remember, || {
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
        cache.lookup("a", Face { flags, ..face() }, 0., remember, || {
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
fn the_host_reuses_only_a_successfully_read_paragraph() {
    fn shape(cache: &mut Opaque<HostParagraphs>, remember: bool) -> LoomParagraphResult {
        loom_paragraphs_shape(
            cache,
            c"hello".into(),
            c".SystemUIFont".into(),
            14.,
            400.,
            0,
            0.,
            c"".into(),
            remember,
        )
    }

    let mut cache = loom_paragraphs_open();
    let first = shape(&mut cache, true);
    assert!(first.count > 0 && first.retained && !first.reused);
    assert!(!shape(&mut cache, true).reused);
    assert!(!loom_paragraphs_read(&mut cache, [].as_mut_slice().into()));
    assert!(!shape(&mut cache, true).reused);
    let mut output = vec![Cluster::default(); first.count];
    assert!(loom_paragraphs_read(&mut cache, output.as_mut_slice().into()));
    assert!(shape(&mut cache, true).reused);
    let private = shape(&mut cache, false);
    assert!(!private.retained && !private.reused);
    let mut other = vec![Cluster::default(); private.count];
    assert!(loom_paragraphs_read(&mut cache, other.as_mut_slice().into()));
    assert_eq!(output, other);
    assert!(!shape(&mut cache, true).reused);
    loom_paragraphs_close(cache);
}
