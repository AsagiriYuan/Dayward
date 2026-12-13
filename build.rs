fn main() {
    println!("cargo:rerun-if-changed=dayward.rc");
    println!("cargo:rerun-if-changed=dayward.manifest");
    println!("cargo:rerun-if-changed=design/icons/dayward-app.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        embed_resource::compile_for_everything("dayward.rc", embed_resource::NONE)
            .manifest_required()
            .expect("embed Dayward icon");
    }
}
