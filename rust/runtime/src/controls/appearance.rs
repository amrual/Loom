use super::{
    batch::Target,
    hit::{HitEdge, HitNode},
    widgets::Kind,
};
use crate::values::{Error, Result};

fn owns_state(target: &Target) -> bool {
    target.control.kind == Kind::Button || target.control.tap
}

pub fn content_targets(
    nodes: &[HitNode],
    edges: &[HitEdge],
    targets: &mut [Target],
) -> Result<bool> {
    if nodes.len() != targets.len() {
        return Err(Error::InvalidReference);
    }
    let mut any = false;
    for (id, node) in nodes.iter().enumerate().rev() {
        if !targets[id].state_content {
            for edge in node.children.slice(edges).ok_or(Error::InvalidReference)? {
                let child = edge.child() as usize;
                if child <= id || child >= nodes.len() {
                    return Err(Error::InvalidReference);
                }
                if !nodes[child].hidden
                    && !owns_state(&targets[child])
                    && targets[child].state_content
                {
                    targets[id].state_content = true;
                    break;
                }
            }
        }
        any |= owns_state(&targets[id]) && targets[id].state_content;
    }
    for t in targets {
        t.state_content &= owns_state(t);
    }
    Ok(any)
}
