# SPDX-License-Identifier: AGPL-3.0-only
# SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
"""Probe, never joins: prints what a 3D frame with a selection is made of."""
import sys
from pathlib import Path


def sub(path, old, new):
    text = path.read_text(encoding="utf-8")
    if text.count(old) != 1:
        sys.exit(f"{path}: {text.count(old)} places for {old!r}")
    path.write_text(text.replace(old, new), encoding="utf-8", newline="\n")


app = Path(sys.argv[1]) / "crates/app/src"

# the whole frame: ui() and egui's tessellation apart, what they make, and a sampled profile
big = app / "elem/big_model.rs"
sub(big, "        let out = self.ctx.run(input, |c| self.a.ui(c, None));\n",
    "        let out = self.ctx.run(input, |c| self.a.ui(c, None));\n"
    "        let (ui_ms, shapes) = (ms(t), out.shapes.len());\n")
sub(big, "        let _ = self.ctx.tessellate(out.shapes, out.pixels_per_point);\n        (ms(t), soon)\n",
    "        let tess_t = Instant::now();\n"
    "        let prims = self.ctx.tessellate(out.shapes, out.pixels_per_point);\n"
    "        let tess_ms = ms(tess_t);\n"
    "        let (mut verts, mut idx) = (0, 0);\n"
    "        for p in &prims {\n"
    "            if let egui::epaint::Primitive::Mesh(m) = &p.primitive {\n"
    "                verts += m.vertices.len();\n"
    "                idx += m.indices.len();\n"
    "            }\n"
    "        }\n"
    "        let bytes = verts * std::mem::size_of::<egui::epaint::Vertex>() + idx * 4;\n"
    "        PROBE.with(|p| p.set([ui_ms, tess_ms, shapes as f64, verts as f64, bytes as f64 / 1e6]));\n"
    "        (ms(t), soon)\n")
sub(big, "        let mut v: Vec<f64> = (0..20)\n            .map(|_| {\n                self.a.view.camera.yaw += 0.03;\n                self.frame().0\n            })\n            .collect();\n",
    "        let perf = std::env::var(\"PROBE_PERF\").ok().filter(|_| name.contains(\"10k\"));\n"
    "        let child = perf.map(|out| {\n"
    "            let pid = std::process::id().to_string();\n"
    "            let c = std::process::Command::new(\"perf\").args([\"record\", \"-g\", \"-F\", \"499\", \"-o\", &out, \"-p\", &pid]).spawn().unwrap();\n"
    "            std::thread::sleep(Duration::from_secs(2));\n"
    "            c\n"
    "        });\n"
    "        let mut split: Vec<[f64; 5]> = vec![];\n"
    "        let mut v: Vec<f64> = (0..20)\n            .map(|_| {\n                self.a.view.camera.yaw += 0.03;\n"
    "                let took = self.frame().0;\n"
    "                split.push(PROBE.with(|p| p.get()));\n"
    "                took\n            })\n            .collect();\n"
    "        if let Some(mut c) = child {\n"
    "            std::process::Command::new(\"kill\").args([\"-INT\", &c.id().to_string()]).status().unwrap();\n"
    "            c.wait().unwrap();\n"
    "        }\n"
    "        let mid = |k: usize| {\n"
    "            let mut c: Vec<f64> = split.iter().map(|s| s[k]).collect();\n"
    "            c.sort_by(f64::total_cmp);\n"
    "            c[10]\n"
    "        };\n"
    '        println!("BIG split {name}: ui {:.1} ms, tessellate {:.1} ms, {} shapes, {} vertices, {:.1} MB to upload", mid(0), mid(1), mid(2), mid(3), mid(4));\n')
big.write_text(big.read_text(encoding="utf-8") + "\nthread_local! {\n    static PROBE: std::cell::Cell<[f64; 5]> = const { std::cell::Cell::new([0.0; 5]) };\n}\n", encoding="utf-8", newline="\n")
