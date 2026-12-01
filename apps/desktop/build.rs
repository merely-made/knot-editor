// Copyright 2026 Mark Alan Boykin
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
// SPDX-License-Identifier: MPL-2.0

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let target_env = std::env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    // Windows gives the main thread 1 MiB. The retained desktop view is built
    // on that thread, and the unoptimized `knot` overflowed it at launch
    // (2026-12-01). Match Ortet's and Turnstone's 16 MiB reserve.
    if target_os == "windows" && target_env == "msvc" {
        println!("cargo:rustc-link-arg-bin=knot=/STACK:16777216");
    } else if target_os == "windows" && target_env == "gnu" {
        println!("cargo:rustc-link-arg-bin=knot=-Wl,--stack,16777216");
    }
}
