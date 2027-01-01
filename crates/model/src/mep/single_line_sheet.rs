// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! The single-line diagram on a sheet: a legend view that holds no lines of its own but draws
//! the board as it is now, so it follows every change of its circuits.

use rusqlite::OptionalExtension;

use super::circuit::spread;
use crate::{Error, Model};

/// `meta` key: the board a legend view draws.
pub(crate) const SLD_KEY: &str = "sld_legend:";

/// One mark of the diagram, sheet mm from the view's top-left corner, y up.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum SldMark {
    Line(Vec<(f64, f64)>),
    Text((f64, f64), String),
}

/// Row pitch, height of the first row, x of the bus, of the breaker and of the words, mm.
const ROW: f64 = 10.0;
const FIRST: f64 = 18.0;
const BUS: f64 = 4.0;
const SWITCH: f64 = 12.0;
const WORDS: f64 = 32.0;
const WIDTH: f64 = 130.0;

impl Model {
    /// The board a legend view draws, if it is a single-line diagram.
    pub fn sld_panel(&self, legend: i64) -> Result<Option<i64>, Error> {
        Ok(self
            .db
            .prepare_cached("SELECT CAST(value AS INTEGER) FROM meta WHERE key=?1")?
            .query_row([format!("{SLD_KEY}{legend}")], |r| r.get(0))
            .optional()?)
    }

    /// Puts the diagram of `panel` on `sheet` at `pos` (top-left, sheet mm); the board keeps one
    /// view however many sheets show it. One undo step; returns the view.
    pub fn place_single_line(&mut self, panel: i64, sheet: i64, pos: (f64, f64), title: &str) -> Result<i64, Error> {
        let Some(board) = self.distribution_boards()?.into_iter().find(|b| b.0 == panel) else {
            return Err(Error::Invalid("mep.err.sld_no_board".into()));
        };
        let mut found = None;
        for l in self.legends()? {
            if self.sld_panel(l.id)? == Some(panel) {
                found = Some(l.id);
                break;
            }
        }
        if let Some(l) = found {
            if self.legend_places(sheet)?.iter().any(|p| p.legend == l) {
                return Err(Error::Invalid("mep.err.sld_placed".into()));
            }
        }
        let taken: Vec<String> = self.legends()?.into_iter().map(|l| l.name).collect();
        let base = format!("{title}: {} #{panel}", board.1);
        let mut name = base.clone();
        for k in 2.. {
            if !taken.contains(&name) {
                break;
            }
            name = format!("{base} ({k})");
        }
        self.compound("elec_sld_place", |m| {
            let legend = match found {
                Some(l) => l,
                None => {
                    let l = m.add_legend(&name, 100.0)?;
                    m.set_meta_number("elec_sld", format!("{SLD_KEY}{l}"), Some(panel))?;
                    l
                }
            };
            m.place_legend(sheet, legend, pos)?;
            Ok(legend)
        })
    }

