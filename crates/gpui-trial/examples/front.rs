//! Prints the window in front, for the hidden test session.
fn main() {
    match nervedeck_os::window::foreground() {
        Some(w) => println!("{} \"{}\"", w.app_id, w.title.unwrap_or_default()),
        None => println!("nothing"),
    }
}
