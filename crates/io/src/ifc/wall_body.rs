// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! The measure of a closed body: the export states it for a leaning wall under a roof, and the import
//! knows by it whether the body in the file is still the exported one.

/// Volume, centroid, least and greatest corner of the box.
pub(super) type Measure = [f64; 10];

/// The measure of closed `triangles` in the frame they are given in; None for a body without volume.
pub(super) fn measure(triangles: impl Iterator<Item = [[f64; 3]; 3]>) -> Option<Measure> {
    let (mut six, mut first) = (0.0, [0.0; 3]);
    let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    for [p, q, r] in triangles {
        let v = p[0] * (q[1] * r[2] - q[2] * r[1]) + p[1] * (q[2] * r[0] - q[0] * r[2]) + p[2] * (q[0] * r[1] - q[1] * r[0]);
        six += v;
        for k in 0..3 {
            first[k] += v * (p[k] + q[k] + r[k]) / 4.0;
            lo[k] = lo[k].min(p[k]).min(q[k]).min(r[k]);
            hi[k] = hi[k].max(p[k]).max(q[k]).max(r[k]);
        }
    }
    if !(six.is_finite() && six.abs() > 1e-9) {
        return None;
    }
    let mid = first.map(|m| m / six);
    Some([six.abs() / 6.0, mid[0], mid[1], mid[2], lo[0], lo[1], lo[2], hi[0], hi[1], hi[2]])
}

/// The same body: points within `tol`, the volume within a share of it.
pub(super) fn same(a: &Measure, b: &Measure, tol: f64) -> bool {
    (a[0] - b[0]).abs() <= 1e-3 * a[0].max(b[0]) && a.iter().zip(b).skip(1).all(|(x, y)| (x - y).abs() <= tol)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tetra(by: f64, turned: bool) -> Vec<[[f64; 3]; 3]> {
        let p = [[by, 0.0, 0.0], [by + 1.0, 0.0, 0.0], [by, 2.0, 0.0], [by, 0.0, 3.0]];
        let faces = [[0, 2, 1], [0, 1, 3], [1, 2, 3], [0, 3, 2]];
        faces.iter().map(|f| if turned { [p[f[0]], p[f[2]], p[f[1]]] } else { [p[f[0]], p[f[1]], p[f[2]]] }).collect()
    }

    #[test]
    fn a_body_is_measured_whatever_way_its_faces_turn() {
        let want = [1.0, 5.25, 0.5, 0.75, 5.0, 0.0, 0.0, 6.0, 2.0, 3.0];
        for turned in [false, true] {
            let m = measure(tetra(5.0, turned).into_iter()).unwrap();
            assert!(m.iter().zip(want).all(|(a, b)| (a - b).abs() < 1e-9), "{m:?}");
            assert!(same(&m, &want, 1e-6));
            assert!(!same(&m, &measure(tetra(5.01, false).into_iter()).unwrap(), 2e-3));
        }
        assert_eq!(measure(std::iter::empty()), None);
    }
}
