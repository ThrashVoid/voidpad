fn main() {
    println!("cargo:rerun-if-changed=res/voidpad.rc");
    println!("cargo:rerun-if-changed=res/voidpad.manifest");
    println!("cargo:rerun-if-changed=res/voidpad.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        embed_resource::compile("res/voidpad.rc", embed_resource::NONE).manifest_required().unwrap();
    }
}
