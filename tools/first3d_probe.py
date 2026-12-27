"""Probe, never joins: where the first 3D pictures of the render bench spend their time without a
graphics card. patch(tree) instruments ddc-render; run measures the built programs in turn."""
import json, re, statistics, subprocess, sys
from pathlib import Path


def sub(path, old, new):
    text = path.read_text(encoding="utf-8")
    if text.count(old) != 1:
        sys.exit(f"{path}: {text.count(old)} places for {old!r}")
    path.write_text(text.replace(old, new), encoding="utf-8", newline="\n")


def patch(tree):
    src, own = Path(tree) / "crates/render/src", Path(__file__).parent
    (src / "probe.rs").write_text((own / "first3d_probe.rs").read_text(encoding="utf-8"), encoding="utf-8", newline="\n")
    sub(src / "lib.rs", "pub mod perf;\n", "pub mod perf;\npub mod probe;\n")
    pump = "    pub fn pump(&mut self, device: &wgpu::Device, queue: &wgpu::Queue) {\n"
    sub(src / "chunks.rs", pump, pump + "        let t = web_time::Instant::now();\n        self.pump_inner(device, queue);\n"
        "        crate::probe::add(&crate::probe::PUMP_US, t);\n    }\n\n    fn pump_inner(&mut self, device: &wgpu::Device, queue: &wgpu::Queue) {\n")
    room = "< crate::chunk_build::BUILT_MAX;\n"
    if room in (src / "chunks.rs").read_text(encoding="utf-8"):
        sub(src / "chunks.rs", room, room + "        if !room {\n            crate::probe::CLOSED.fetch_add(1000, std::sync::atomic::Ordering::Relaxed);\n        }\n")
    build = src / "chunk_build.rs"
    wait = "                q = match s.wake.wait(q) {\n                    Ok(q) => q,\n                    Err(_) => return,\n                };\n"
    # a thread that sleeps although a task waits is held back by the limit on built data
    sub(build, wait, "                let held = !q.is_empty();\n                let t = web_time::Instant::now();\n" + wait
        + "                if held {\n                    crate::probe::add(&crate::probe::HELD_US, t);\n                }\n")
    sub(build, "        let d = run(job);\n        if let Ok(mut out) = s.done.lock() {", "        let t = web_time::Instant::now();\n"
        "        let d = run(job);\n        crate::probe::add(&crate::probe::RUN_US, t);\n        if let Ok(mut out) = s.done.lock() {")
    synth = src / "synth.rs"
    sub(synth, "        while n < MAX {\n            let (ms, _) = self.frame(r, cam);\n", "        while n < MAX {\n"
        "            let (ms, cpu) = self.frame(r, cam);\n            {\n                use crate::probe::*;\n"
        "                let s = r.chunks.frame_stats();\n                println!(\n                    \"PROBE\\t{n}\\t{ms:.2}\\t{cpu:.2}\\t{:.2}\\t{}\\t{:.2}\\t{:.2}\\t{}\\t{}\\t{}\\t{:.2}\",\n"
        "                    take_ms(&PUMP_US), s.uploaded_bytes, take_ms(&RUN_US), take_ms(&HELD_US), take_ms(&CLOSED), s.drawn, s.triangles,\n"
        "                    t.elapsed().as_secs_f64() * 1000.0\n                );\n            }\n")


def one(exe, n):
    p = subprocess.run([exe, "--bench", f"synthetic:{n}", "--frames", "20", "--size", "640x360"], capture_output=True, text=True, timeout=1500)
    if p.returncode:
        sys.exit(f"{exe} {n}: exit {p.returncode}: {(p.stdout + p.stderr)[-1500:]}")
    line = json.loads(next(x for x in p.stdout.splitlines() if x.startswith('{"')))
    gen = float(re.search(r"generate (\d+) ms", p.stdout)[1])
    frames = [[float(v) for v in x.split("\t")[1:]] for x in p.stdout.splitlines() if x.startswith("PROBE\t")]
    return line, gen, frames


def figures(line, gen, frames):
    f0 = frames[0]
    # columns: n, frame, cpu, pump, uploaded bytes, thread run, held at the limit, closed, drawn, triangles, since the first
    first = next((f for f in frames if f[9] > 0), frames[-1])
    done = frames[-1]
    pre = line["cold_first_frame_ms"] - line["device_ms"] - line["setup_ms"] - line["first_frame_ms"]
    return {
        "gate figure: cold first frame": line["cold_first_frame_ms"],
        "  start to bench (scene generated)": pre,
        "    of it scene generation": gen,
        "  device": line["device_ms"],
        "  scene build (Renderer::new)": line["setup_ms"],
        "  first frame": line["first_frame_ms"],
        "    of it pump (queue, upload)": f0[3],
        "    of it rest on the CPU": f0[2] - f0[3],
        "    of it drawing (wait for the renderer)": f0[1] - f0[2],
        "frames until something is drawn": first[0] + 1,
        "ms from the first frame until something is drawn": first[10],
        "frames until complete": len(frames),
        "ms until complete (settle)": line["settle_ms"],
        "drawing, sum over these frames": sum(f[1] - f[2] for f in frames),
        "pump, sum": sum(f[3] for f in frames),
        "other CPU of the frames, sum": sum(f[2] - f[3] for f in frames),
        "geometry threads busy, sum of all": sum(f[5] for f in frames),
        "threads held by the built-data limit, sum of all": sum(f[6] for f in frames),
        "frames that took no built data": sum(1 for f in frames if f[7] > 0),
        "uploaded MB": sum(f[4] for f in frames) / 1e6,
        "uploaded MB a frame, median of uploading frames": statistics.median([f[4] / 1e6 for f in frames if f[4] > 0] or [0]),
        "orbit, ms a frame (p50)": line["moving"]["p50_ms"],
        "ms of one complete frame (last)": done[1],
        "first frame: triangles": f0[9],
        "first frame: pieces drawn": f0[8],
        "last frame: triangles": done[9],
        "last frame: pieces drawn": done[8],
        "peak memory MB": line["peak_memory_bytes"] / 1e6,
    }


def run(rounds, versions):
    got = {}
    for n in (100000, 250000):
        for r in range(rounds):
            order = versions[r % len(versions):] + versions[:r % len(versions)]
            for label, exe in order:
                line, gen, frames = one(exe, n)
                fig = figures(line, gen, frames)
                got.setdefault((n, label), []).append(fig)
                print(f"round {r + 1} {label} {n} {line['adapter']} " + json.dumps({k.strip(): round(v, 1) for k, v in fig.items()}), flush=True)
                for f in frames[:40]:
                    print("FRAME", r + 1, label, n, *f, flush=True)
        print(f"\n== {n}: medians (min-max) of {rounds} rounds")
        print("stage | " + " | ".join(label for label, _ in versions))
        for key in got[(n, versions[0][0])][0]:
            cells = []
            for label, _ in versions:
                v = [x[key] for x in got[(n, label)]]
                cells.append(f"{statistics.median(v):.1f} ({min(v):.1f}-{max(v):.1f})")
            print(f"{key} | " + " | ".join(cells))
        print(flush=True)


if __name__ == "__main__":
    if sys.argv[1] == "patch":
        patch(sys.argv[2])
    else:
        run(5, [(a, b) for a, b in zip(sys.argv[2::2], sys.argv[3::2])])
