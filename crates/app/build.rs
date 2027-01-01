fn main() {
    println!("cargo:rerun-if-changed=assets/marker.rc");
    println!("cargo:rerun-if-changed=assets/marker.ico");
    embed_resource::compile("assets/marker.rc", embed_resource::NONE)
        .manifest_required()
        .unwrap();
}
