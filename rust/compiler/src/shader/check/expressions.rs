use super::*;

fn swizzle(name: &str, size: u8) -> Option<Vec<u8>> {
    if !(1..=4).contains(&name.len()) {
        return None;
    }
    [b"xyzw", b"rgba"].into_iter().find_map(|set| {
        name.bytes().map(|b| set[..size as usize].iter().position(|&c| c == b).map(|i| i as u8)).collect()
    })
}

fn scalar(v: Typed, s: Scalar) -> E {
    if v.t.scalar == s {
        return v.e;
    }
    if v.literal {
        match (&v.e, s) {
            (E::Int(i), Scalar::Float) => return E::Float(*i as f32),
            (E::Uint(i), Scalar::Float) => return E::Float(*i as f32),
            (E::Int(i), Scalar::Uint) if *i >= 0 => return E::Uint(*i as u32),
            (E::Uint(i), Scalar::Int) if *i <= i32::MAX as u32 => return E::Int(*i as i32),
            _ => {}
        }
    }
    E::Convert(s, Box::new(v.e))
}

fn coerce(v: Typed, t: Type, loc: Location) -> Result<E> {
    if v.t == t {
        return Ok(v.e);
    }
    let old = v.t;
    let mismatch = || loc.error(format!("expected {t}, got {old}"));
    if old.scalar == Scalar::Bool || t.scalar == Scalar::Bool || old.is_array() || t.is_array() {
        return Err(mismatch());
    }
    if old.is_scalar() {
        let x = scalar(v, t.scalar);
        if t.is_scalar() {
            return Ok(x);
        }
        if t.is_vector() {
            return Ok(E::Construct(t, vec![x]));
        }
    } else if old.is_vector() && t.is_vector() && old.size == t.size {
        return Ok(E::Convert(t.scalar, Box::new(v.e)));
    }
    Err(mismatch())
}

fn reshape(v: Typed, s: Scalar) -> Typed {
    if v.t.scalar == s {
        return v;
    }
    let t = Type { scalar: s, ..v.t };
    if v.t.is_scalar() {
        let literal = v.literal;
        Typed { e: scalar(v, s), t, literal }
    } else {
        Typed::new(E::Convert(s, Box::new(v.e)), t)
    }
}

fn unified(values: &[&Typed]) -> Scalar {
    if values.iter().any(|v| v.t.scalar == Scalar::Float) {
        return Scalar::Float;
    }
    let all = values.iter().all(|v| v.literal);
    let mut pool = values.iter().filter(|v| all || !v.literal);
    if pool.clone().any(|v| v.t.scalar == Scalar::Uint) {
        return Scalar::Uint;
    }
    pool.next().map_or(Scalar::Float, |v| v.t.scalar)
}

fn common_type(a: &Typed, b: &Typed) -> Type {
    if a.t == b.t {
        return a.t;
    }
    let numeric = |t: Type| (t.is_scalar() || t.is_vector()) && t.scalar != Scalar::Bool;
    if !numeric(a.t) || !numeric(b.t) {
        return a.t;
    }
    let size = if a.t.is_scalar() { b.t.size } else { a.t.size };
    Type::vector(unified(&[a, b]), size)
}

fn fold(op: Binary, x: &E, y: &E) -> Option<E> {
    use Binary::*;
    match (x, y) {
        (E::Float(a), E::Float(b)) => {
            let r = match op {
                Add => a + b,
                Subtract => a - b,
                Multiply => a * b,
                Divide => a / b,
                _ => return None,
            };
            r.is_finite().then_some(E::Float(r))
        }
        (E::Int(a), E::Int(b)) => match op {
            Add => a.checked_add(*b),
            Subtract => a.checked_sub(*b),
            Multiply => a.checked_mul(*b),
            _ => None,
        }
        .map(E::Int),
        _ => None,
    }
}

fn fixed(v: &E) -> bool {
    matches!(v, E::Local(_) | E::Global(_) | E::Input(_) | E::Float(_) | E::Uint(_) | E::Int(_) | E::Bool(_))
}

