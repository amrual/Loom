use super::{Point, actions::property, search::{Layout, Search, query}};
use crate::{
    identity::InstanceId,
    layout::{box_model::Size, page::{PageLayout, TextHost}, style::flag, tree::Kind},
    model::Value,
    session::Session,
    values::{Error, Result},
};
use std::collections::HashMap;

const PLACEHOLDER: u16 = 33;
pub const FONT_SIZE: f32 = 13.;
const MAGNIFIER: Size = Size { width: 20., height: 20. };
const CLEAR: Size = Size { width: 16., height: 16. };

struct Parts {
    hint: String,
    hint_size: Size,
    icon: Size,
    clear: Size,
    has_query: bool,
}

#[derive(Default)]
pub(crate) struct SearchInput {
    parts: HashMap<InstanceId, Parts>,
    pub held_cross: Option<InstanceId>,
    pub measured: Option<[u64; 4]>,
}

pub struct SearchState<'a> {
    pub search: Search,
    pub layout: Layout,
    pub hint: &'a str,
    pub enabled: bool,
}

impl PageLayout {
    fn drop_disabled_search_press(&mut self, session: &Session<'_>) {
        let Some(identity) = self.searches.held_cross else { return };
        let element = session.instances().iter().position(|node| node.identity == identity).and_then(|at| self.element(at));
        if element.is_none_or(|element| self.paints[element as usize].is_disabled) {
            self.searches.held_cross = None;
        }
    }

    pub(crate) fn measure_searches(&mut self, session: &Session<'_>, resources: u64, host: &mut impl TextHost) -> Result<()> {
        self.drop_disabled_search_press(session);
        if !self.native_loops || !session.document().facts().has_search_fields {
            return Ok(());
        }
        let measured = Some([resources, self.serial(), self.look, self.layout.tree.shape()]);
        if self.searches.measured == measured {
            return Ok(());
        }
        self.searches.parts.clear();
        let icon = host.icon_size("icon.searchField").unwrap_or(MAGNIFIER);
        let clear = host.icon_size("icon.searchClear").unwrap_or(CLEAR);
        for (at, node) in session.instances().iter().enumerate() {
            if Kind::from_code(node.kind) != Some(Kind::SearchField) {
                continue;
            }
            let props = node.properties.slice(session.properties()).ok_or(Error::InvalidReference)?;
            let hint = match property(props, PLACEHOLDER).map_or(Value::Null, |p| p.value) {
                Value::String(id) => session.values().string(id)?.to_owned(),
                _ => String::new(),
            };
            let Some(hint_size) = host.line_size(&hint, FONT_SIZE, 400., None) else { continue };
            let has_query = !query(&self.content(session, at as u32)?.0).is_empty();
            self.searches.parts.insert(node.identity, Parts { hint, hint_size, icon, clear, has_query });
        }
        self.searches.measured = measured;
        Ok(())
    }

    pub(crate) fn search_clear_size(&self, identity: InstanceId) -> Size {
        self.searches.parts.get(&identity).map_or(CLEAR, |parts| parts.clear)
    }

    pub fn search_state(&self, instance: u32) -> Option<SearchState<'_>> {
        let e = self.element(instance as usize)?;
        let identity = self.identity(e);
        let parts = self.searches.parts.get(&identity)?;
        let (node, style) = (self.layout.tree.n(e), self.layout.tree.style(e));
        let (focused, active) = self.search_focus(instance, identity);
        let text = active.map_or(parts.has_query, |active| !query(active.edit.text()).is_empty());
        let bare = style.has(flag::BARE_SEARCH);
        let search = Search { focused, text, loading: self.search_is_loading(e), bare, ..Search::default() };
        let point = |size: Size| Point { x: size.width, y: size.height };
        let layout = Layout {
            size: Point { x: node.frame.width, y: node.frame.height },
            placeholder_size: Point { x: parts.hint_size.width.ceil() + 4., y: parts.hint_size.height.ceil() },
            image_size: point(parts.icon),
            clear_size: point(parts.clear),
            left: search.shows_text(),
            bare_insets: bare.then_some((style.padding.leading, style.padding.trailing)),
            ..Layout::default()
        };
        Some(SearchState { search, layout, hint: &parts.hint, enabled: !self.paints[e as usize].is_disabled })
    }
}
