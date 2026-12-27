# SPDX-License-Identifier: AGPL-3.0-only
# SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
"""Where a turning frame and the first picture spend their time (measuring branch only).
  patch <tree>            stage prints in any version; the pass switches where the tree has them
  run <new exe> <old exe> all runs in turn on one machine, one line each"""
import json, os, re, statistics, subprocess, sys, time

START = '''    let renderer_full = std::env::var("DDC_BENCH_START").is_ok_and(|v| v == "full");
    let mut renderer = if renderer_full {
        Renderer::new(&rig.device, rig.targets(), scene)
    } else {
        Renderer::new_on(&rig.device, rig.targets(), scene, &info)
    };
'''
PROBE = '''
/// Measuring branch only: a line per stage, and the draws switched off by bits.
pub mod probe {
    use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
    use std::sync::OnceLock;
    use std::time::Instant;
    pub static OFF: AtomicU32 = AtomicU32::new(0);
    static T0: OnceLock<Instant> = OnceLock::new();
    pub fn off(bit: u32) -> bool {
        OFF.load(Relaxed) & bit != 0
    }
    pub fn stage(name: &str) {
        let t = T0.get_or_init(Instant::now).elapsed().as_secs_f64() * 1000.0;
        if !off(1 << 30) {
            eprintln!("STAGE {t:9.1} {name}");
        }
    }
}
'''
MODES = '''    if let Ok(n) = std::env::var("DDC_PROBE_FRAMES") {
        use crate::perf::probe;
        use std::sync::atomic::Ordering::Relaxed;
        let n: usize = n.parse().unwrap_or(8);
        eprintln!("SETTLED {settle_ms:.0} ms {settle_frames} frames, samples {:?}, {:?}", renderer.frame_samples(), renderer.chunks.frame_stats());
        let base = renderer.chunks.cfg;
        // name, switches, triangles, draws while moving
        let modes: &[(&str, u32, u64, u64)] = &[
            ("as_is", 0, 0, 0),
            ("no_prepass", 1, 0, 0),
            ("no_faces", 2, 0, 0),
            ("no_prepass_no_faces", 3, 0, 0),
            ("nothing_drawn", 1 | 2 | 4 | 8 | 128, 0, 0),
            ("no_lines_no_gate", 12, 0, 0),
            ("no_boxes", 16, 0, 0),
            ("no_group_boxes", 128, 0, 0),
            ("one_pixel", 32, 0, 0),
            ("one_pixel_no_boxes", 48, 0, 0),
            ("half_boxes", 64, 0, 0),
            ("half_boxes_no_prepass", 65, 0, 0),
            ("tris_800k", 0, 800_000, 0),
            ("tris_400k", 0, 400_000, 0),
            ("draws_500", 0, 0, 500),
        ];
        let yaw = cam.yaw;
        probe::OFF.store(1 << 30, Relaxed);
        let mut got = vec![(vec![], vec![]); modes.len()];
        let mut last = vec![FrameStats::default(); modes.len()];
        for round in 0..2 {
            for k in 0..modes.len() {
                let k = if round == 0 { k } else { modes.len() - 1 - k };
                let (_, bits, tris, draws) = modes[k];
                probe::OFF.store(bits | 1 << 30, Relaxed);
                renderer.chunks.cfg = base;
                if tris > 0 { renderer.chunks.cfg.tris_moving = tris; }
                if draws > 0 { renderer.chunks.cfg.draws_moving = draws; }
                cam.yaw = yaw;
                for f in 0..=n {
                    cam.orbit(0.5, 0.0);
                    let (ms, cpu) = rig.frame(&mut renderer, &cam);
                    if f > 0 { got[k].0.push(ms); got[k].1.push(cpu); }
                }
                last[k] = renderer.chunks.frame_stats();
            }
        }
        for (k, m) in modes.iter().enumerate() {
            let (ms, cpu) = &mut got[k];
            ms.sort_by(f64::total_cmp);
            cpu.sort_by(f64::total_cmp);
            let s = &last[k];
            eprintln!("TURN {:22} p50 {:8.1} min {:8.1} max {:8.1} cpu {:6.1} | drawn {} draws {} tris {} group boxes {} dropped {} skipped {}",
                m.0, ms[ms.len() / 2], ms[0], ms[ms.len() - 1], cpu[cpu.len() / 2], s.drawn, s.draws, s.triangles, s.boxes, s.dropped, s.lod_skipped);
        }
        std::process::exit(0);
    }
'''


def edit(path, pairs):
    s = open(path, encoding="utf-8").read()
    for old, new in pairs:
        if s.count(old) != 1:
            raise SystemExit(f"{path}: {s.count(old)} places of {old!r}")
        s = s.replace(old, new)
    open(path, "w", encoding="utf-8", newline="\n").write(s)


