//! Native process entrypoint for the `nodh` desktop application.

use nodh_desktop_lib::logger;

fn main() {
    if let Err(error) = nodh_desktop_lib::run() {
        logger::error(&format!("desktop application stopped: {error}"));
        std::process::exit(1);
    }
}
