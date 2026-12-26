// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Never lands: the published version and two later states, timed on one machine in alternating order.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

const SIDES: [(&str, &str); 3] = [
    ("published", "0a23952669ad60e5a81d53b024a4e2a550a8ce96"),
    ("without", "6d98ffbd431bafef233bcafb43a11510beacbf29"),
    ("with", "c84366e44a247ae104bbb3b8eb0c182b216a6f8e"),
];

fn run(c: &mut Command) -> String {
    let o = c.output().unwrap();
    let err = String::from_utf8_lossy(&o.stderr);
    if !o.status.success() {
        for l in err.lines().rev().take(60).collect::<Vec<_>>().iter().rev() {
            println!("OPEN-TIME error {l}");
        }
        panic!("{c:?}");
    }
    String::from_utf8_lossy(&o.stdout).into_owned()
}

fn build(root: &Path, dir: &Path, side: &str, sha: &str) -> PathBuf {
    let tree = dir.join(side);
    run(Command::new("git").current_dir(root).args(["fetch", "-q", "--depth", "1", "origin", sha]));
    run(Command::new("git").current_dir(root).args(["worktree", "add", "-q", "--detach"]).arg(&tree).arg(sha));
    let probe = "crates/io/tests/ifc_undo_cost_probe.rs";
    std::fs::copy(root.join(probe), tree.join(probe)).unwrap();
    let args = "test --release --locked -p ddc-io --test ifc_undo_cost_probe --no-run --message-format=json";
    let out = run(Command::new("cargo")
        .current_dir(&tree)
        .env("CARGO_TARGET_DIR", root.join("target"))
        .args(args.split(' ')));
    let exe = out
        .lines()
        .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
        .filter(|v| v["target"]["name"] == "ifc_undo_cost_probe")
        .find_map(|v| v["executable"].as_str().map(PathBuf::from))
        .unwrap();
    let kept = dir.join(format!("probe_{side}"));
    std::fs::copy(exe, &kept).unwrap();
    kept
}

#[test]
fn open_time_of_big_files_per_stage() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().nth(2).unwrap().to_path_buf();
    let dir = std::env::temp_dir().join("undo_cost_ab");
    std::fs::create_dir_all(&dir).unwrap();
    let t = Instant::now();
    let exes = SIDES.map(|(side, sha)| {
        let exe = build(&root, &dir, side, sha);
        println!("OPEN-TIME built {side} {sha} after {} s", t.elapsed().as_secs());
        (side, exe)
    });
    let worker = |exe: &Path| {
        let mut c = Command::new(exe);
        c.env("COST_DIR", &dir).args(["--exact", "cost_worker", "--nocapture"]);
        c
    };
    // the files are written by the published version, as a user has them
    run(worker(&exes[0].1).env("COST_MAKE", "1"));
    let start = Instant::now();
    let mut longest = Duration::ZERO;
    for round in 0..6 {
        if start.elapsed() + longest > Duration::from_secs(70 * 60) {
            println!("OPEN-TIME stopped before round {round}");
            break;
        }
        let t = Instant::now();
        let order = if round % 2 == 0 { [0, 1, 2] } else { [2, 1, 0] };
        for (side, exe) in order.map(|k| &exes[k]) {
            for l in run(worker(exe).env("COST_SIDE", side)).lines() {
                if let Some(at) = l.find("COST ") {
                    println!("OPEN-TIME {round} {}", &l[at..]);
                }
            }
        }
        longest = longest.max(t.elapsed());
    }
}
