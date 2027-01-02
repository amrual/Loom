use super::{ask, commands, host, int, list, motion_tests, open_hosted, text};
use crate::page::{queries, with_page_snapshot};
use loom_runtime::layout::tree::Kind;
use loom_runtime::session::Input;

fn items(edited: bool) -> Vec<u8> {
    let key = |s: &str| text(s)[1..].to_vec();
    let row = |i| {
        let title = if edited && i == 4 {
            text("edited")
        } else {
            text(&format!("t{i}"))
        };
        [vec![7, 2, 0, 0, 0], key("id"), int(i), key("title"), title].concat()
    };
    list(&(0..8).map(row).collect::<Vec<_>>())
}

fn page(state: &str, row: &str) -> u64 {
    extern "C" fn noop(_: u64, _: u32, _: u64, _: usize) {}
    let source = format!(
        "state items = []\n{state}\nScrollView {{ List {{ for it in items key it.id {{ {row} }} }} }}"
    );
    let doc = motion_tests::test_document(&source);
    let config = commands(&[
        list(&[list(&[int(0), items(false)])]),
        vec![7, 0, 0, 0, 0],
        vec![0],
        vec![2],
        text("rawInputs"),
    ]);
    let opened = open_hosted(Some(&doc), 2, Some(&config), host::Asker::new(0, noop));
    assert_eq!(opened.state, crate::DONE);
    opened.id
}

fn elements(page: u64, revision: u64) -> Vec<u8> {
    queries::query(
        page,
        &[Input::Text("elements"), Input::Int(revision as i64)],
    )
    .unwrap()
}

fn show(page: u64, indices: &[usize]) -> Vec<u8> {
    let (node, id, revision) = with_page_snapshot(page, |s| {
        let list = s
            .session
            .instances()
            .iter()
            .find(|i| s.session.lazy_rows(i.identity).is_some())
            .unwrap();
        (list.node.0, list.identity.0, s.session.revision())
    })
    .unwrap();
    let rows = list(&[
        int(node as usize),
        list(&indices.iter().copied().map(int).collect::<Vec<_>>()),
    ]);
    ask(
        page,
        &[text("projectChanges"), list(&[rows]), int(id as usize)],
    )
    .unwrap();
    with_page_snapshot(page, |s| {
        let visible: Vec<_> = s
            .session
            .instances()
            .iter()
            .filter_map(|i| i.row_index.map(|r| r as usize))
            .collect();
        assert_eq!(visible, indices);
    })
    .unwrap();
    elements(page, revision)
}

fn set(page: u64, slot: usize, value: Vec<u8>, watches: bool) {
    let prior = with_page_snapshot(page, |s| s.session.revision()).unwrap();
    ask(
        page,
        &[text("send"), int(1), list(&[int(0), int(slot), value])],
    )
    .unwrap();
    if watches {
        ask(page, &[text("projectChanges"), list(&[])]).unwrap();
    }
    elements(page, prior);
}

fn labels(page: u64, tree: &[u8], nested: bool) -> Vec<String> {
    with_page_snapshot(page, |s| {
        let nodes = s.session.instances();
        let mut parent = nodes.iter().position(|i| i.row_index == Some(4)).unwrap();
        if nested {
            parent = nodes
                .iter()
                .position(|i| i.parent == Some(parent as u32))
                .unwrap();
        }
        let mut remaining = tree;
        nodes
            .iter()
            .enumerate()
            .filter(|(_, i)| i.parent == Some(parent as u32))
            .map(|(index, i)| {
                assert_eq!(i.kind, Kind::Text as u8);
                let props = i.properties.slice(s.session.properties()).unwrap();
                let value = props.iter().find(|p| p.key == 0).unwrap().value;
                let label = s.session.values().text(value).unwrap();
                let mut property = Vec::new();
                host::append_inspected(s.session, index as u32, &mut property).unwrap();
                let expected = [0u16.to_le_bytes().to_vec(), text(&label)].concat();
                assert!(
                    property
                        .windows(expected.len())
                        .any(|bytes| bytes == expected)
                );
                let at = remaining
                    .windows(property.len())
                    .position(|bytes| bytes == property)
                    .expect(&label);
                remaining = &remaining[at + property.len()..];
                label
            })
            .collect()
    })
    .unwrap()
}

fn reuse_watched_row() -> (u64, Vec<u8>) {
    let page = page(
        "state changes = 0",
        "Text(it.title).onChange(of: it.title) { changes += 1 }",
    );
    ask(page, &[text("projectChanges"), list(&[])]).unwrap();
    show(page, &[0]);
    show(page, &[]);
    (page, show(page, &[4]))
}

#[test]
fn changing_rows_does_not_fire_on_change() {
    let (page, tree) = reuse_watched_row();
    assert_eq!(labels(page, &tree, false), ["t4"]);
    assert_eq!(ask(page, &[text("read"), int(1)]).unwrap(), int(0));
    assert!(crate::free(page));
}

#[test]
fn editing_the_reused_row_fires_on_change_once() {
    let (page, _) = reuse_watched_row();
    assert_eq!(ask(page, &[text("read"), int(0)]).unwrap(), items(false));
    set(page, 0, items(true), true);
    assert_eq!(ask(page, &[text("read"), int(1)]).unwrap(), int(1));
    assert!(crate::free(page));
}

