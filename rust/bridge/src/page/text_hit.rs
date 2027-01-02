use super::{Measurements, TextPress, TextSpot, host, input::*, interaction::scalar};
use loom_runtime::{
    controls::{
        batch::{Input as Control, TimedInput},
        hover,
        text_actions::{TextActionHit, TextActionValue, first_hit},
    },
    identity::InstanceId,
    model::Frame,
    session::{Input, Session},
};

pub(super) fn payload(value: Input<'_>) -> Option<TextActionValue> {
    use TextActionValue as V;
    Some(match value {
        Input::Null => V::Null,
        Input::Bool(v) => V::Bool(v),
        Input::Int(v) => V::Int(v),
        Input::Double(v) => V::Double(v),
        Input::Text(v) => V::String(v.to_owned()),
        Input::List(v) => V::List(v.iter().copied().map(payload).collect::<Option<_>>()?),
        Input::Record(v) => V::Record(
            v.iter()
                .map(|&(k, v)| Some((k.to_owned(), payload(v)?)))
                .collect::<Option<_>>()?,
        ),
        Input::Rows(_) => return None,
    })
}

#[derive(Default)]
pub(super) struct TextHit {
    pub instance: u32,
    pub selectable: bool,
    pub press: Option<TextPress>,
    pub header: Option<(String, Frame)>,
}

impl TextHit {
    pub fn action(&self) -> Option<&TextActionHit> {
        match &self.press {
            Some(TextPress::Action(action)) => Some(action),
            _ => None,
        }
    }

    pub fn cursor(&self) -> Option<&str> {
        hover::over_text(
            self.press == Some(TextPress::Hidden),
            || self.action().map(|a| a.cursor.as_str()),
            || matches!(self.press, Some(TextPress::Link(_))),
            false,
            || self.selectable,
        )
    }
}

struct NativeAction<'a> {
    area: bool,
    id: &'a str,
    data: Input<'a>,
    cursor: &'a str,
    frames: &'a [Input<'a>],
}