fn op(code: Binary, a: E, b: E) -> E {
    E::Binary(code, Box::new(a), Box::new(b))
}
fn select(c: E, y: E, n: E) -> E {
    E::Select(Box::new(c), Box::new(y), Box::new(n))
}

fn constant(n: &str) -> Option<f32> {
    let pi = std::f32::consts::PI.next_down();
    Some(match n {
        "M_PI_F" | "M_PI_H" => pi,
        "M_PI_2_F" | "M_PI_2_H" => pi / 2.,
        "M_PI_4_F" | "M_PI_4_H" => pi / 4.,
        "M_1_PI_F" | "M_1_PI_H" => 1. / pi,
        "FLT_MAX" => f32::MAX,
        "HALF_MAX" => 65504.,
        _ => return None,
    })
}

impl<'t, 'a> Checker<'t, 'a> {
    pub(super) fn convert(&mut self, id: Id, t: Type) -> Result<E> {
        coerce(self.expr(id)?, t, self.at(id))
    }

    fn parts(&mut self, value: Typed, size: u8, at: Location) -> Result<Vec<E>> {
        let whole = if fixed(&value.e) {
            value.e
        } else {
            let slot = self.allocate(value.t, at)?;
            self.held.push(S::Assign(slot, vec![], value.e));
            E::Local(slot)
        };
        Ok((0..size)
            .map(|i| if value.t.is_scalar() { whole.clone() } else { E::Swizzle(Box::new(whole.clone()), vec![i]) })
            .collect())
    }

    fn inferred(&self, e: E, loc: Location, message: impl FnOnce() -> String) -> Result<Typed> {
        let ty = self.program.type_of(&e, self.program.functions.len() - 1).map_err(|_| loc.error(message()))?;
        Ok(Typed::new(e, ty))
    }

    fn each(
        &mut self,
        code: Binary,
        a: Typed,
        b: Typed,
        message: impl FnOnce() -> String,
        loc: Location,
    ) -> Result<Typed> {
        let size = a.t.size.max(b.t.size);
        if [a.t, b.t].iter().any(|t| !t.is_scalar() && (!t.is_vector() || t.size != size)) {
            return Err(loc.error(message()));
        }
        let x = self.parts(a, size, loc)?;
        let y = self.parts(b, size, loc)?;
        let ty = Type::vector(Scalar::Bool, size);
        Ok(Typed::new(E::Construct(ty, x.into_iter().zip(y).map(|(x, y)| op(code, x, y)).collect()), ty))
    }

    fn binary(&mut self, symbol: &str, a: Typed, b: Typed, loc: Location) -> Result<Typed> {
        use Binary::*;
        let code = Binary::ALL
            .iter()
            .copied()
            .find(|k| k.name() == symbol)
            .ok_or_else(|| loc.error(format!("unknown operator {symbol}")))?;
        let (at, bt) = (a.t, b.t);
        let message = || format!("{symbol} does not apply to {at} and {bt}");
        if matches!(code, And | Or) {
            if at.scalar != Scalar::Bool || bt.scalar != Scalar::Bool || at.is_array() || bt.is_array() {
                return Err(loc.error(format!("{symbol} takes bools; compare numbers with == or != first")));
            }
            if at.is_scalar() && bt.is_scalar() {
                return Ok(Typed::new(op(code, a.e, b.e), Type::BOOL));
            }
            return self.each(code, a, b, message, loc);
        }
        if code == Remainder && (at.scalar == Scalar::Float || bt.scalar == Scalar::Float) {
            return Err(loc.error("% takes integers; use fmod(x, y) or mod(x, y) for floats"));
        }
        if (at.scalar == Scalar::Bool || bt.scalar == Scalar::Bool)
            && (!matches!(code, Equal | NotEqual) || at.scalar != bt.scalar)
        {
            return Err(loc.error(message()));
        }
        let s = if at.scalar == Scalar::Bool { Scalar::Bool } else { unified(&[&a, &b]) };
        let literal = a.literal && b.literal;
        let (mut x, mut y) = (reshape(a, s), reshape(b, s));
        if matches!(code, Less | LessEqual | Greater | GreaterEqual | Equal | NotEqual)
            && (at.is_vector() || bt.is_vector())
        {
            return self.each(code, x, y, message, loc);
        }
        if matches!(s, Scalar::Int | Scalar::Uint)
            && at.is_vector() != bt.is_vector()
            && !at.is_array()
            && !bt.is_array()
        {
            if at.is_scalar() {
                x.e = E::Construct(y.t, vec![x.e]);
            } else if bt.is_scalar() {
                y.e = E::Construct(x.t, vec![y.e]);
            }
        }
        let value = self.inferred(op(code, x.e, y.e), loc, message)?;
        if literal
            && value.t.is_scalar()
            && let E::Binary(_, x, y) = &value.e
            && let Some(e) = fold(code, x, y)
        {
            return Ok(Typed::literal(e, value.t));
        }
        Ok(value)
    }