fn change_while_released(page: u64, value: Vec<u8>) -> Vec<u8> {
    show(page, &[0]);
    show(page, &[0, 1]);
    show(page, &[1]);
    set(page, 1, value, false);
    show(page, &[1, 4])
}

#[test]
fn a_reused_row_reads_state_changed_while_released() {
    let page = page(
        r#"state name = "old""#,
        "HStack { Text(it.title); Text(name) }",
    );
    let tree = change_while_released(page, text("new"));
    assert_eq!(labels(page, &tree, true), ["t4", "new"]);
    assert!(crate::free(page));
}

#[test]
fn a_reused_row_follows_a_condition_changed_while_released() {
    let page = page(
        "state editing = false",
        "VStack { let title = it.title; Text(title); if editing { Rect() } }",
    );
    let tree = change_while_released(page, vec![2]);
    assert!(tree.ends_with(&[Kind::Rect as u8, 0, 0, 0, 0]));
    with_page_snapshot(page, |s| {
        let nodes = s.session.instances();
        let mut rects = nodes
            .iter()
            .filter(|i| i.kind == Kind::Rect as u8)
            .filter(|i| {
                let mut parent = i.parent;
                while let Some(at) = parent {
                    let node = &nodes[at as usize];
                    if node.row_index == Some(4) {
                        return true;
                    }
                    parent = node.parent;
                }
                false
            });
        let rect = rects.next().unwrap();
        assert!(rects.next().is_none());
        let mut header = rect.parent.unwrap().to_le_bytes().to_vec();
        header.extend(rect.node.0.to_le_bytes());
        header.push(Kind::Rect as u8);
        assert!(tree.windows(header.len()).any(|bytes| bytes == header));
    })
    .unwrap();
    assert!(crate::free(page));
}

#[test]
fn leases_follow_the_session_and_end_once_without_a_host_list_copy() {
    extern "C" fn prepare(_: u64, kind: u32, request: u64, _: usize) {
        if kind == host::ROW_PREPARE { host::answer(request, Some(&[1])); }
    }
    let open = |source, trust| {
        let doc = motion_tests::test_document(source);
        let config = commands(&[list(&[]), vec![7, 0, 0, 0, 0], vec![0], vec![2], text("rawInputs")]);
        let page = open_hosted(Some(&doc), trust, Some(&config), host::Asker::new(1, prepare));
        assert_eq!(page.state, crate::DONE);
        page.id
    };
    let source = "List { for n in range(8) key n { Rect() } }";
    let bind = |page| ask(page, &[text("leaseLists"), vec![0]]);
    let retire = |page| ask(page, &[text("retireRows")]).unwrap();
    let page = open(source, 2);
    bind(page).unwrap();
    show(page, &[1, 2]);
    assert!(retire(page).is_empty());
    let first = with_page_snapshot(page, |s| s.session.instances().iter().find(|i| i.row_index == Some(1)).unwrap().identity.0).unwrap();
    show(page, &[2]);
    assert_eq!(retire(page), first.to_le_bytes());
    assert!(retire(page).is_empty());
    ask(page, &[text("leaseLists"), list(&[])]).unwrap();
    assert_eq!(retire(page).len(), 8);
    assert!(retire(page).is_empty());
    bind(page).unwrap();
    assert_eq!(ask(page, &[text("retireRows"), vec![2]]).unwrap(), [1]);
    assert!(with_page_snapshot(page, |s| s.session.leased_lists().is_empty()).unwrap());
    assert!(retire(page).is_empty());
    assert!(crate::free(page));
    for page in [
        open(source, 0),
        open(&format!("VStack {{ {source} {source} }}"), 2),
        open("state offset = 0\nList { for n in range(8) key (n + offset) { Rect() } }", 2),
    ] {
        assert!(bind(page).is_none());
        assert!(crate::free(page));
    }
}

#[test]
fn projecting_one_row_keeps_the_window_and_retained_rows() {
    let page = page("", "Text(it.title)");
    show(page, &[1, 3, 4]);
    let id = with_page_snapshot(page, |s| {
        s.session.instances().iter().find(|i| s.session.lazy_rows(i.identity).is_some()).unwrap().identity
    }).unwrap();
    let change = |row, target| ask(page, &[text("projectChanges"), int(id.0 as usize), row, target]);
    let visible = || with_page_snapshot(page, |s| {
        s.session.instances().iter().filter_map(|i| i.row_index).collect::<Vec<_>>()
    }).unwrap();
    change(int(6), int(4)).unwrap();
    assert_eq!(visible(), [1, 3, 4, 6]);
    change(int(3), vec![0]).unwrap();
    assert_eq!(visible(), [1, 4, 6]);
    change(int(2), int(5)).unwrap();
    assert_eq!(visible(), [1, 2, 4, 5, 6]);
    assert!(change(int(8), int(8)).is_none());
    assert_eq!(visible(), [1, 2, 4, 5, 6]);
    change(vec![0], vec![0]).unwrap();
    assert_eq!(visible(), [0, 1, 2, 3, 4, 5, 6, 7]);
    assert!(crate::free(page));
}
