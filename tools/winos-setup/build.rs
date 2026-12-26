fn main() {
    println!("cargo:rerun-if-changed=setup.rc");
    println!("cargo:rerun-if-changed=admin.manifest");
    println!("cargo:rerun-if-changed=launcher.rc");
    println!("cargo:rerun-if-changed=launcher.manifest");

    embed_resource::compile_for("setup.rc", ["WinOS_Uninstall"], embed_resource::NONE)
        .manifest_required()
        .unwrap();

    embed_resource::compile_for("launcher.rc", ["winos-launcher"], embed_resource::NONE)
        .manifest_required()
        .unwrap();
}
