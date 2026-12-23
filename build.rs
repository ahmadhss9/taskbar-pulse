fn main() {
    println!("cargo:rerun-if-changed=assets/taskbar-music.rc");
    println!("cargo:rerun-if-changed=assets/taskbar-music.ico");
    println!("cargo:rerun-if-changed=assets/taskbar-music.manifest");
    embed_resource::compile("assets/taskbar-music.rc", embed_resource::NONE)
        .manifest_required()
        .expect("compile Taskbar Music resources");
}