    /// The diagram as marks and its size (width, height), mm. A board that is gone draws nothing.
    pub(crate) fn sld_marks(&self, panel: i64) -> Result<(Vec<SldMark>, (f64, f64)), Error> {
        let boards = self.distribution_boards()?;
        let named = |id: i64| boards.iter().find(|b| b.0 == id).map(|b| format!("{} #{id}", b.1));
        let Some(name) = named(panel) else {
            return Ok((vec![], (WIDTH, FIRST)));
        };
        let s = self.panel_schedule(panel)?;
        let phases = spread(&s.rows).1;
        let taken: u32 = s.rows.iter().map(|r| r.poles).sum();
        let mut head = format!(
            "{name}   \u{3a3} {:.0} W   L1 {:.1} A   L2 {:.1} A   L3 {:.1} A",
            s.load, s.phases[0], s.phases[1], s.phases[2]
        );
        if let Some(p) = self.board_places(panel)? {
            head.push_str(&format!("   {taken}/{p}"));
        }
        let fed = self.boards_above(panel)?;
        if let Some((up, way)) = fed {
            head.push_str(&format!("   \u{2190} {} QF{way}", named(up).unwrap_or_default()));
        }
        let mut out = vec![SldMark::Text((0.0, -7.0), head)];
        let last = FIRST + ROW * s.rows.len().saturating_sub(1) as f64;
        if !s.rows.is_empty() {
            out.push(SldMark::Line(vec![(BUS, -FIRST + 5.0), (BUS, -last)]));
        }
        for (i, r) in s.rows.iter().enumerate() {
            let y = -(FIRST + ROW * i as f64);
            // line, the open contact of the breaker, its cross, line
            let end = SWITCH + 6.0;
            out.push(SldMark::Line(vec![(BUS, y), (SWITCH, y)]));
            out.push(SldMark::Line(vec![(SWITCH, y), (end - 0.5, y + 3.0)]));
            out.push(SldMark::Line(vec![(end - 1.0, y - 1.0), (end + 1.0, y + 1.0)]));
            out.push(SldMark::Line(vec![(end - 1.0, y + 1.0), (end + 1.0, y - 1.0)]));
            out.push(SldMark::Line(vec![(end, y), (WORDS - 2.0, y)]));
            let phase = match phases.iter().find(|p| p.0 == r.id) {
                Some(p) => format!("L{}", p.1 + 1),
                None => "L1-L3".into(),
            };
            let upper = format!("QF{}   {:.0} A {}P   {:.1} mm2   {phase}", r.number, r.breaker, r.poles, r.cable);
            let mut lower = format!("{}   {:.0} W   ({})", r.name, r.load, r.devices);
            if r.rules.iter().any(|f| !f.ok) {
                lower.push_str("   (!)");
            }
            out.push(SldMark::Text((WORDS, y + 3.5), upper));
            out.push(SldMark::Text((WORDS, y - 0.8), lower));
        }
        Ok((out, (WIDTH, last + 6.0)))
    }
}

#[cfg(test)]
mod tests {
    use super::super::autoroute_tests::office;
    use super::super::{CircuitDevice, CircuitKind, CircuitSpec};
    use super::*;
    use crate::views::ViewPrim;
    use crate::{AnnoShape, SheetDef};

    fn words(m: &Model, legend: i64) -> String {
        m.legend_view(legend)
            .unwrap()
            .prims
            .iter()
            .filter_map(|p| match p {
                ViewPrim::Anno { item } => match &item.shape {
                    AnnoShape::Text(t) => Some(t.text.clone()),
                    _ => None,
                },
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn the_diagram_on_a_sheet_follows_its_circuits() {
        let (mut m, _l, panel, sockets) = office();
        let device = CircuitDevice { comp: sockets[0], connector: "Power".into(), load: Some(2300.0) };
        let mut spec = CircuitSpec::new(panel, CircuitKind::Power, vec![device]);
        spec.cos_phi = 1.0;
        let c = m.add_circuit(&spec).unwrap();
        let sheet = m.add_sheet(&SheetDef::new("E-1", "Power")).unwrap();
        let other = m.add_sheet(&SheetDef::new("E-2", "Power")).unwrap();
        let view = m.place_single_line(panel, sheet, (20.0, 270.0), "Single line").unwrap();
        assert_eq!((m.sld_panel(view).unwrap(), m.legend_places(sheet).unwrap().len()), (Some(panel), 1));
        let text = words(&m, view);
        assert!(text.contains("2300 W") && text.contains("L1 10.0 A") && text.contains("16 A 1P"), "{text}");

        let mut s = m.circuits(Some(panel)).unwrap().remove(0).spec;
        s.breaker = 20.0;
        s.devices[0].load = Some(1150.0);
        m.update_circuit(c, &s).unwrap();
        let text = words(&m, view);
        assert!(text.contains("1150 W") && text.contains("20 A 1P"), "{text}");

        let again = m.place_single_line(panel, sheet, (20.0, 100.0), "Single line").unwrap_err().to_string();
        assert!(again.contains("mep.err.sld_placed"), "{again}");
        assert_eq!(m.place_single_line(panel, other, (20.0, 270.0), "Single line").unwrap(), view);
        assert_eq!(m.legends().unwrap().len(), 1);

        m.delete_legend(view).unwrap();
        assert_eq!(m.sld_panel(view).unwrap(), None);
        m.undo().unwrap();
        assert_eq!(m.sld_panel(view).unwrap(), Some(panel));
        // the second sheet, the edit, then the first placement with its view, each one step
        for _ in 0..3 {
            m.undo().unwrap();
        }
        assert!(m.legends().unwrap().is_empty() && m.legend_places(sheet).unwrap().is_empty());
        assert_eq!(m.sld_panel(view).unwrap(), None);
        m.assert_integrity();
    }
}
