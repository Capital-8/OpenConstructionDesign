// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Which element of a wall or room is which after a revision: by the places of all of its kind
//! there taken together, not by their running numbers.

pub(super) type P2 = (f64, f64);

/// From here on an element stands in another place, m.
pub(super) const FAR: f64 = 1.0;
/// The part of a distance that lets an element keep its number where two places are as good.
const TIE: f64 = 1e-6;

/// The elements of one kind in one wall or room and the places the new plan has for them.
#[derive(Default)]
pub(super) struct Group {
    pub rows: Vec<P2>,
    pub slots: Vec<P2>,
    /// The place with the number of the element.
    pub own: Vec<Option<usize>>,
    /// The direction of the wall whose order is kept.
    pub along: Option<P2>,
    /// How the wall or room itself may have moved, the likeliest first.
    pub shifts: Vec<P2>,
}

impl Group {
    /// Row, slot and how far apart they are beside the move of the wall or room. Those within
    /// [`FAR`] pair first, so one that goes does not push the rest along; what is left pairs too.
    pub fn pairs(&self) -> Vec<(usize, usize, f64)> {
        let mut best: Option<(f64, P2, Vec<(usize, usize)>)> = None;
        let (rows, slots): (Vec<usize>, Vec<usize>) = ((0..self.rows.len()).collect(), (0..self.slots.len()).collect());
        for &shift in self.shifts.iter().chain(self.shifts.is_empty().then_some(&(0.0, 0.0))) {
            let near = self.solve(&rows, &slots, shift, FAR);
            let apart: f64 = near.iter().map(|&(i, j)| self.apart(i, j, shift)).sum();
            let total = apart + FAR * (rows.len() - near.len()) as f64;
            if best.as_ref().is_none_or(|b| total < b.0 - 1e-3) {
                best = Some((total, shift, near));
            }
        }
        let Some((_, shift, mut out)) = best else { return vec![] };
        let rows: Vec<usize> = rows.into_iter().filter(|i| out.iter().all(|p| p.0 != *i)).collect();
        let slots: Vec<usize> = slots.into_iter().filter(|j| out.iter().all(|p| p.1 != *j)).collect();
        out.extend(self.solve(&rows, &slots, shift, 1e6));
        out.into_iter().map(|(i, j)| (i, j, self.apart(i, j, shift))).collect()
    }

    fn apart(&self, i: usize, j: usize, shift: P2) -> f64 {
        let (a, b) = (self.rows[i], self.slots[j]);
        (b.0 - a.0 - shift.0).hypot(b.1 - a.1 - shift.1)
    }

    /// The pairs closer than `limit` with the smallest sum, where a row left alone costs `limit`.
    fn solve(&self, rows: &[usize], slots: &[usize], shift: P2, limit: f64) -> Vec<(usize, usize)> {
        let cost = |i: usize, j: usize| {
            self.apart(i, j, shift) + if self.own[i] == Some(j) { 0.0 } else { TIE }
        };
        let Some(u) = self.along else {
            let c: Vec<Vec<f64>> =
                rows.iter().map(|&i| slots.iter().map(|&j| cost(i, j).min(limit)).collect()).collect();
            let found = cheapest(&c).into_iter().filter(|&(i, j)| c[i][j] < limit);
            return found.map(|(i, j)| (rows[i], slots[j])).collect();
        };
        let (mut rows, mut slots) = (rows.to_vec(), slots.to_vec());
        let on = |p: P2| p.0 * u.0 + p.1 * u.1;
        rows.sort_by(|&a, &b| on(self.rows[a]).total_cmp(&on(self.rows[b])));
        slots.sort_by(|&a, &b| on(self.slots[a]).total_cmp(&on(self.slots[b])));
        let c: Vec<Vec<f64>> = rows.iter().map(|&i| slots.iter().map(|&j| cost(i, j)).collect()).collect();
        in_order(&c, slots.len(), limit).into_iter().map(|(i, j)| (rows[i], slots[j])).collect()
    }
}

/// The cheapest pairs that never cross; a row left alone costs `limit`.
#[allow(clippy::needless_range_loop)]
fn in_order(c: &[Vec<f64>], m: usize, limit: f64) -> Vec<(usize, usize)> {
    let n = c.len();
    let mut t = vec![vec![0.0; m + 1]; n + 1];
    for i in 1..=n {
        t[i][0] = i as f64 * limit;
        for j in 1..=m {
            let alone = (t[i - 1][j] + limit).min(t[i][j - 1]);
            let pair = if c[i - 1][j - 1] < limit { t[i - 1][j - 1] + c[i - 1][j - 1] } else { f64::INFINITY };
            t[i][j] = alone.min(pair);
        }
    }
    let (mut i, mut j, mut out) = (n, m, vec![]);
    while i > 0 && j > 0 {
        if t[i][j] == t[i][j - 1] {
            j -= 1;
        } else if t[i][j] == t[i - 1][j] + limit {
            i -= 1;
        } else {
            (i, j) = (i - 1, j - 1);
            out.push((i, j));
        }
    }
    out
}

