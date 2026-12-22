fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let target_env = std::env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    if target_os == "windows" && target_env == "msvc" {
        println!("cargo:rustc-link-arg-bin=knot=/STACK:16777216");
        println!("cargo:rustc-link-arg-examples=/STACK:16777216");
    } else if target_os == "windows" && target_env == "gnu" {
        println!("cargo:rustc-link-arg-bin=knot=-Wl,--stack,16777216");
        println!("cargo:rustc-link-arg-examples=-Wl,--stack,16777216");
    }
}
