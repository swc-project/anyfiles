fn main() {
    // Let plain `cargo build` link the extension module on macOS, where
    // libpython symbols are resolved when the interpreter loads the module.
    pyo3_build_config::add_extension_module_link_args();
}
