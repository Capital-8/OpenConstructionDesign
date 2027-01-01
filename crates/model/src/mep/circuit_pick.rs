// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! A circuit made from picked devices: which components are boards, which take power.

use ddc_geom::mep::Domain;

use super::{CircuitDevice, CircuitKind, CircuitSpec};
use crate::{Error, Model};

const BOARD_CLASS: &str = "IfcElectricDistributionBoard";

impl Model {
    /// Components that can feed circuits, as (id, family name): distribution boards and whatever
    /// already feeds one.
    pub fn distribution_boards(&self) -> Result<Vec<(i64, String)>, Error> {
        let mut st = self.db.prepare_cached(
            "SELECT c.id, f.name FROM comp c JOIN comp_type t ON t.id=c.ctype \
             JOIN comp_family f ON f.id=t.family \
             WHERE instr(f.def, ?1) > 0 OR c.id IN (SELECT panel FROM elec_circuit) ORDER BY c.id",
        )?;
        let rows = st.query_map([BOARD_CLASS], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// One circuit of `panel` for the devices among `comps` that take power; boards and parts
    /// without a power connector are passed over. A device leaves the circuit it was on.
    pub fn add_circuit_for(&mut self, panel: i64, comps: &[i64]) -> Result<i64, Error> {
        let boards = self.distribution_boards()?;
        let mut devices: Vec<CircuitDevice> = vec![];
        let mut lights = 0;
        for &comp in comps {
            if comp == panel || boards.iter().any(|b| b.0 == comp) || devices.iter().any(|d| d.comp == comp) {
                continue;
            }
            let ports = self.component_ports(Some(comp))?;
            let Some(port) = ports.iter().find(|p| matches!(p.domain, Domain::Conduit | Domain::CableTray)) else {
                continue;
            };
            lights += usize::from(self.is_lighting(comp)?);
            devices.push(CircuitDevice { comp, connector: port.name.clone(), load: None });
        }
        if devices.is_empty() {
            return Err(Error::Invalid("mep.err.circuit_nothing".into()));
        }
        if lights != 0 && lights != devices.len() {
            return Err(Error::Invalid("mep.err.circuit_mixed".into()));
        }
        let kind = if lights == 0 { CircuitKind::Power } else { CircuitKind::Lighting };
        self.add_circuit(&CircuitSpec::new(panel, kind, devices))
    }
}