def st(name, pre="        "):
    return f'{pre}crate::perf::probe::stage("{name}");\n'


def patch(tree):
    src = os.path.join(tree, "crates", "render", "src")
    path = lambda n: os.path.join(src, n)
    new = "line_gate: Default::default()" in open(path("renderer.rs"), encoding="utf-8").read()
    with open(path("perf.rs"), "a", encoding="utf-8", newline="\n") as f:
        f.write(PROBE)
    before = lambda line, name: (line, st(name) + line)
    r = [
        before("        // a failed module or pipeline must not reach the device's fatal error handler\n", "start of the renderer"),
        before("        let sel = crate::selset::SelGpu::new(device);\n", "modules and layouts"),
        before("        let base_ok = pollster::block_on(device.pop_error_scope()).is_none();\n", "base programs"),
        before("        let mut limits = Limits::default();\n", "hdr programs"),
        before("        chunks.sync(device, scene);\n", "limits"),
        ("        chunks.sync(device, scene);\n", "        chunks.sync(device, scene);\n" + st("chunks sync")),
        before("        self.chunks.cull(vp, full, eye, hiz_now);\n", "frame: before cull"),
        before("        self.chunks.pump(device, queue);\n", "frame: cull"),
        ("        self.chunks.pump(device, queue);\n", "        self.chunks.pump(device, queue);\n" + st("frame: pump")),
        ("    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {\n        label: Some(p.entry.0),",
         "    let t = std::time::Instant::now();\n    let made = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {\n        label: Some(p.entry.0),"),
        ("        multiview: None,\n        cache: None,\n    })\n}\n\n#[cfg(feature = \"gpu\")]\n/// All of `ps` at once",
         "        multiview: None,\n        cache: None,\n    });\n    crate::perf::probe::stage(&format!(\"program {:?} samples {} took {:.0}\", p.entry, p.samples, t.elapsed().as_secs_f64() * 1000.0));\n    made\n}\n\n#[cfg(feature = \"gpu\")]\n/// All of `ps` at once"),
    ]
    if new:
        r += [
            ("            work.prepass = self.chunks.draw_prepass(&mut pass);\n",
             "            if crate::perf::probe::off(32) { pass.set_scissor_rect(0, 0, 1, 1); }\n            work.prepass = self.chunks.draw_prepass(&mut pass);\n"),
            ("        pass.set_pipeline(faces);\n", "        if crate::perf::probe::off(32) { pass.set_scissor_rect(0, 0, 1, 1); }\n        pass.set_pipeline(faces);\n"),
            ("            if fx.edges && !line_gate::is_off() {", "            if fx.edges && !line_gate::is_off() && !crate::perf::probe::off(8) {"),
        ]
        edit(path("chunks.rs"), [
            ("    pub fn draw_prepass(&self, pass: &mut wgpu::RenderPass<'_>) -> u32 {\n",
             "    pub fn draw_prepass(&self, pass: &mut wgpu::RenderPass<'_>) -> u32 {\n        if perf::probe::off(1) { return 0; }\n"),
            ("        for d in &self.visible {\n            if !self.list[d.chunk as usize].glass {\n",
             "        if perf::probe::off(2) { return 0; }\n        for d in &self.visible {\n            if perf::probe::off(16) && self.is_box(d) { continue; }\n            if !self.list[d.chunk as usize].glass {\n"),
            ("    /// Chunk proxy boxes (opaque-face pipeline).\n",
             "    fn is_box(&self, d: &Draw) -> bool {\n        matches!((&d.level, &self.list[d.chunk as usize].src), (Some(l), Src::Inst { .. }) if l.tri.count == 36)\n    }\n\n    /// Chunk proxy boxes (opaque-face pipeline).\n"),
            ("        let Some((rows, _)) = &self.imp_buf else {\n            return 0;\n        };\n        let mut n = 0;\n        pass.set_vertex",
             "        if perf::probe::off(128) { return 0; }\n        let Some((rows, _)) = &self.imp_buf else {\n            return 0;\n        };\n        let mut n = 0;\n        pass.set_vertex"),
            ("    pub fn draw_lines(&self, pass: &mut wgpu::RenderPass<'_>, edges: bool, grid: bool) -> u32 {\n",
             "    pub fn draw_lines(&self, pass: &mut wgpu::RenderPass<'_>, edges: bool, grid: bool) -> u32 {\n        if perf::probe::off(4) { return 0; }\n"),
        ])
        edit(path("vpack.rs"), [
            ("            pass.draw_indexed(s.first..s.first + s.count, 0, inst.clone());\n",
             "            let n = if s.count == 36 && crate::perf::probe::off(64) { 18 } else { s.count };\n            pass.draw_indexed(s.first..s.first + n, 0, inst.clone());\n")])
    edit(path("renderer.rs"), r)
    s = [
        ("    let mut renderer = Renderer::new(&rig.device, rig.targets(), scene);\n", START),
        ("            if n == 0 {\n                first = ms;\n", "            if n == 0 {\n                first = ms;\n                crate::perf::probe::stage(\"first picture done\");\n                if std::env::var_os(\"DDC_PROBE_FIRST\").is_some() {\n                    std::process::exit(0);\n                }\n                crate::perf::probe::OFF.store(1 << 30, std::sync::atomic::Ordering::Relaxed);\n"),
        ("        self.queue.submit([enc.finish()]);\n        let cpu", "        crate::perf::probe::stage(\"frame: recorded\");\n        self.queue.submit([enc.finish()]);\n        crate::perf::probe::stage(\"frame: submitted\");\n        let cpu"),
    ]
    first = "    let (settle_ms, settle_frames, first_frame_ms) = rig.settle(&mut renderer, &cam);\n"
    s.append((first, first + (MODES if new else "    eprintln!(\"SETTLED {settle_ms:.0} ms {settle_frames} frames, {:?}\", renderer.chunks.frame_stats());\n")))
    edit(path("synth.rs"), s)
    print("patched", "with pass switches" if new else "stages only", tree)


