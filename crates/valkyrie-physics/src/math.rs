//! The little rotation arithmetic physics needs. Only +, -, *, / and square roots, which give
//! the same bits everywhere.

pub type Quat = [f32; 4];

pub fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

/// `v` scaled to length 1, or `or` when it has no length.
pub fn unit(v: [f32; 3], or: [f32; 3]) -> [f32; 3] {
    let length = dot(v, v).sqrt();
    if length > 1e-6 && length.is_finite() { v.map(|x| x / length) } else { or }
}

pub fn conjugate(q: Quat) -> Quat {
    [-q[0], -q[1], -q[2], q[3]]
}

/// First `b`, then `a`.
pub fn multiply(a: Quat, b: Quat) -> Quat {
    let [ax, ay, az, aw] = a;
    let [bx, by, bz, bw] = b;
    [
        aw * bx + ax * bw + ay * bz - az * by,
        aw * by - ax * bz + ay * bw + az * bx,
        aw * bz + ax * by - ay * bx + az * bw,
        aw * bw - ax * bx - ay * by - az * bz,
    ]
}

pub fn rotate(q: Quat, v: [f32; 3]) -> [f32; 3] {
    let u = [q[0], q[1], q[2]];
    let t = cross(u, v).map(|x| 2.0 * x);
    let s = cross(u, t);
    std::array::from_fn(|i| v[i] + q[3] * t[i] + s[i])
}

/// The shortest turn that takes the x axis to `axis`.
pub fn from_x_to(axis: [f32; 3]) -> Quat {
    let to = unit(axis, [1.0, 0.0, 0.0]);
    if to[0] < -0.999_999 {
        return [0.0, 1.0, 0.0, 0.0];
    }
    let [_, y, z] = cross([1.0, 0.0, 0.0], to);
    let q = [0.0, y, z, 1.0 + to[0]];
    let length = (q[1] * q[1] + q[2] * q[2] + q[3] * q[3]).sqrt();
    q.map(|x| x / length)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn x_turns_to_the_axis() {
        for axis in [[0.0, 1.0, 0.0], [0.0, 0.0, -2.0], [-1.0, 0.0, 0.0], [1.0, 2.0, 3.0]] {
            let got = rotate(from_x_to(axis), [1.0, 0.0, 0.0]);
            let want = unit(axis, [1.0, 0.0, 0.0]);
            assert!(got.iter().zip(want).all(|(a, b)| (a - b).abs() < 1e-5), "{axis:?} {got:?}");
        }
    }
}
