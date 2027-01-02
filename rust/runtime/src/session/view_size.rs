use super::{Event, Input, Session};
use crate::layout::box_model::Size;
use crate::model::{SlotId, Value};
use crate::values::{Error, Result};

impl Session<'_> {
    pub(crate) fn state_named(&self, name: &str) -> Option<Value> {
        let document = &self.document;
        let index = document.slots.iter().position(|slot| document.constants.string(slot.name) == Some(name))?;
        self.state().get(index).copied()
    }

    pub(crate) fn keep_view_size(&mut self, size: Size) {
        self.published_size.get_or_insert(size);
    }

    pub fn view_size_updates(&self, size: Size) -> Result<[Option<(SlotId, i64)>; 2]> {
        let mut updates = [None; 2];
        if let Some(Value::Record(meta)) = self.document.meta {
            let mut slots = [None; 2];
            let values = self.values();
            let (keys, fields) = values.record(meta)?;
            for (&key, &field) in keys.iter().zip(fields) {
                let axis = match values.string(key)? {
                    "widthState" => 0,
                    "heightState" => 1,
                    _ => continue,
                };
                if let Value::String(name) = field {
                    let name = values.string(name)?;
                    slots[axis] = self.document.slots.iter().position(|s| self.document.constants.string(s.name) == Some(name));
                }
            }
            for ((update, slot), length) in updates.iter_mut().zip(slots).zip([size.width, size.height]) {
                let Some(index) = slot else { continue };
                if !length.is_finite() || length < 0. || length >= i64::MAX as f64 {
                    return Err(Error::InvalidReference);
                }
                *update = Some((SlotId(index as u32), length as i64));
            }
        }
        Ok(updates)
    }

    pub fn publish_view_size(&mut self, size: Size) -> Result<()> {
        if self.published_size == Some(size) {
            return Ok(());
        }
        for (slot, value) in self.view_size_updates(size)?.into_iter().flatten() {
            if self.state().get(slot.0 as usize) != Some(&Value::Int(value)) {
                self.step_measured(&[Event::Set(slot, Input::Int(value))])?;
            }
        }
        self.published_size = Some(size);
        Ok(())
    }
}
