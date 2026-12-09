//! `sketch-installer-helper`: the root part of the Sketch installer. It runs
//! one typed operation per start; see `sketch_installer::helper`.

fn main() -> std::process::ExitCode {
    sketch_installer::helper::main()
}
