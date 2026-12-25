//! Writes the declarations of `gpui-shell`'s API and of the `purga` module
//! into the folder given as the argument, so `tsc` checks the script there
//! against them. It opens no window.

use std::error::Error;
use std::path::PathBuf;

use purga_core::host::SystemHost;

fn main() -> Result<(), Box<dyn Error>> {
    let folder = std::env::args_os()
        .nth(1)
        .ok_or("usage: declarations <folder>")?;

    gpui_shell::export_module(purga_app::module(|| SystemHost::new(PathBuf::new())))?;
    gpui_shell::write_type_declarations_with_components(
        folder.as_ref(),
        &gpui_shell::components::components()?,
    )?;

    Ok(())
}
