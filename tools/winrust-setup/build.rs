use std::{env, fs, path::PathBuf};

fn main() {
    println!("cargo:rerun-if-changed=setup.rc");
    println!("cargo:rerun-if-changed=asinvoker.manifest");
    println!("cargo:rerun-if-env-changed=WINRUST_SETUP_PAYLOAD_ZIP");
    embed_resource::compile("setup.rc", embed_resource::NONE)
        .manifest_required()
        .unwrap();

    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR missing"));
    let dest = out_dir.join("payload.zip");
    if let Some(src) = env::var_os("WINRUST_SETUP_PAYLOAD_ZIP").map(PathBuf::from) {
        if src.is_file() {
            println!("cargo:rerun-if-changed={}", src.display());
            fs::copy(&src, &dest).expect("failed to copy WINRUST_SETUP_PAYLOAD_ZIP");
            return;
        }
    }
    // Valid empty ZIP (End of Central Directory record) so `cargo test --workspace` compiles standalone.
    let mut empty_eocd = [0u8; 22];
    empty_eocd[0..4].copy_from_slice(b"PK\x05\x06");
    fs::write(&dest, empty_eocd).expect("failed to write placeholder payload.zip");
}
