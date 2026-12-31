use super::*;

#[test]
fn the_arc_from_x_reaches_every_axis_also_the_opposite_one() {
    for axis in [[0.0, 1.0, 0.0], [0.0, 0.0, -2.0], [-1.0, 0.0, 0.0], [1.0, 2.0, 3.0]] {
        let want = Vec3::from(axis).normalize();
        let got = Quat::from_rotation_arc(Vec3::X, want) * Vec3::X;
        assert!((got - want).length() < 1e-5, "{axis:?} {got:?}");
    }
}

#[test]
fn a_matrix_and_its_inverse_cancel() {
    let m = Mat4::from_scale_rotation_translation(
        Vec3::new(2.0, 0.5, 3.0),
        Quat::from_axis_angle(Vec3::new(1.0, 2.0, 3.0).normalize(), 1.2),
        Vec3::new(4.0, -5.0, 6.0),
    );
    let back = (m.inverse() * m).to_cols_array();
    let one = Mat4::IDENTITY.to_cols_array();
    assert!(back.iter().zip(one).all(|(a, b)| (a - b).abs() < 1e-5), "{back:?}");
}

#[test]
fn a_turn_survives_the_way_through_a_matrix() {
    for i in 0..200 {
        let t = i as f32 * 0.137;
        let axis = Vec3::new(t.sin(), (t * 1.7).cos(), (t * 0.3).sin()).normalize_or(Vec3::X);
        let q = Quat::from_axis_angle(axis, (t * 2.3) % 6.2);
        let back = Quat::from_mat3(Mat3::from_quat(q));
        assert!(q.dot(back).abs() > 0.999_99, "{q:?} {back:?}");
    }
}