/// The pairs of the shorter side with the smallest sum, by augmenting paths.
#[allow(clippy::needless_range_loop)]
fn cheapest(c: &[Vec<f64>]) -> Vec<(usize, usize)> {
    let (n, m) = (c.len(), c.first().map_or(0, Vec::len));
    if n > m {
        let turned: Vec<Vec<f64>> = (0..m).map(|j| c.iter().map(|r| r[j]).collect()).collect();
        return cheapest(&turned).into_iter().map(|(j, i)| (i, j)).collect();
    }
    // row 0 and column 0 stand for none
    let (mut u, mut v, mut of, mut way) = (vec![0.0; n + 1], vec![0.0; m + 1], vec![0; m + 1], vec![0; m + 1]);
    for i in 1..=n {
        of[0] = i;
        let (mut at, mut least, mut used) = (0, vec![f64::INFINITY; m + 1], vec![false; m + 1]);
        while of[at] != 0 {
            used[at] = true;
            let (row, mut step, mut next) = (of[at], f64::INFINITY, 0);
            for j in (1..=m).filter(|&j| !used[j]) {
                let cur = c[row - 1][j - 1] - u[row] - v[j];
                if cur < least[j] {
                    (least[j], way[j]) = (cur, at);
                }
                if least[j] < step {
                    (step, next) = (least[j], j);
                }
            }
            for j in 0..=m {
                if used[j] {
                    u[of[j]] += step;
                    v[j] -= step;
                } else {
                    least[j] -= step;
                }
            }
            at = next;
        }
        while at != 0 {
            of[at] = of[way[at]];
            at = way[at];
        }
    }
    (1..=m).filter(|&j| of[j] != 0).map(|j| (of[j] - 1, j - 1)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn group(rows: &[f64], slots: &[f64], along: bool, shifts: &[f64]) -> Vec<Option<usize>> {
        let on = |v: &[f64]| v.iter().map(|x| (*x, 0.0)).collect::<Vec<P2>>();
        let g = Group {
            rows: on(rows),
            slots: on(slots),
            own: (0..rows.len()).map(|i| (i < slots.len()).then_some(i)).collect(),
            along: along.then_some((1.0, 0.0)),
            shifts: on(shifts),
        };
        let mut out = vec![None; rows.len()];
        for (i, j, _) in g.pairs() {
            assert!(out[i].replace(j).is_none());
        }
        out
    }

    #[test]
    fn each_element_keeps_its_place_when_one_of_them_goes_or_comes() {
        for along in [true, false] {
            assert_eq!(group(&[1.0, 3.0, 5.0, 7.0], &[1.0, 5.0, 7.0], along, &[]), [Some(0), None, Some(1), Some(2)]);
            assert_eq!(group(&[1.0, 5.0], &[1.0, 3.0, 5.0], along, &[]), [Some(0), Some(2)]);
            // one goes and another comes at the far end: the rest do not move up
            assert_eq!(group(&[1.0, 3.0, 5.0, 7.0], &[1.0, 5.0, 7.0, 9.0], along, &[]), [Some(0), Some(3), Some(1), Some(2)]);
        }
    }

    #[test]
    fn a_wall_that_moved_takes_its_elements_along() {
        let (was, is) = ([0.7, 3.31, 5.81, 7.85], [1.42, 7.25, 9.29]);
        assert_eq!(group(&was, &is, true, &[1.44, 0.0]), [Some(0), None, Some(1), Some(2)]);
        assert_eq!(group(&was, &is, true, &[0.0, 1.44]), [Some(0), None, Some(1), Some(2)]);
    }

    #[test]
    fn the_sum_of_all_distances_counts_and_equal_places_keep_the_number() {
        // the nearest pair first would leave 0.0 with 0.9
        assert_eq!(group(&[0.0, 0.6], &[0.5, 0.9], false, &[]), [Some(0), Some(1)]);
        assert_eq!(group(&[2.0, 2.0, 2.0], &[2.0, 2.0, 2.0], false, &[]), [Some(0), Some(1), Some(2)]);
        assert_eq!(group(&[0.0, 4.0, 8.0], &[20.0, 24.0, 28.0], true, &[]), [Some(0), Some(1), Some(2)]);
        assert!(group(&[], &[1.0], false, &[]).is_empty());
        assert_eq!(group(&[1.0], &[], true, &[]), [None]);
    }
}
