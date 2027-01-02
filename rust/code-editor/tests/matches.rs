use loom_code_editor::{CodeBuffer, CodeMatches, CodeTokenPages, NsRange, Syntax, TokenKind, classify};

fn found(text: &str, query: &str) -> Vec<NsRange> {
    CodeMatches::new(query, &CodeBuffer::new(text, Syntax::Loom)).ranges().to_vec()
}

#[test]
fn a_search_ignores_case_and_the_form_of_an_accent() {
    assert_eq!(found("Total total TOTAL", "total"), [NsRange::new(0, 5), NsRange::new(6, 5), NsRange::new(12, 5)]);
    assert_eq!(found("e\u{301} é", "é"), [NsRange::new(0, 2), NsRange::new(3, 1)]);
    assert_eq!(found("Straße", "ss"), [NsRange::new(4, 1)]);
    assert!(found("abc", "").is_empty());
}

#[test]
fn armenian_ligatures_keep_the_source_range_in_both_directions() {
    for (ligature, pair) in [
        ("և", "եւ"),
        ("ﬓ", "մն"),
        ("ﬔ", "մե"),
        ("ﬕ", "մի"),
        ("ﬖ", "վն"),
        ("ﬗ", "մխ"),
    ] {
        let text = format!("📝{ligature} {pair}");
        let expected = [NsRange::new(2, 1), NsRange::new(4, 2)];
        assert_eq!(found(&text, ligature), expected);
        assert_eq!(found(&text, &pair.to_uppercase()), expected);
    }
}

#[test]
fn editing_an_armenian_ligature_moves_the_following_match() {
    let mut code = CodeBuffer::new("մն\nﬓ", Syntax::Plain);
    let mut matches = CodeMatches::new("ՄՆ", &code);
    code.insert("ﬓ", Some(NsRange::new(0, 2)));
    matches.replace(code.take_change().unwrap(), &code);
    assert_eq!(matches.ranges(), [NsRange::new(0, 1), NsRange::new(2, 1)]);
    code.undo();
    matches.replace(code.take_change().unwrap(), &code);
    assert_eq!(matches.ranges(), [NsRange::new(0, 2), NsRange::new(3, 1)]);
}

#[test]
fn a_query_can_start_with_a_mark_outside_the_bmp() {
    assert_eq!(found("👍🏽 A🏽", "🏽"), [NsRange::new(2, 2), NsRange::new(6, 2)]);
    assert_eq!(found("葛\u{e0100}!", "\u{e0100}!"), [NsRange::new(1, 3)]);
    assert_eq!(found("e\u{301}", "\u{301}"), [NsRange::new(1, 1)]);
    assert!(found("👍🏽", "👍").is_empty());
}

#[test]
fn a_mark_at_the_start_of_a_line_matches_before_and_after_an_edit() {
    let mut code = CodeBuffer::new("x\r\n🏽 medium", Syntax::Plain);
    let mut matches = CodeMatches::new("🏽", &code);
    code.insert(".", Some(NsRange::new(code.length(), 0)));
    matches.replace(code.take_change().unwrap(), &code);
    assert_eq!(matches.ranges(), CodeMatches::new("🏽", &code).ranges());
    code.undo();
    matches.replace(code.take_change().unwrap(), &code);
    assert_eq!(matches.ranges(), [NsRange::new(3, 2)]);
    assert_eq!(matches.ranges(), CodeMatches::new("🏽", &code).ranges());
}

#[test]
fn a_search_stops_at_the_limit() {
    assert_eq!(found(&"a".repeat(CodeMatches::LIMIT + 10), "a").len(), CodeMatches::LIMIT);
}

#[test]
fn json_colors_and_a_search_use_the_same_offsets() {
    let source = "{\"key\": true}\n".repeat(40) + "{\"label\":\"漢\"}\n";
    let mut code = CodeBuffer::new(&source, Syntax::Json);
    let mut matches = CodeMatches::new("漢", &code);
    let mut tokens = CodeTokenPages::new(code.units(), Syntax::Json, Default::default());
    let at = source.split('漢').next().unwrap().len();
    assert_eq!(matches.ranges(), [NsRange::new(at, 1)]);
    code.insert("😀", Some(NsRange::new(at, 0)));
    let change = code.take_change().unwrap();
    matches.replace(change, &code);
    let repaint = tokens.replace(NsRange::new(at, 0), change.inserted, code.units());
    assert_eq!(matches.ranges(), [NsRange::new(at + 2, 1)]);
    assert!((repaint.range.location..repaint.range.max()).contains(&(at + 2)));
    assert_eq!(tokens.kind_at(at + 2), Some(TokenKind::String));
    assert_eq!(tokens.tokens(), classify(code.units(), Syntax::Json, &Default::default()));
}

#[test]
fn find_folds_the_case_of_every_letter() {
    for (text, query) in [
        ("µ", "Μ"),
        ("μ", "µ"),
        ("ϐϑϕϖϰϱϵẛ", "ΒΘΦΠΚΡΕṠ"),
        ("ᾳ ᾀ ῷ", "ΑΙ ἈΙ Ω\u{342}Ι"),
        ("ǰ ẖ ᲀ", "J\u{30C} H\u{331} В"),
        ("α\u{345}", "ΑΙ"),
    ] {
        let code = CodeBuffer::new(text, Syntax::Plain);
        assert_eq!(CodeMatches::new(query, &code).ranges().len(), 1, "{text} {query}");
    }
    let code = CodeBuffer::new("µ\r\nµ\nμ 👍 µ\u{301} á", Syntax::Plain);
    assert_eq!(CodeMatches::new("Μ", &code).ranges().len(), 3);
    assert_eq!(CodeMatches::new("Μ\u{301}", &code).ranges().len(), 1);
    assert!(CodeMatches::new("a", &code).ranges().is_empty());
    assert!(CodeMatches::new("µ", &CodeBuffer::new("", Syntax::Plain)).ranges().is_empty());
}
