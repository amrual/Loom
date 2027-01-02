use super::{
    Error, Snapshot, desktop_rows, packed,
    resources::{Face, Paragraphs, ShapedText},
};
use loom_render::{
    edit_menu::{EditMenu, EditMenuColors, EditMenuDrawing, EditOffer, MenuLayout, Pose, SIDE, ShownEditMenu, WIDEST},
    runtime::{Align, Page, Point},
    tooltip::Ink,
};

struct Drawn {
    menu: EditMenu,
    pose: Pose,
    _titles: Vec<ShapedText>,
}

#[derive(Default)]
pub(super) struct EditMenus {
    drawn: Vec<Drawn>,
    look: Option<(EditMenuColors, (u64, u64))>,
    generation: u64,
}

fn face(color: u32) -> Face<'static> {
    Face { family: super::family(400.), size: 13., weight: 400., flags: 0, color }
}

fn look(snapshot: &Snapshot<'_, '_>) -> (EditMenuColors, (u64, u64)) {
    let theme = &snapshot.layout.theme;
    let tokens = ["text", "card", "separator", "accent"].map(|token| theme.color(Ink::NONE, token));
    (paint(tokens), (snapshot.session_id, snapshot.resources))
}

fn paint([text, card, separator, accent]: [loom_render::runtime::Rgba; 4]) -> EditMenuColors {
    EditMenuColors {
        text: packed(text, 1.),
        disabled: packed(text, 0.35),
        card: packed(card, 1.),
        separator: packed(separator, 1.),
        accent: packed(accent, 1.),
    }
}

impl EditMenus {
    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn is_current(&self, snapshot: &Snapshot<'_, '_>) -> bool {
        let mut shown = snapshot.edit_menus.iter().flatten().peekable();
        if shown.peek().is_none() && self.drawn.is_empty() {
            return true;
        }
        self.look == Some(look(snapshot))
            && self.drawn.iter().map(|drawn| (&drawn.menu, drawn.pose)).eq(shown.map(|shown| (shown.menu, shown.pose)))
    }

    pub fn open(paragraphs: &mut Paragraphs, page: &mut Page<'_>, click: Point, offer: EditOffer) -> Result<(), Error> {
        let mut widest: f64 = 0.;
        for offered in &offer.commands {
            let laid = desktop_rows::plain(paragraphs, &offered.title, face(0), WIDEST, 1)?;
            widest = widest.max(laid.measured(&mut Vec::new(), WIDEST)?.size.width);
        }
        page.show_edit_menu(click, offer, widest);
        Ok(())
    }

    pub fn prepare(
        &mut self,
        drawings: &mut Vec<EditMenuDrawing>,
        paragraphs: &mut Paragraphs,
        snapshot: &Snapshot<'_, '_>,
    ) -> Result<(), Error> {
        if self.is_current(snapshot) {
            return Ok(());
        }
        self.generation += 1;
        let look = look(snapshot);
        let keeps = self.look.replace(look) == Some(look);
        let mut former: Vec<_> = self.drawn.drain(..).zip(drawings.drain(..)).filter(|_| keeps).collect();
        for &ShownEditMenu { menu, pose } in snapshot.edit_menus.iter().flatten() {
            let (drawn, drawing) = match former.iter().position(|(drawn, _)| drawn.menu == *menu) {
                Some(index) => {
                    let (drawn, mut drawing) = former.swap_remove(index);
                    drawing.pose([menu.anchor.x, menu.anchor.y], pose);
                    (Drawn { pose, ..drawn }, drawing)
                }
                None => draw(paragraphs, &look.0, menu, pose)?,
            };
            self.drawn.push(drawn);
            drawings.push(drawing);
        }
        Ok(())
    }
}

fn draw(paragraphs: &mut Paragraphs, colors: &EditMenuColors, menu: &EditMenu, pose: Pose) -> Result<(Drawn, EditMenuDrawing), Error> {
    let worn = menu.tokens.map(paint);
    let (titles, drawing) = draw_rows(paragraphs, worn.as_ref().unwrap_or(colors), &menu.into(), pose)?;
    Ok((Drawn { menu: menu.clone(), pose, _titles: titles }, drawing))
}