fn action_frame(values: &[Input<'_>]) -> Option<Frame> {
    let &[x, y, width, height] = values else { return None };
    let frame = Frame { x: scalar(x)?, y: scalar(y)?, width: scalar(width)?, height: scalar(height)? };
    (frame.width >= 0. && frame.height >= 0.).then_some(frame)
}

fn action_at(target: InstanceId, area: Frame, point: [f64; 2], value: Input<'_>) -> Option<Option<TextActionHit>> {
    let (index, id, data, cursor, mut frame) = match value {
        Input::Null => return Some(None),
        Input::List(&[index, Input::Text(id), data, Input::Text(cursor), ref rect @ ..]) => {
            (integer(index)?, id, data, cursor, action_frame(rect)?)
        }
        Input::List(&[x, y, Input::List(items)]) => {
            let origin = [scalar(x)?, scalar(y)?];
            let point = [point[0] - area.x - origin[0], point[1] - area.y - origin[1]];
            let actions = items.iter().map(|&item| {
                let &[Input::Bool(area), Input::Text(id), data, Input::Text(cursor), Input::List(frames)] = list(item)? else {
                    return None;
                };
                Some(NativeAction { area, id, data, cursor, frames })
            }).collect::<Option<Vec<_>>>()?;
            let hit = first_hit(&actions, |action| action.area, |_, action| {
                action.frames.iter().find_map(|&rect| {
                    let frame = action_frame(list(rect)?)?;
                    (point[0] >= frame.x && point[0] < frame.x + frame.width
                        && point[1] >= frame.y && point[1] < frame.y + frame.height).then_some(frame)
                })
            });
            let Some((index, mut frame)) = hit else { return Some(None) };
            frame.x += origin[0];
            frame.y += origin[1];
            let action = &actions[index];
            (index, action.id, action.data, action.cursor, frame)
        }
        _ => return None,
    };
    frame.x += area.x;
    frame.y += area.y;
    Some(Some(TextActionHit::new(target, index, id)
        .with_payload(payload(data)?)
        .with_cursor(cursor)
        .with_frame(frame)))
}

#[test]
fn native_action_frames_prefer_areas_and_return_the_hit_line_in_page_coordinates() {
    use Input::{Bool, Int, List, Text};
    let first = [Int(0), Int(0), Int(10), Int(8)];
    let second = [Int(0), Int(10), Int(10), Int(8)];
    let copy = [Int(4), Int(10), Int(6), Int(8)];
    let ranges = [List(&first), List(&second)];
    let areas = [List(&copy)];
    let actions = [
        List(&[Bool(false), Text("open"), Int(42), Text("link"), List(&ranges)]),
        List(&[Bool(true), Text("copy"), Text("code"), Text("crosshair"), List(&areas)]),
    ];
    let reply = [Int(3), Int(5), List(&actions)];
    let area = Frame { x: 100., y: 200., width: 80., height: 40. };
    let hit = |x, y| action_at(InstanceId(7), area, [x, y], List(&reply)).unwrap();
    let selected = hit(107., 215.).unwrap();
    assert_eq!((selected.index, selected.id.as_str(), selected.cursor.as_str()), (1, "copy", "crosshair"));
    assert_eq!(selected.payload, TextActionValue::String("code".into()));
    assert_eq!(selected.frame, Frame { x: 107., y: 215., width: 6., height: 8. });
    let wrapped = hit(106., 216.).unwrap();
    assert_eq!((wrapped.index, wrapped.frame.y, wrapped.frame.height), (0, 215., 8.));
    assert!(hit(113., 216.).is_none());
    assert!(hit(107., 223.).is_none());
}

impl Measurements {
    pub(super) fn text_hit(&mut self, spot: &TextSpot, session: &Session<'_>) -> Option<TextHit> {
        let item = session.instances().get(spot.instance as usize)?;
        let selectable = item
            .properties
            .slice(session.properties())?
            .iter()
            .rev()
            .find(|p| p.key == 56 && p.action.is_none())
            .is_some_and(|p| session.values().truth(p.value).unwrap_or(false));
        let mut hit = TextHit {
            instance: spot.instance,
            selectable,
            press: None,
            header: None,
        };
        if let Some(press) = self.own_press(spot, session) {
            hit.selectable &= press != Some(TextPress::Hidden);
            hit.press = press;
            return Some(hit);
        }
        let host = self.hosted.as_mut()?;
        let area = spot.inner;
        host.reset_scratch();
        for v in [
            spot.point.x - area.x,
            spot.point.y - area.y,
            area.width,
            area.height,
        ] {
            host.scratch.extend_from_slice(&v.to_le_bytes());
        }
        host::append_text_hit(session, spot.instance, spot.indents_from_right, &mut host.scratch)?;
        let _ = host
            .asker
            .ask_with(host::TEXT_HIT, &mut host.scratch, |reply| {
                packet(reply, |value| {
                    let &[Input::Bool(hidden), link, action] = list(value)? else {
                        return None;
                    };
                    hit.press = if hidden && spot.uncovered <= 0. {
                        hit.selectable = false;
                        Some(TextPress::Hidden)
                    } else if let Some(action) = action_at(item.identity, area, [spot.point.x, spot.point.y], action)? {
                        Some(TextPress::Action(Box::new(action)))
                    } else if let Input::List(&[Input::Text(target), Input::Text(title), Input::List(rect)]) = link {
                        let mut frame = action_frame(rect)?;
                        frame.x += area.x;
                        frame.y += area.y;
                        hit.header = Some((title.to_owned(), frame));
                        Some(TextPress::Link(target.to_owned()))
                    } else {
                        text(link).map(|target| TextPress::Link(target.to_owned()))
                    };
                    Some(())
                })
            });
        Some(hit)
    }
}

impl super::LivePage {
    pub(super) fn hosted_press(&mut self, events: &[TimedInput<'_>]) -> Option<TextHit> {
        if self.metrics.hosted.as_ref()?.own_spots(false).is_some() {
            return None;
        }
        let holds_text = self.page.holding_text();
        let (point, is_press) = events.iter().find_map(|input| match input.event {
            Control::ClickPress { point, .. } => Some((point, true)),
            Control::Release { point, cancelled: false, .. } if holds_text => Some((point, false)),
            _ => None,
        })?;
        self.pointer_target(point, is_press, false)?.1
    }

    pub(super) fn pointer_target(
        &mut self,
        point: loom_runtime::controls::Point,
        press: bool,
        platform_ripples: bool,
    ) -> Option<(loom_runtime::controls::page::PointerRoute, Option<TextHit>)> {
        let platform_controls = !self
            .metrics
            .hosted
            .as_ref()
            .is_some_and(|host| host.raw_inputs);
        let mut hit = None;
        let route = self
            .page
            .pointer_route_with_platform(
                point,
                press,
                platform_controls,
                platform_ripples,
                |spot, session| {
                    hit = self.metrics.text_hit(spot, session);
                    hit.as_ref()
                        .is_some_and(|h| h.press.is_some() || h.selectable)
                },
            )
            .ok()?;
        if let Some(h) = &mut hit
            && let Some(action) = h.action()
            && self.page.text_action_handler(action.target).ok()?.is_none()
        {
            h.press = None;
        }
        Some((route, hit))
    }
}
