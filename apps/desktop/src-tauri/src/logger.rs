/// Logs a failure the app cannot recover from.
pub fn error(message: &str) {
    eprintln!("[error] {message}");
}

/// Logs a failure the app handled another way, so the reason is not lost.
pub fn warn(message: &str) {
    eprintln!("[warn] {message}");
}
