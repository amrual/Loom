use super::{
    frame::Writer,
    host::{Asker, LOCALE_FIELDS},
    input::{list, packet},
    library::input,
};
use loom_runtime::{
    environment::{SystemFacts, SystemHost},
    session::Input,
    values::{Error, Result},
};

pub(super) struct Standing<'a>(pub(super) Asker, pub(super) &'a SystemFacts);

impl SystemHost for Standing<'_> {
    fn facts(&self) -> Option<&SystemFacts> {
        Some(self.1)
    }

    fn ask(&self, question: u8, arguments: &[Input<'_>], read: &mut dyn FnMut(&[Input<'_>])) -> Result<()> {
        let mut request = Writer(vec![question]);
        request
            .count(arguments.len())
            .and_then(|()| arguments.iter().try_for_each(|&value| input(&mut request, value)))
            .ok_or(Error::Limit("formatter query"))?;
        self.0.ask_with(LOCALE_FIELDS, &mut request.0, |reply| packet(reply, |value| Some(read(list(value)?))))
            .ok_or(Error::InvalidReference)
    }
}

#[cfg(test)]
pub(super) fn asked<R>(request: u64, read: impl FnOnce(u8, &[Input<'_>]) -> R) -> Option<R> {
    let bytes = super::host::with_fast_request(request, <[u8]>::to_vec)?;
    packet(&[b"LPI1\x06", &bytes[1..]].concat(), |arguments| Some(read(bytes[0], list(arguments)?)))
}
