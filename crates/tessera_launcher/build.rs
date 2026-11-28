fn main() {
    println!("cargo:rerun-if-changed=launcher.rc");
    println!("cargo:rerun-if-changed=../../assets/brand/supervivencia-v2/logos/icono-tessera.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        embed_resource::compile_for("launcher.rc", ["tessera_launcher"], embed_resource::NONE)
            .manifest_required()
            .expect("Could not embed the Tessera launcher icon");
    }
}
