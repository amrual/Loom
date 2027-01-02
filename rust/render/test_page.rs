use loom_compiler::{
    Options, Trust,
    libraries::{Libraries, Library},
};

const APP: u32 = 2;

pub(super) fn int(n: i64) -> Vec<u8> {
    [&[3][..], &n.to_le_bytes()].concat()
}

pub(super) fn num(n: f64) -> Vec<u8> {
    [&[4][..], &n.to_le_bytes()].concat()
}

pub(super) fn flag(on: bool) -> Vec<u8> {
    vec![1 + u8::from(on)]
}

pub(super) fn text(s: &str) -> Vec<u8> {
    [&[5][..], &(s.len() as u32).to_le_bytes(), s.as_bytes()].concat()
}

pub(super) fn list(items: &[Vec<u8>]) -> Vec<u8> {
    [
        &[6][..],
        &(items.len() as u32).to_le_bytes(),
        &items.concat(),
    ]
    .concat()
}

type Font<'a> = (&'a str, f64, f64, &'a str, bool, &'a str);

pub(super) fn table(plain: &[Font<'_>], own: &[Font<'_>], families: [[&str; 9]; 2]) -> Vec<u8> {
    let rows = |fonts: &[Font<'_>]| {
        let row = |&(name, size, weight, family, has_fixed_digits, features): &Font<'_>| {
            [
                text(name),
                num(size),
                num(weight),
                text(family),
                flag(has_fixed_digits),
                text(features),
            ]
        };
        list(&fonts.iter().flat_map(row).collect::<Vec<_>>())
    };
    let [of_page, of_app] = families.map(|names| list(&names.map(text)));
    list(&[rows(plain), rows(own), of_page, of_app])
}

pub(super) fn open(
    source: &str,
    values: &[(&str, Vec<u8>)],
    fonts: Vec<u8>,
    app: extern "C" fn(u64, u32, u64, usize),
) -> (u64, Vec<String>) {
    open_with(source, values, fonts, app, &[])
}

pub(super) fn open_with(
    source: &str,
    values: &[(&str, Vec<u8>)],
    fonts: Vec<u8>,
    app: extern "C" fn(u64, u32, u64, usize),
    modes: &[&str],
) -> (u64, Vec<String>) {
    let mut libraries = Libraries::standard();
    libraries.declare(
        Library::from_json(r#"{"name": "app", "functions": [{"name": "room", "access": "app"}]}"#)
            .unwrap(),
    );
    let options = Options {
        trust: Trust::App,
        prelude: None,
        libraries: &libraries,
        resolver: None,
        source_id: None,
        lints: false,
        pixels: false,
    };
    let document = loom_compiler::compile(source, &options).unwrap().document;
    let bytes = document.encoded().unwrap();
    let surface = list(&[
        int(0),
        int(0),
        int(0),
        int(1),
        int(1),
        int(0),
        vec![0],
        int(0),
    ]);
    let functions = document
        .functions
        .iter()
        .filter(|name| !name.starts_with("time."))
        .map(|name| {
            let kinds = match name.split_once('.').unwrap().0 {
                "app" => [0, 2, 0, 0],
                "text" => [0, 0, 0, 4],
                "scroll" | "effects" => [1, 0, 1, 4],
                _ => [2, 0, 0, 4],
            };
            list(&[&[text(name)][..], &kinds.map(int)].concat())
        });
    let bindings = list(&functions.collect::<Vec<_>>());
    let sources = document
        .sources
        .iter()
        .map(|source| list(&[int(source.slot.into()), int(0)]));
    let given = document.state.iter().zip(0..).flat_map(|(slot, at)| {
        values
            .iter()
            .filter(move |(name, _)| *name == &*slot.name)
            .map(move |(_, value)| list(&[int(at), value.clone()]))
    });
    let state = list(&sources.chain(given).collect::<Vec<_>>());
    let record = vec![7, 0, 0, 0, 0];
    let mut settings = vec![surface, bindings, state, record, vec![0], flag(true), text("drawsPins")];
    settings.extend(modes.iter().map(|mode| text(mode)));
    settings.extend([text("fonts"), fonts]);
    let config = [b"LPI1".to_vec(), list(&settings)].concat();
    let opened = loom_bridge::loom_page_open_hosted(
        bytes.as_ptr(),
        bytes.len(),
        APP,
        config.as_ptr(),
        config.len(),
        1,
        Some(app),
    )
    .answer;
    assert_eq!((opened.state, opened.reason), (0, 0));
    let slots = document
        .state
        .iter()
        .map(|slot| slot.name.to_string())
        .collect();
    (opened.id, slots)
}