    pub(super) fn assign(&mut self, target: Id, symbol: &str, rhs: Option<Id>) -> Result<S> {
        let mut path = Vec::new();
        let mut step_locs = Vec::new();
        let mut node = target;
        let slot = loop {
            let loc = self.at(node);
            let invalid = || loc.error("only variables and their components can be assigned");
            match self.tree.expressions[node].kind {
                Expr::Member(base, name) => {
                    let held = self.held.len();
                    let locals = self.function().locals.len();
                    let t = self.expr(base)?.t;
                    self.held.truncate(held);
                    self.function().locals.truncate(locals);
                    if !t.is_vector() {
                        return Err(invalid());
                    }
                    let c = swizzle(name, t.size).ok_or_else(invalid)?;
                    if c.iter().enumerate().any(|(i, v)| c[..i].contains(v)) {
                        return Err(loc.error("an assigned swizzle names each component once"));
                    }
                    if !path.is_empty() {
                        return Err(loc.error("assign one swizzle at a time"));
                    }
                    path.push(PathStep::Swizzle(c));
                    step_locs.push(loc);
                    node = base;
                }
                Expr::Index(base, i) => {
                    let index = self.index(i)?;
                    path.push(PathStep::Index(index));
                    step_locs.push(loc);
                    node = base;
                }
                Expr::Name(n) => match self.lookup(n) {
                    Some(Binding::Local(slot, _, false, _)) => break slot,
                    Some(Binding::Local(slot, _, true, _)) => {
                        return Err(loc.error(if self.loop_slots.contains(&slot) {
                            "the counter of a for loop is read-only".into()
                        } else {
                            format!("{n} is a constant")
                        }));
                    }
                    Some(_) => return Err(loc.error(format!("{n} can't be assigned"))),
                    None => return Err(loc.error(format!("unknown name {n}"))),
                },
                _ => return Err(invalid()),
            }
        };
        path.reverse();
        step_locs.reverse();
        let compound = symbol != "=";
        let mut ty = self.function().locals[slot];
        let mut current = E::Local(slot);
        for (step, step_loc) in path.iter().zip(step_locs) {
            match step {
                PathStep::Index(i) => {
                    if ty.is_scalar() {
                        return Err(step_loc.error(format!("{ty} can't be indexed")));
                    }
                    ty = ty.element();
                    if compound {
                        self.reserve_copy(i, 1, step_loc)?;
                        current = E::Index(Box::new(current), Box::new(i.clone()));
                    }
                }
                PathStep::Swizzle(c) => {
                    ty = Type::vector(ty.scalar, c.len() as u8);
                    if compound {
                        current = E::Swizzle(Box::new(current), c.clone());
                    }
                }
            }
        }
        let mut result = if let Some(id) = rhs { self.expr(id)? } else { Typed::literal(E::Int(1), Type::INT) };
        let loc = self.at(rhs.unwrap_or(target));
        if compound {
            result = self.binary(symbol.trim_end_matches('='), Typed::new(current, ty), result, loc)?;
        }
        Ok(S::Assign(slot, path, coerce(result, ty, loc)?))
    }

