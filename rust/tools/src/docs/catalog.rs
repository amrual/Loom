use super::{BUNDLED, command::document, search::Index};
use crate::{Value, protocol::encode};
use loom_compiler::{documentation::catalog, libraries::Library};

pub use loom_compiler::documentation::{guide::symbol, topics::SYMBOL_PAGES};

pub struct Catalog {
    pub entries: Vec<Value>,
    pub libraries: Vec<Value>,
    pub manifests: Vec<Value>,
}

thread_local! {
    static SHARED: Catalog = Catalog::new();
}

pub fn with<T>(work: impl FnOnce(&Catalog) -> T) -> T {
    SHARED.with(work)
}

impl Catalog {
    fn new() -> Self {
        let lines = loom_compiler::libraries::STANDARD.lines();
        let read = |line: &str| {
            crate::json::read(line.as_bytes(), 100_000, 24, true).expect("invalid bundled catalog")
        };
        let manifests: Vec<_> = lines.map(read).collect();
        let documents = manifests.iter().map(|manifest| {
            let library = Library::from_json(&encode(manifest)).expect("invalid bundled library");
            document(&library, manifest)
        });
        Self {
            entries: catalog::with(<[_]>::to_vec),
            libraries: documents.collect(),
            manifests,
        }
    }

    pub fn index(&self) -> &'static Index {
        BUNDLED.index()
    }
}
