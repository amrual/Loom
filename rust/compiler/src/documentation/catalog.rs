use super::{
    descriptions,
    index_sources::{self, get},
    reference::VIEWS,
    search::Section,
    topics::{SYMBOL_PAGES, page},
};
use crate::Value;

thread_local! {
    static ENTRIES: Vec<Value> = read();
}

pub fn with<T>(work: impl FnOnce(&[Value]) -> T) -> T {
    ENTRIES.with(|entries| work(entries))
}

pub fn sections() -> Vec<Section> {
    with(|entries| entries.iter().map(index_sources::catalog_entry).collect())
}

pub fn page_sections<'a>(pages: impl Iterator<Item = (&'a str, &'a str)>) -> Vec<Section> {
    with(|entries| {
        let entries = entries.iter().filter(|entry| matches!(get(entry, "kind"), "view" | "modifier"));
        index_sources::language_pages(pages, entries.map(|entry| get(entry, "name"))).collect()
    })
}

fn read() -> Vec<Value> {
    let views = VIEWS.iter().copied().collect();
    let pages = SYMBOL_PAGES.iter().filter_map(|&topic| page(topic).map(|text| (topic, text)));
    let symbols = descriptions(&views, pages);
    let lines = include_str!("../../../tools/resources/entries.jsonl").lines();
    lines
        .map(|line| {
            let mut entry = crate::json::read(line.as_bytes(), 100_000, 24, true).expect("invalid bundled catalog");
            let place = match get(&entry, "kind") {
                "view" => ("views", "Index"),
                "modifier" => ("reference", "Properties"),
                "function" => ("stdlib", "Standard library"),
                "timer" => ("state", "Timers"),
                "type" => ("language", "Typed records and enums"),
                _ => return entry,
            };
            let mut fields = vec![("topic", place.0.to_owned()), ("section", place.1.to_owned())];
            if matches!(get(&entry, "kind"), "view" | "modifier") {
                let detail = match symbols.get(get(&entry, "name")) {
                    Some(symbol) => {
                        fields = vec![("topic", symbol.topic.to_owned()), ("section", symbol.heading.to_owned())];
                        symbol.body.clone()
                    }
                    None => get(&entry, "summary").to_owned(),
                };
                fields.push(("detail", detail));
            }
            if let Value::Record(record) = &mut entry {
                for (name, text) in fields {
                    record.set(name, Value::string(&text));
                }
            }
            entry
        })
        .collect()
}
