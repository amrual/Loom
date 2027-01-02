use super::*;
use super::super::super::drag_out;

#[test]
fn a_page_hears_whether_the_files_it_names_can_be_dragged() {
    let _guard = exclusive();
    let folder = std::env::temp_dir().join(format!("loom-file-drag-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let file = folder.join("a.txt");
    std::fs::write(&file, "a").unwrap();
    let [folder_path, file, missing] = [folder.clone(), file, folder.join("gone.png")].map(|path| path.to_str().unwrap().to_owned());
    let mixed = [Input::List(&[Input::Text(&missing), Input::Text(&file), Input::Text("")])];

    let (_shown, page) = super::timers::started("Rect().fillWidth().fillHeight()", &Heard::default());
    drag_out::pressed(gpui::point(gpui::px(10.), gpui::px(10.)));
    assert!(page.takes("dragFiles", &mixed));
    assert!(page.takes("dragFiles", &[Input::Text(&folder_path)]));
    assert!(!page.takes("dragFiles", &[Input::Text(&missing)]));
    assert!(!page.takes("dragFiles", &[]));
    drag_out::released();
    std::fs::remove_file(file).unwrap();
    std::fs::remove_dir(folder).unwrap();
}
