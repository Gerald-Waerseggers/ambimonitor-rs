//! Puts the icon into both programs.

fn main() {
    println!("cargo::rerun-if-changed=assets/icon.rc");
    println!("cargo::rerun-if-changed=assets/ambimonitor-rs.ico");
    let programs = ["ambimonitor-rs", "ambimonitor-rs-settings"];
    embed_resource::compile_for("assets/icon.rc", programs, embed_resource::NONE).manifest_optional().unwrap();
}