    fn index(&mut self, id: Id) -> Result<E> {
        let x = self.expr(id)?;
        if !x.t.is_integer() || !x.t.is_scalar() {
            return Err(self.at(id).error("an index is an int"));
        }
        Ok(x.e)
    }

    fn resource(&self, id: Id) -> Option<Handle> {
        if let Expr::Name(n) = self.tree.expressions[id].kind
            && let Some(Binding::Handle(h)) = self.lookup(n)
        {
            Some(h)
        } else {
            None
        }
    }

    fn unary(&mut self, symbol: &str, v: Typed, loc: Location) -> Result<Typed> {
        let t = v.t;
        let e = match symbol {
            "-" => {
                if t.scalar == Scalar::Bool || t.is_array() {
                    return Err(loc.error("- takes a number"));
                }
                if t.scalar == Scalar::Uint {
                    return Err(loc.error("- does not apply to uint"));
                }
                match v.e {
                    E::Float(n) => return Ok(Typed::literal(E::Float(-n), Type::FLOAT)),
                    E::Int(n) if n != i32::MIN => return Ok(Typed::literal(E::Int(-n), Type::INT)),
                    e => E::Unary(Unary::Negate, Box::new(e)),
                }
            }
            "!" => {
                if t.scalar != Scalar::Bool || t.is_array() {
                    return Err(loc.error("! takes a bool"));
                }
                if t.is_scalar() {
                    E::Unary(Unary::Not, Box::new(v.e))
                } else {
                    E::Construct(
                        t,
                        self.parts(v, t.size, loc)?.into_iter().map(|x| E::Unary(Unary::Not, Box::new(x))).collect(),
                    )
                }
            }
            _ => {
                if !t.is_integer() {
                    return Err(loc.error("~ takes an integer"));
                }
                E::Unary(Unary::BitNot, Box::new(v.e))
            }
        };
        Ok(Typed::new(e, t))
    }
    pub(super) fn expr(&mut self, id: Id) -> Result<Typed> {
        if self.depth >= limits::DEPTH * 2 {
            return Err(self.at(id).error("shader code is nested too deeply"));
        }
        self.work += 1;
        if self.work > limits::NODES {
            return Err(self.at(id).error("shader program is too large"));
        }
        self.depth += 1;
        let value = self.expression(id);
        self.depth -= 1;
        value
    }
    fn expression(&mut self, id: Id) -> Result<Typed> {
        let node = &self.tree.expressions[id];
        let loc = node.loc;
        Ok(match &node.kind {
            Expr::Int(v, unsigned) => {
                if *unsigned || *v > i32::MAX as u32 {
                    Typed::literal(E::Uint(*v), Type::UINT)
                } else {
                    Typed::literal(E::Int(*v as i32), Type::INT)
                }
            }
            Expr::Float(v) => Typed::literal(E::Float(*v as f32), Type::FLOAT),
            Expr::Name(n) => {
                if matches!(*n, "true" | "false") {
                    return Ok(Typed::new(E::Bool(*n == "true"), Type::BOOL));
                }
                if let Some(x) = constant(n) {
                    return Ok(Typed::literal(E::Float(x), Type::FLOAT));
                }
                match self.lookup(n) {
                    Some(Binding::Local(i, t, ..)) => Typed::new(E::Local(i), t),
                    Some(Binding::Global(i, t, ..)) => Typed::new(E::Global(i), t),
                    Some(Binding::Handle(_)) => {
                        return Err(loc.error(format!("{n} is not a value; read one of its fields, such as u.time")));
                    }
                    None if matches!(*n, "position" | "color") => {
                        return Err(loc.error(format!("{n} is a parameter of the entry; pass it to helper functions")));
                    }
                    None => return Err(loc.error(format!("unknown name {n}"))),
                }
            }
            Expr::Member(base, name) => {
                if let Some(handle) = self.resource(*base) {
                    return self.field(handle, name, loc);
                }
                let b = self.expr(*base)?;
                let c = swizzle(name, b.t.size).filter(|_| b.t.is_vector()).ok_or_else(|| {
                    loc.error(if b.t.is_scalar() {
                        format!("a {} has no components", b.t)
                    } else {
                        format!("{} has no member {name}", b.t)
                    })
                })?;
                let t = Type::vector(b.t.scalar, c.len() as u8);
                Typed::new(E::Swizzle(Box::new(b.e), c), t)
            }
            Expr::Index(base, i) => {
                let index = self.index(*i)?;
                if let Expr::Member(h, "args") = self.tree.expressions[*base].kind
                    && self.resource(h) == Some(Handle::Uniforms)
                {
                    return Ok(Typed::new(E::Argument(Box::new(index)), Type::FLOAT4));
                }
                let b = self.expr(*base)?;
                if b.t.is_scalar() {
                    return Err(loc.error(format!("{} can't be indexed", b.t)));
                }
                Typed::new(E::Index(Box::new(b.e), Box::new(index)), b.t.element())
            }
            Expr::Method(base, name, args) => {
                if let Some(handle) = self.resource(*base) {
                    return self.sample(handle, name, args, loc);
                }
                if let Expr::Name(n) = self.tree.expressions[*base].kind
                    && self.lookup(n).is_none()
                {
                    return Err(self.at(*base).error(format!("unknown name {n}")));
                }
                return Err(loc.error("only inputs and layer have methods"));
            }
            Expr::Call(name, args) => return self.call(name, args, loc),
            Expr::Unary(op, a) => {
                let v = self.expr(*a)?;
                return self.unary(op, v, loc);
            }
            Expr::Binary(op, a, b) => {
                let x = self.expr(*a)?;
                let y = self.expr(*b)?;
                return self.binary(op, x, y, loc);
            }
            Expr::Ternary(c, a, b) => {
                let cond = self.condition(*c)?;
                let (x, y) = (self.expr(*a)?, self.expr(*b)?);
                let t = common_type(&x, &y);
                Typed::new(select(cond, coerce(x, t, self.at(*a))?, coerce(y, t, self.at(*b))?), t)
            }
            Expr::List(_) => return Err(loc.error("a { … } list initialises an array or a variable")),
        })
    }
    fn field(&self, h: Handle, name: &str, loc: Location) -> Result<Typed> {
        use Input::*;
        let input = match (h, name) {
            (Handle::Uniforms, "size") => Size,
            (Handle::Uniforms, "time") => Time,
            (Handle::Uniforms, "scale") => Scale,
            (Handle::Uniforms, "targetSize") => TargetSize,
            (Handle::Uniforms, "camera") => Camera,
            (Handle::Uniforms, "light") => Light,
            (Handle::Uniforms, "viewport") => Viewport,
            (Handle::Instance, "uv") => InstanceUv,
            (Handle::Instance, "cellUV") => InstanceCellUv,
            (Handle::Instance, "opacity") => InstanceOpacity,
            (Handle::Instance, "cell") => InstanceCell,
            (Handle::Instance, "index") => InstanceIndex,
            (Handle::Instance, "args") => InstanceArgs,
            (Handle::Instance, "cellRect") => InstanceCellRect,
            (Handle::Instance, "cellBox") => InstanceCellBox,
            (Handle::Surface, "world") => SurfaceWorld,
            (Handle::Surface, "normal") => SurfaceNormal,
            (Handle::Surface, "color") => SurfaceColor,
            (Handle::Surface, "view") => SurfaceView,
            (Handle::Surface, "screen") => SurfaceScreen,
            (Handle::Surface, "local") => SurfaceLocal,
            (Handle::Surface, "localNormal") => SurfaceLocalNormal,
            (Handle::Surface, "localView") => SurfaceLocalView,
            (Handle::Surface, "model") => SurfaceModel,
            (Handle::Uniforms, "args") => return Err(loc.error("read an argument as u.args[i]")),
            _ => return Err(self.unavailable(name, loc)),
        };
        if !input.available(self.program.kind) {
            return Err(self.unavailable(name, loc));
        }
        Ok(Typed::new(E::Input(input), input.ty()))
    }

