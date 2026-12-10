//! The command line. Same engine as the window, no window.

fn main() {
    std::process::exit(rustcopy::run_cli(std::env::args().skip(1).collect()));
}
