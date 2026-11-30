fn main() {
    println!("cargo:rerun-if-changed=client.rc");
    println!("cargo:rerun-if-changed=../../assets/brand/supervivencia-v2/logos/icono-tessera.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        embed_resource::compile_for("client.rc", ["tessera_client"], embed_resource::NONE)
            .manifest_required()
            .expect("Could not embed the Tessera client icon");
    }
}
