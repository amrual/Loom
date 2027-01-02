use crate::{EachOp, Expr, Instr, PropValue, Value};
use std::collections::HashMap;
use std::rc::Rc;

pub(super) enum Part<'a> {
    Value(&'a Value),
    List(Vec<usize>),
    Record(Vec<(&'a str, usize)>),
    Either(Vec<usize>),
    Unknown,
}

pub(super) struct Parts<'a> {
    nodes: Vec<Part<'a>>,
    pub(super) root: usize,
}

impl<'a> Parts<'a> {
    fn push(&mut self, part: Part<'a>) -> usize {
        let index = self.nodes.len();
        self.nodes.push(part);
        index
    }

    fn literal(&mut self, value: &'a Value) -> usize {
        let part = match value {
            Value::List(items) => Part::List(items.iter().map(|item| self.literal(item)).collect()),
            Value::Record(fields) => {
                Part::Record(fields.iter().map(|(key, v)| (key.as_ref(), self.literal(v))).collect())
            }
            _ => Part::Value(value),
        };
        self.push(part)
    }

    pub(super) fn get(&self, index: usize) -> &Part<'a> {
        &self.nodes[index]
    }

    pub(super) fn choices<'s>(&'s self, index: &'s usize) -> &'s [usize] {
        match self.get(*index) {
            Part::Either(options) => options,
            _ => std::slice::from_ref(index),
        }
    }

    fn either(&mut self, left: usize, right: usize) -> usize {
        let a = self.choices(&left);
        let b = self.choices(&right);
        if a.len() + b.len() > 16 {
            return 0;
        }
        let options = [a, b].concat();
        self.push(Part::Either(options))
    }

    pub(super) fn read(value: &'a PropValue, expressions: &'a [Expr]) -> Option<Self> {
        let mut parts = Self { nodes: vec![Part::Unknown], root: 0 };
        parts.root = match value {
            PropValue::Constant(value) => parts.literal(value),
            PropValue::Expr(index) => parts.evaluate(&expressions.get(*index as usize)?.code)?,
            _ => return None,
        };
        Some(parts)
    }

    fn evaluate(&mut self, code: &'a [Instr]) -> Option<usize> {
        let mut stack = Vec::new();
        let mut joins = HashMap::new();
        for index in 0..=code.len() {
            if let Some(other) = joins.remove(&index)
                && let Some(top) = stack.pop()
            {
                stack.push(self.either(other, top));
            }
            let Some(instruction) = code.get(index) else { break };
            let taken = match instruction {
                Instr::Push(value) => {
                    stack.push(self.literal(value));
                    continue;
                }
                Instr::Slot(_)
                | Instr::Local(_)
                | Instr::LocalField(..)
                | Instr::LocalIndex(..)
                | Instr::Lifted(..) => 0,
                Instr::Unary(_) | Instr::Field(_) => 1,
                Instr::Binary(_) | Instr::Index => 2,
                Instr::Call(_, n) | Instr::Host(_, n) | Instr::Apply(_, n) => usize::from(*n),
                Instr::Concat(n) => usize::from(*n),
                Instr::MakeList(n) => {
                    let items = stack.split_off(stack.len().checked_sub(usize::from(*n))?);
                    stack.push(self.push(Part::List(items)));
                    continue;
                }
                Instr::MakeRecord(keys) => {
                    let items = stack.split_off(stack.len().checked_sub(keys.len())?);
                    let fields = keys.iter().map(Rc::as_ref).zip(items).collect();
                    stack.push(self.push(Part::Record(fields)));
                    continue;
                }
                Instr::Jump(target) => {
                    let item = stack.pop()?;
                    joins.entry(*target as usize).and_modify(|v| *v = self.either(*v, item)).or_insert(item);
                    continue;
                }
                Instr::ShortCircuit(_, target) => {
                    stack.pop()?;
                    joins
                        .entry(*target as usize)
                        .and_modify(|v| {
                            if !self.choices(v).contains(&0) {
                                *v = self.either(*v, 0);
                            }
                        })
                        .or_insert(0);
                    continue;
                }
                Instr::JumpIfFalse(_) => {
                    stack.pop()?;
                    continue;
                }
                Instr::Each(op, ..) => {
                    if *op == EachOp::Reduce {
                        2
                    } else {
                        1
                    }
                }
                Instr::Frame(_) | Instr::Store(_) => return None,
            };
            stack.truncate(stack.len().checked_sub(taken)?);
            stack.push(0);
        }
        if stack.len() == 1 { stack.pop() } else { None }
    }
}
