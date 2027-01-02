use super::{super::{media, stage, window}, Input, Page, running};
use loom_bridge::{InstanceId, inner_slots, with_presented_page};
use std::rc::Rc;

fn allows(page: &Page, element: Option<InstanceId>, subtree: bool) -> bool {
    with_presented_page(page.0.id, |page| {
        let at = element.map(|element| page.session.instances().iter().position(|item| item.identity == element));
        at != Some(None) && page.allows_picture(at.flatten(), subtree)
    }) == Some(true)
}

fn allows_place(outer: &Page, inner: &Page) -> bool {
    let holds = |name: &str| outer.held_in(name).is_some_and(|held| held.page == inner.0.id);
    let slot = inner_slots(outer.0.id).into_iter().find(|slot| holds(&slot.name));
    slot.is_some_and(|slot| allows(outer, Some(slot.media), false))
}

pub fn held_picture() -> Option<(u32, [f32; 4])> {
    let pages: Vec<_> = running()?.pointed().collect();
    let (depth, element) = pages.iter().enumerate().rev().find_map(|(depth, page)| {
        Some((depth, page.with(|page| page.held_identity()).flatten()?))
    })?;
    let page = &pages[depth];
    let is_allowed = allows(page, Some(element), true)
        && pages[..=depth].windows(2).all(|pair| allows_place(&pair[0], &pair[1]))
        && page.tree().iter().filter(|held| !Rc::ptr_eq(&held.0, &page.0)).all(|held| allows(held, None, true));
    if !is_allowed {
        return None;
    }
    let frame = page.ask(&[Input::Text("rect"), Input::Int(element.0 as i64)])?;
    let mut frame = super::input::Reader(&frame).frame()?;
    let [width, height] = [frame[2] as f32, frame[3] as f32];
    if let Some(stand) = page.0.hands.stand.get() {
        frame = stand.out(frame);
    }
    let image = media::loom_image_create();
    stage::loom_snapshot_begin();
    let scale = page.0.view.get().scale as f32;
    let is_drawn = window::loom_host_page_element_picture(page.0.id, element.0, width, height, scale, 0., 0., true);
    if !stage::loom_snapshot_end(image, 0., 0., width, height) || !is_drawn {
        media::loom_image_close(image);
        return None;
    }
    Some((image, frame.map(|side| side as f32)))
}
