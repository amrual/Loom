pub fn spring(mass: f64, stiffness: f64, damping: f64, velocity: f64, at: f64) -> f64 {
    let ok = mass > 0.0 && stiffness > 0.0;
    if !ok {
        return 1.0;
    }
    let omega = (stiffness / mass).sqrt();
    let zeta = damping / (2.0 * (stiffness * mass).sqrt());
    1.0 - remaining(omega, zeta, velocity, at)
}

pub fn remaining(omega: f64, damping: f64, velocity: f64, time: f64) -> f64 {
    let ok = damping < 1.0;
    if !ok {
        return (-omega * time).exp() * (1.0 + (omega - velocity) * time);
    }
    let turn = omega * (1.0 - damping * damping).sqrt();
    (-damping * omega * time).exp()
        * ((turn * time).cos() + (damping * omega - velocity) / turn * (turn * time).sin())
}
