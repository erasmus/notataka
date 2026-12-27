fn main() {
    // Needs `glib-compile-resources` (glib2 on Arch, libglib2.0-dev-bin on Debian/Ubuntu).
    let found = std::process::Command::new("glib-compile-resources")
        .arg("--version")
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false);
    if !found {
        panic!(
            "glib-compile-resources not found: install glib2 (Arch) or libglib2.0-dev-bin (Debian/Ubuntu)"
        );
    }
    glib_build_tools::compile_resources(
        &["icons"],
        "icons/icons.gresource.xml",
        "notataka-icons.gresource",
    );
}
