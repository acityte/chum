//! Gives `chum.exe` its icon, and its name and version in Windows.

fn main() {
    println!("cargo:rerun-if-changed=assets/chum.ico");
    let mut resource = winresource::WindowsResource::new();
    resource.set_icon("assets/chum.ico");
    // Task Manager shows the description as the name.
    resource.set("FileDescription", "Chum");
    resource.set("ProductName", "Chum");
    resource.set("LegalCopyright", "Copyright (c) 2026 acityte");
    resource.compile().expect("needs the Windows SDK");
}