    fn unavailable(&self, name: &str, loc: Location) -> super::super::Error {
        loc.error(format!("{name} is not available in a {} shader", self.program.kind.name()))
    }

    fn sample(&mut self, h: Handle, name: &str, args: &[Id], loc: Location) -> Result<Typed> {
        let texture = match (h, name) {
            (Handle::Inputs, "sample0") => Image::Input0,
            (Handle::Inputs, "sample1") => Image::Input1,
            (Handle::Inputs, "source") => Image::Source,
            (Handle::Layer, "sample") => Image::Layer,
            _ => {
                return Err(loc.error(format!(
                    "unknown method {name}; inputs has sample0, sample1 and source, layer has sample"
                )));
            }
        };
        if !texture.available(self.program.kind) {
            return Err(self.unavailable(name, loc));
        }
        let level = matches!(texture, Image::Input0 | Image::Input1);
        if !(args.len() == 1 || level && args.len() == 2) {
            return Err(
                loc.error(format!("{name} takes a position{}", if level { " and an optional level" } else { "" }))
            );
        }
        let uv = self.convert(args[0], Type::FLOAT2)?;
        let lod = if args.len() == 2 { Some(Box::new(self.convert(args[1], Type::FLOAT)?)) } else { None };
        Ok(Typed::new(E::Sample(texture, Box::new(uv), lod), Type::FLOAT4))
    }