fn draw_rows(paragraphs: &mut Paragraphs, colors: &EditMenuColors, menu: &MenuLayout<'_>, pose: Pose) -> Result<(Vec<ShapedText>, EditMenuDrawing), Error> {
    let mut lines = Vec::new();
    let mut titles = Vec::new();
    let mut widths = Vec::new();
    for row in &menu.rows {
        let room = (row.frame.width - SIDE * 2.).max(0.);
        let laid = desktop_rows::plain(paragraphs, row.title, face(colors.title(row)), room, 1)?;
        let measured = laid.measured(&mut widths, room)?;
        let (align, shift) = if menu.right_to_left { (Align::End, room - measured.size.width) } else { (Align::Start, 0.) };
        let y = row.frame.y + (row.frame.height - measured.size.height) / 2.;
        measured.place([row.frame.x + SIDE + shift, y], align, false, &mut lines)?;
        titles.push(laid.block);
    }
    let drawing = EditMenuDrawing::new(menu, colors, lines, pose);
    Ok((titles, drawing))
}

#[cfg(all(test, feature = "capture"))]
#[test]
fn the_host_edit_menu_uses_its_localized_rows_colors_and_anchor() {
    use loom_render::{Frame, edit_menu::MenuRow};
    let _guard = crate::desktop::media::tests::exclusive();
    crate::desktop::text::tests::install_bundled();
    let mut paragraphs = Paragraphs::default();
    let colors = EditMenuColors { text: 0x112233ff, disabled: 0x11223359, card: 0x33445580, separator: 0x445566ff, accent: 0x778899ff };
    let row = |title, y, selected| MenuRow {
        title, frame: Frame { x: 15., y, width: 150., height: 26. },
        enabled: selected, selected, opens_group: true,
    };
    let mut menu = MenuLayout {
        frame: Frame { x: 10., y: 10., width: 160., height: 71. },
        anchor: [170., 10.], right_to_left: true,
        rows: vec![row("בטל", 15., false), row("העתק", 50., true)],
    };
    let pose = Pose { scale: 0.5, opacity: 0.4, radius: 12., moves: true };
    let (_titles, drawing) = draw_rows(&mut paragraphs, &colors, &menu, pose).unwrap();
    let list = drawing.list();
    assert_eq!(list.quads.len(), 3);
    assert_eq!(list.quads[0].color, 0x334455ff);
    assert_eq!(list.quads[0].border_color, colors.separator);
    assert_eq!(list.quads[1].shape.frame.y, 45.5);
    assert_eq!(list.quads[2].shape.frame, menu.rows[1].frame);
    assert_eq!(list.quads[2].color, colors.accent);
    assert_eq!(list.shadows[0].shape, list.quads[0].shape);
    assert_eq!(colors.title(&menu.rows[0]), colors.disabled);
    assert_eq!(colors.title(&menu.rows[1]), 0xffffffff);
    assert_eq!(drawing.transform.apply(170., 10.), (170., 10.));
    assert_eq!(drawing.transform.apply(10., 10.), (90., 10.));
    assert_eq!(drawing.opacity, 0.4);
    assert_eq!(list.text.len(), 2);
    menu.right_to_left = false;
    let (_titles, left) = draw_rows(&mut paragraphs, &colors, &menu, pose).unwrap();
    assert_eq!(left.list().text[0].x, 25.);
    assert!(list.text[0].x > 65.);
}

#[cfg(all(test, feature = "capture"))]
#[test]
fn a_word_wider_than_the_widest_menu_is_cut_inside_it() {
    use loom_runtime::{controls::edit_menu::{EditCommand, OfferedCommand}, layout::box_model::Size};
    let _guard = crate::desktop::media::tests::exclusive();
    crate::desktop::text::tests::install_bundled();
    let mut paragraphs = Paragraphs::default();
    let mut capture = super::super::Capture::open(600., 300., 1.).unwrap();
    let colors = EditMenuColors { text: 0x112233ff, disabled: 0x11223359, card: 0x33445580, separator: 0x445566ff, accent: 0x778899ff };
    let mut display = 0;
    let mut drawn = |word: String| {
        let command = OfferedCommand { title: word, enabled: true, command: EditCommand::SelectAll };
        let offer = EditOffer { commands: [command].into_iter().collect(), correction: None };
        let menu = EditMenu::new(Point { x: 10., y: 10. }, offer, 10_000., Size { width: 600., height: 300. }, false);
        assert_eq!(menu.frame.width, WIDEST);
        let (_titles, drawing) = draw_rows(&mut paragraphs, &colors, &(&menu).into(), Pose { scale: 1., opacity: 1., radius: 12., moves: false }).unwrap();
        display += 1;
        capture.render(loom_render::list::Revision { session: 1, display, resources: 0 }, drawing.list()).unwrap().unwrap().into_raw()
    };
    let cut = drawn("W".repeat(40));
    assert_eq!(cut, drawn("W".repeat(400)));
    assert_ne!(cut, drawn("M".repeat(40)));
}
