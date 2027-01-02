#![forbid(unsafe_code)]

use loom_compiler::libraries::Libraries;
use loom_compiler::{CompileError, Compiled, Options, compile};

fn compiled(source: &str) -> Result<Compiled, CompileError> {
    let libraries = Libraries::standard();
    compile(
        source,
        &Options {
            trust: loom_compiler::Trust::App,
            prelude: None,
            libraries: &libraries,
            resolver: None,
            source_id: None,
            lints: false,
            pixels: false,
        },
    )
}

#[test]
fn a_curve_in_with_animation_says_what_it_takes() {
    for argument in [".spring", "duration: 0.3", "0.2 + 0.1", "0.3, .spring", ".easeOut(duration: 0.2)"] {
        let source =
            format!("state on = false\nButton(\"a\") {{ withAnimation({argument}) {{ on = true }} }}");
        let error = compiled(&source).err().unwrap();
        assert!(error.message.starts_with("withAnimation takes a duration in seconds"), "{}", error.message);
        assert_eq!(error.line, 2);
    }
    for argument in ["", "(0.3)", "()"] {
        let source = format!("state on = false\nButton(\"a\") {{ withAnimation{argument} {{ on = true }} }}");
        assert!(compiled(&source).is_ok(), "{argument}");
    }
}

#[test]
fn a_missing_parenthesis_keeps_its_own_message() {
    for argument in ["(0.3 { on = true }", "(0.3"] {
        let source = format!("state on = false\nButton(\"a\") {{ withAnimation{argument}\n}}");
        let error = compiled(&source).err().unwrap();
        assert_eq!(error.message, "expected ')'", "{argument}");
    }
    for argument in ["(0.3 }", "(0.3}", "( }", "(0.3; }", "(0.3] }"] {
        let source = format!("state on = false\nButton(\"a\") {{ withAnimation{argument}");
        let error = compiled(&source).err().unwrap();
        assert_eq!(error.message, "expected ')'", "{argument}");
    }
}

#[test]
fn a_curve_after_multichar_graphemes_says_what_it_takes() {
    for label in ["e\u{301}", "👩\u{200d}💻", "🇮🇹"] {
        let curve = format!("state on = false\nButton(\"{label}\") {{ withAnimation(.spring) {{ on = true }} }}");
        let error = compiled(&curve).err().unwrap();
        assert!(
            error.message.starts_with("withAnimation takes a duration in seconds"),
            "{label:?}: {}",
            error.message
        );
    }
}

#[test]
fn a_missing_parenthesis_after_multichar_graphemes_keeps_its_own_message() {
    for label in ["e\u{301}", "👩\u{200d}💻", "🇮🇹"] {
        for argument in ["(0.3 { on = true }", "(0.3"] {
            let unclosed = format!("state on = false\nButton(\"{label}\") {{ withAnimation{argument}\n}}");
            let error = compiled(&unclosed).err().unwrap();
            assert_eq!(error.message, "expected ')'", "{label:?} {argument}");
        }
        for argument in ["(0.3 }", "(0.3] }"] {
            let unclosed = format!("state on = false\nButton(\"{label}\") {{ withAnimation{argument}");
            let error = compiled(&unclosed).err().unwrap();
            assert_eq!(error.message, "expected ')'", "{label:?} {argument}");
        }
    }
}