    fn call(&mut self, name: &str, args: &[Id], loc: Location) -> Result<Typed> {
        if let Some(t) = type_name(name) {
            return self.construct(t, args, loc);
        }
        let arity = |n: usize| {
            if args.len() == n {
                Ok(())
            } else {
                Err(loc.error(format!("{name} takes {n} argument{}", if n == 1 { "" } else { "s" })))
            }
        };
        match name {
            "loom_color" => {
                let [id] = args else {
                    return Err(loc.error("loom_color takes one colour"));
                };
                let c = self.convert(*id, Type::FLOAT4)?;
                self.reserve_copy(&c, 2, loc)?;
                let a = E::Swizzle(Box::new(c.clone()), vec![3]);
                let rgb = E::Swizzle(Box::new(c), vec![0, 1, 2]);
                return Ok(Typed::new(
                    E::Construct(Type::FLOAT4, vec![op(Binary::Multiply, rgb, a.clone()), a]),
                    Type::FLOAT4,
                ));
            }
            "loom_arg" => {
                if args.len() != 3 || self.resource(args[0]) != Some(Handle::Uniforms) {
                    return Err(loc.error("loom_arg takes u, an argument index and a fallback"));
                }
                let index = self.expr(args[1])?;
                if !index.t.is_integer() || !index.t.is_scalar() {
                    return Err(self.at(args[1]).error("an argument index is an int"));
                }
                let fallback = self.convert(args[2], Type::FLOAT)?;
                self.reserve_copy(&index.e, 1, loc)?;
                let x = E::Swizzle(Box::new(E::Argument(Box::new(index.e))), vec![0]);
                return Ok(Typed::new(select(op(Binary::NotEqual, x.clone(), E::Float(0.)), x, fallback), Type::FLOAT));
            }
            "select" => {
                let [no, yes, test] = *args else {
                    return Err(loc.error("select takes the value when false, the value when true and a bool"));
                };
                let (a, b, c) = (self.expr(no)?, self.expr(yes)?, self.expr(test)?);
                let t = common_type(&a, &b);
                if !c.t.is_vector() {
                    if c.t != Type::BOOL {
                        return Err(self.at(test).error(format!("a condition is a bool; got {}", c.t)));
                    }
                    return Ok(Typed::new(select(c.e, coerce(b, t, self.at(yes))?, coerce(a, t, self.at(no))?), t));
                }
                if c.t.scalar != Scalar::Bool || !t.is_vector() || t.size != c.t.size {
                    return Err(self.at(test).error(format!("select takes a bool, or a bool{} for {t}", t.size)));
                }
                let test = self.parts(c, t.size, self.at(test))?;
                let yes = self.parts(Typed::new(coerce(b, t, self.at(yes))?, t), t.size, self.at(yes))?;
                let no = self.parts(Typed::new(coerce(a, t, self.at(no))?, t), t.size, self.at(no))?;
                let parts = test.into_iter().zip(yes).zip(no).map(|((c, y), n)| select(c, y, n)).collect();
                return Ok(Typed::new(E::Construct(t, parts), t));
            }
            "any" | "all" => {
                let [id] = args else {
                    return Err(loc.error(format!("{name} takes one bool vector")));
                };
                let v = self.expr(*id)?;
                if v.t.scalar != Scalar::Bool || v.t.is_array() {
                    return Err(self.at(*id).error(format!("{name} takes a bool vector; got {}", v.t)));
                }
                let size = v.t.size;
                let code = if name == "any" { Binary::Or } else { Binary::And };
                let parts = self.parts(v, size, self.at(*id))?;
                let value = parts
                    .into_iter()
                    .reduce(|a, b| op(code, a, b))
                    .ok_or_else(|| loc.error(format!("{name} takes one bool vector")))?;
                return Ok(Typed::new(value, Type::BOOL));
            }
            _ => {}
        }
        if let Some(k) = intrinsic(name) {
            arity(k.arity())?;
            let values = args.iter().map(|&a| self.expr(a)).collect::<Result<Vec<_>>>()?;
            let integer = matches!(k, Intrinsic::Abs | Intrinsic::Min | Intrinsic::Max | Intrinsic::Clamp)
                && values.iter().all(|v| matches!(v.t.scalar, Scalar::Int | Scalar::Uint));
            let scalar = if integer { unified(&values.iter().collect::<Vec<_>>()) } else { Scalar::Float };
            let original: Vec<_> = values.iter().map(|v| v.t).collect();
            let mut shaped: Vec<_> = values.into_iter().map(|v| reshape(v, scalar)).collect();
            let wide =
                shaped.iter().map(|v| v.t).reduce(|x, y| if x.size >= y.size { x } else { y }).unwrap_or(Type::FLOAT);
            if wide.is_vector()
                && matches!(
                    k,
                    Intrinsic::Min
                        | Intrinsic::Max
                        | Intrinsic::Clamp
                        | Intrinsic::Mix
                        | Intrinsic::Step
                        | Intrinsic::Smoothstep
                        | Intrinsic::Pow
                        | Intrinsic::Atan2
                        | Intrinsic::Fmod
                        | Intrinsic::Mod
                        | Intrinsic::Fma
                )
            {
                for v in &mut shaped {
                    if v.t.is_scalar() {
                        let e = std::mem::replace(&mut v.e, E::Int(0));
                        v.e = E::Construct(wide, vec![e]);
                    }
                }
            }
            let call = E::Intrinsic(k, shaped.into_iter().map(|v| v.e).collect());
            return self.inferred(call, loc, || {
                format!("{name} does not take {}", original.iter().map(Type::to_string).collect::<Vec<_>>().join(", "))
            });
        }
        let Some(sig) = self.signatures.get(name) else {
            if name == "discard_fragment" {
                return Err(loc.error("discard_fragment is not part of Loom shaders; return a transparent colour"));
            }
            return Err(loc.error(format!("unknown function {name}")));
        };
        arity(sig.params.len())?;
        let (index, returns, params) = (sig.index, sig.returns, sig.params.clone());
        let mut values = Vec::new();
        for (param, &arg) in params.into_iter().zip(args) {
            match param {
                Param::Value(t) => values.push(self.convert(arg, t)?),
                Param::Handle(h) if self.resource(arg) != Some(h) => {
                    return Err(self
                        .at(arg)
                        .error("this argument passes a Loom value through (u, inputs, layer, instance or surface)"));
                }
                _ => {}
            }
        }
        Ok(Typed::new(E::Call(index, values), returns))
    }
    fn construct(&mut self, t: Type, args: &[Id], loc: Location) -> Result<Typed> {
        if args.is_empty() {
            return Ok(Typed::new(zero(t), t));
        }
        let values = args.iter().map(|&id| self.expr(id)).collect::<Result<Vec<_>>>()?;
        if values.len() == 1 {
            let source = values[0].t;
            if source == t {
                return values.into_iter().next().ok_or_else(|| loc.error("expected a value"));
            }
            if source.is_scalar() && (source.scalar != Scalar::Bool || t.scalar == Scalar::Bool) {
                if t.scalar == Scalar::Bool && source.scalar != Scalar::Bool {
                    return Err(loc.error("bool values come from comparisons"));
                }
                let v = values.into_iter().next().ok_or_else(|| loc.error("expected a value"))?;
                let literal = t.is_scalar() && v.literal;
                let s = scalar(v, t.scalar);
                if t.is_matrix() {
                    let diagonal = self.parts(Typed::new(s, Type::FLOAT), t.columns, loc)?;
                    let mut numbers = vec![E::Float(0.); t.components()];
                    for (column, number) in diagonal.into_iter().enumerate() {
                        numbers[column * (t.size as usize + 1)] = number;
                    }
                    return Ok(Typed::new(E::Construct(t, numbers), t));
                }
                return Ok(Typed { e: if t.is_scalar() { s } else { E::Construct(t, vec![s]) }, t, literal });
            }
            if source.is_vector()
                && t.is_vector()
                && source.size == t.size
                && source.scalar != Scalar::Bool
                && t.scalar != Scalar::Bool
            {
                let v = values.into_iter().next().ok_or_else(|| loc.error("expected a value"))?;
                return Ok(Typed::new(E::Convert(t.scalar, Box::new(v.e)), t));
            }
        }
        if t.is_scalar() {
            return Err(loc.error(format!("{t} takes one value")));
        }
        let mut parts = Vec::new();
        for (v, &id) in values.into_iter().zip(args) {
            if !(v.t.is_vector() || v.t.is_scalar()) || (v.t.scalar == Scalar::Bool) != (t.scalar == Scalar::Bool) {
                return Err(self.at(id).error(format!("{t} does not take {}", v.t)));
            }
            if v.t.is_scalar() {
                parts.push(scalar(v, t.scalar));
            } else if v.t.scalar == t.scalar {
                parts.push(v.e);
            } else {
                parts.push(E::Convert(t.scalar, Box::new(v.e)));
            }
        }
        self.inferred(E::Construct(t, parts), loc, || {
            if t.is_matrix() {
                format!("{t} needs {} columns or {} numbers", t.columns, t.components())
            } else {
                format!("{t} needs {} components in all", t.size)
            }
        })
    }

    fn reserve_copy(&mut self, e: &E, copies: usize, loc: Location) -> Result<()> {
        let mut pending = vec![e];
        while let Some(v) = pending.pop() {
            self.work += copies;
            if self.work > limits::NODES {
                return Err(loc.error("shader program is too large"));
            }
            match v {
                E::Unary(_, v) | E::Argument(v) | E::Convert(_, v) | E::Swizzle(v, _) => pending.push(v),
                E::Binary(_, a, b) | E::Index(a, b) => {
                    pending.push(a);
                    pending.push(b);
                }
                E::Select(c, y, n) => {
                    pending.push(c);
                    pending.push(y);
                    pending.push(n);
                }
                E::Construct(_, args) | E::Intrinsic(_, args) | E::Call(_, args) => pending.extend(args),
                E::Sample(_, uv, lod) => {
                    pending.push(uv);
                    if let Some(lod) = lod {
                        pending.push(lod);
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }
}
