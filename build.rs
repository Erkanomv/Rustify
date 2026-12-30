fn main() {
    println!("cargo:rerun-if-changed=assets/rustify.ico");
    winresource::WindowsResource::new().set_icon("assets/rustify.ico").compile().expect("icon");
}
