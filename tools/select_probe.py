# SPDX-License-Identifier: AGPL-3.0-only
# SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
"""Probe, never joins: prints what the selection's box and outlines take in a 3D frame."""
import sys
from pathlib import Path


def sub(path, old, new):
    text = path.read_text(encoding="utf-8")
    if text.count(old) != 1:
        sys.exit(f"{path}: {text.count(old)} places for {old!r}")
    path.write_text(text.replace(old, new), encoding="utf-8", newline="\n")


app = Path(sys.argv[1]) / "crates/app/src"
call = "let Some(b) = crate::view_cmds::selection_box(self) else {"
sub(app / "shell/ui_mode.rs", call, "let probe_t = std::time::Instant::now();\n        let probe_b = crate::view_cmds::selection_box(self);\n"
    "        let probe_ms = probe_t.elapsed().as_secs_f64() * 1000.0;\n"
    '        if probe_ms > 2.0 { println!("SEL box {probe_ms:.1} ms, {} ranges", self.ed.highlight_all().len()); }\n'
    "        let Some(b) = probe_b else {")
loop = "        for &i in &sel_bodies {\n            let f = &bodies.feature(i, scene).edges;"
sub(app / "edit3d/mod.rs", loop, "        let probe_t = std::time::Instant::now();\n"
    '        let sel_drawn = if std::env::var_os("DDC_NO_SEL").is_some() { &[][..] } else { &sel_bodies[..] };\n'
    + loop.replace("in &sel_bodies", "in sel_drawn"))
after = "        if let Some(h) = &hit {\n            if self.tool == Tool::Select"
sub(app / "edit3d/mod.rs", after, "        let probe_ms = probe_t.elapsed().as_secs_f64() * 1000.0;\n"
    '        if probe_ms > 2.0 { println!("SEL outlines {probe_ms:.1} ms, {} bodies", sel_bodies.len()); }\n' + after)
