fn main() {
    println!("cargo:rerun-if-changed=dayward.rc");
    println!("cargo:rerun-if-changed=dayward.manifest");
    println!("cargo:rerun-if-changed=design/icons/dayward-app.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let defines = [
            format!("APP_VERSION=\"{}\"", env!("CARGO_PKG_VERSION")),
            format!("APP_MAJOR={}", env!("CARGO_PKG_VERSION_MAJOR")),
            format!("APP_MINOR={}", env!("CARGO_PKG_VERSION_MINOR")),
            format!("APP_PATCH={}", env!("CARGO_PKG_VERSION_PATCH")),
            format!(
                "APP_FLAGS={}",
                if env!("CARGO_PKG_VERSION_PRE").is_empty() {
                    0
                } else {
                    2
                }
            ),
        ];
        embed_resource::compile_for_everything("dayward.rc", &defines)
            .manifest_required()
            .expect("embed Dayward icon");
    }
}