def once(name, exe, elements, frames, limit, **env):
    t = time.time()
    p = subprocess.Popen([os.path.abspath(exe), "--bench", f"synthetic:{elements}", "--frames", str(frames), "--size", "640x360"],
                         stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, errors="replace", env={**os.environ, **env})
    try:
        out = p.communicate(timeout=limit)[0]
        end = f"exit {p.returncode}"
    except subprocess.TimeoutExpired:
        p.kill()
        out, end = p.communicate()[0], f"stopped after {limit} s"
    print(f"=== {name} {elements}: {end}, {time.time() - t:.0f} s", flush=True)
    return out, p.returncode


def run(new, old):
    failed, stages = 0, {}
    for n in range(5):
        for name, exe in (("new", new), ("2.1.2", old))[:: 1 if n % 2 == 0 else -1]:
            out, code = once(f"first picture {name} round {n + 1}", exe, 100000, 1, 600, DDC_PROBE_FIRST="1")
            failed |= code != 0
            lines = re.findall(r"^STAGE +([\d.]+) (.*)$", out, re.M)
            if n == 0 or code:
                print(out[-9000:], flush=True)
            last, seen = 0.0, {}
            for t, what in lines:
                if what.startswith("program"):
                    continue
                k = seen[what] = seen.get(what, 0) + 1
                stages.setdefault((what, k), {}).setdefault(name, []).append(float(t) - last)
                last = float(t)
    for (what, k), v in stages.items():
        print(f"STEP {what + (f' ({k})' if k > 1 else ''):32}", "  ".join(f"{n} {statistics.median(x):8.1f}" for n, x in v.items()))
    for elements, frames in ((100000, 8), (250000, 5)):
        out, code = once("turning new", new, elements, 1, 3600, DDC_PROBE_FRAMES=str(frames))
        failed |= code != 0
        print("\n".join(x for x in out.splitlines() if not x.startswith("STAGE"))[-9000:], flush=True)
    out, code = once("turning 2.1.2", old, 250000, 5, 9000)
    failed |= code != 0
    print("\n".join(x for x in out.splitlines() if not x.startswith("STAGE"))[-5000:], flush=True)
    sys.exit(int(failed))


def pair(budget, new, old):
    failed, rows = 0, []
    for elements, rounds in ((100000, 2), (250000, 2)):
        plan = [("budget", budget), ("before", new)] * rounds
        plan.insert(rounds, ("2.1.2", old))
        for name, exe in plan:
            out, code = once(name, exe, elements, 20, 5400)
            line = next((x for x in out.splitlines() if x.startswith('{"adapter"')), None)
            failed |= code != 0 or line is None
            if line is None:
                print(out[-3000:], flush=True)
                continue
            d = json.loads(line)
            m, w = d["moving"], d["moving"]["last"]
            rows.append(f"PAIR {elements} {name:7} turning p50 {m['p50_ms']:7.1f} p95 {m['p95_ms']:7.1f} cpu {m['cpu_p50_ms']:5.1f} "
                        f"drawn {w['drawn']} draws {w['draws']} tris {w['triangles']} | setup {d['setup_ms']:.0f} "
                        f"first {d['first_frame_ms']:.0f} settle {d['settle_ms']:.0f} still {d['still'].get('p50_ms')}")
            print(rows[-1], flush=True)
    print("\n".join(rows))
    sys.exit(int(failed))


if __name__ == "__main__":
    {"patch": patch, "run": run, "pair": pair}[sys.argv[1]](*sys.argv[2:])
