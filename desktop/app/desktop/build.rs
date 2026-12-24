//! Embeds the app icon in the Windows executable. Other targets need nothing here: macOS takes the
//! icon from the app bundle (scripts/bundle-macos.sh).
fn main() {
    println!("cargo:rerun-if-changed=assets/icon/icon.ico");
    println!("cargo:rerun-if-changed=confide.rc");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        embed_resource::compile("confide.rc", embed_resource::NONE)
            .manifest_optional()
            .ok();
    }
}
