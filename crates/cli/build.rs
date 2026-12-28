// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Icon and version information of ddc.exe (MSVC only), the same as the window program's.

#[path = "../app/win_res.rs"]
mod win_res;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    let target = |k: &str| std::env::var(k).unwrap_or_default();
    if target("CARGO_CFG_TARGET_OS") != "windows" || target("CARGO_CFG_TARGET_ENV") != "msvc" {
        return;
    }
    const ICON: &str = "../app/data/brand/design-appicon.ico";
    println!("cargo:rerun-if-changed={ICON}");
    println!("cargo:rerun-if-changed=../app/win_res.rs");
    let ico = std::fs::read(ICON).expect("the application icon is in the tree");
    let res = win_res::res(
        &ico,
        env!("CARGO_PKG_VERSION"),
        "ddc",
        "OpenConstructionDesign command line",
    )
    .expect("the application icon is a whole .ico");
    let out = std::path::PathBuf::from(
        std::env::var("OUT_DIR").expect("OUT_DIR is set for build scripts"),
    )
    .join("ddc.res");
    std::fs::write(&out, res).expect("write the resource file");
    println!("cargo:rustc-link-arg-bin=ddc={}", out.display());
}
