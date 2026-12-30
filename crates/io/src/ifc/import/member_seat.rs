// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! `DDC_Member` states plan coordinates in the storey of our export. Another program may have
//! moved or turned the site, the storey or the member since: the row follows its body.
use super::{add, mul, product_mesh, snap, Entity, Frame, MemberExact, PMember, Rd, Why, V3};

/// Moves the stated row `m` of the product `e` to where the file places it in plan.
/// Err: only the body tells the axis (a tilted product, or a body that lies elsewhere).
pub(super) fn seat(rd: &mut Rd, e: &Entity, m: &mut PMember) -> Result<(), Why> {
    let fr = rd.product_frame(e)?;
    if fr.z[2] < 1.0 - 1e-9 {
        return Err("tilted placement: the member is read from its body");
    }
    if fr.o[0].hypot(fr.o[1]) < 1e-9 && fr.x[1].abs() < 1e-12 && fr.x[0] > 0.0 {
        return Ok(());
    }
    if let Ok((body, _)) = product_mesh(rd, e) {
        let (mut lo, mut hi) = ([f64::MAX; 2], [f64::MIN; 2]);
        for p in &body.p {
            for k in 0..2 {
                lo[k] = lo[k].min(p[k]);
                hi[k] = hi[k].max(p[k]);
            }
        }
        if !follows(&fr, m.a, m.b, lo, hi)? {
            return Ok(());
        }
    }
    turn(&fr, m);
    Ok(())
}

/// Whether the body, `lo`..`hi` in plan, belongs to the axis `a`→`b` carried by `fr`. A program
/// that gives every element its own origin leaves the body where the row already states it.
fn follows(fr: &Frame, a: V3, b: V3, lo: [f64; 2], hi: [f64; 2]) -> Result<bool, Why> {
    let mid = mul(add(a, b), 0.5);
    let far = |p: V3| (p[0] - (lo[0] + hi[0]) / 2.0).hypot(p[1] - (lo[1] + hi[1]) / 2.0);
    let (moved, stated) = (far(fr.apply(mid)), far(mid));
    if moved.min(stated) > (hi[0] - lo[0]).hypot(hi[1] - lo[1]) / 2.0 + 1e-3 {
        return Err("the body lies away from the stated axis: the member is read from its body");
    }
    Ok(moved < stated)
}

fn turn(fr: &Frame, m: &mut PMember) {
    let at = |x: f64, y: f64| {
        let p = fr.apply([x, y, 0.0]);
        (snap(p[0]), snap(p[1]))
    };
    let d = [m.b[0] - m.a[0], m.b[1] - m.a[1], m.b[2] - m.a[2]];
    // the section of a vertical axis is turned from +x, of any other from the axis itself
    let upright = d[0].hypot(d[1]) < 1e-9 * d[2].abs();
    let yaw = if upright { fr.x[1].atan2(fr.x[0]) * d[2].signum() } else { 0.0 };
    for p in [&mut m.a, &mut m.b] {
        (p[0], p[1]) = at(p[0], p[1]);
    }
    let rotation = if yaw == 0.0 { m.rotation } else { snap(m.rotation + yaw) };
    m.rotation = rotation;
    match &mut m.exact {
        Some(MemberExact::Column(s, _)) => {
            s.at = at(s.at.0, s.at.1);
            s.top_at = s.top_at.map(|t| at(t.0, t.1));
            s.rotation = rotation;
        }
        Some(MemberExact::Beam(s)) => {
            for p in [&mut s.a, &mut s.b] {
                (p.0, p.1) = at(p.0, p.1);
            }
            s.rotation = rotation;
        }
        Some(MemberExact::Brace(s)) => {
            for p in [&mut s.a, &mut s.b] {
                (p.0, p.1) = at(p.0, p.1);
            }
            s.rotation = rotation;
        }
        None => {}
    }
}

#[cfg(test)]
mod tests {
    use super::{follows, turn, Frame, PMember};
    use ddc_model::MemberShape;

    const A: [f64; 3] = [5.0, 3.0, 0.0];
    const B: [f64; 3] = [5.0, 3.0, 8.0];

    /// Turned by 90 degrees, then moved to `o`.
    fn quarter(o: [f64; 3]) -> Frame {
        Frame::from_axes(o, None, Some([0.0, 1.0, 0.0])).unwrap()
    }

    #[test]
    fn a_body_tells_a_moved_member_from_one_with_its_own_origin() {
        let body = |x: f64, y: f64| ([x - 0.2, y - 0.2], [x + 0.2, y + 0.2]);
        let seen = |fr: &Frame, (lo, hi)| follows(fr, A, B, lo, hi);
        let fr = quarter(A);
        assert_eq!(seen(&fr, body(2.0, 8.0)), Ok(true));
        assert_eq!(seen(&fr, body(5.0, 3.0)), Ok(false));
        // its own origin on a site moved far away: neither place is the body's
        assert!(seen(&quarter([1000.0, 2000.0, 0.0]), body(1000.0, 2000.0)).is_err());
    }

    #[test]
    fn a_section_turns_with_the_site_on_an_axis_up_or_down() {
        for (a, b, want) in [(A, B, 1.0), (B, A, -1.0), (A, [9.0, 3.0, 0.0], 0.0)] {
            let mut m = PMember {
                column: false,
                level: 0,
                shape: MemberShape::Rect { b: 0.2, h: 0.4 },
                type_name: String::new(),
                material: String::new(),
                a,
                b,
                rotation: 0.0,
                exact: None,
            };
            turn(&quarter([0.0; 3]), &mut m);
            assert!((m.rotation - want * std::f64::consts::FRAC_PI_2).abs() < 1e-8, "{a:?} {b:?}: {}", m.rotation);
            assert_eq!([m.a[0], m.a[1]], [-3.0, 5.0]);
        }
    }
}
