//! `cargo run --release -p nervedeck-icons --example measure -- <image>`: size and time of one image.
fn main() {
    let path = std::env::args().nth(1).expect("an image path");
    let bytes = std::fs::read(&path).unwrap();
    let t = std::time::Instant::now();
    let a = nervedeck_icons::decode(&bytes).unwrap();
    let png = a.encode_png();
    println!("{path}: {} B in → {} frames {:?} → atlas {} B, {:?}", bytes.len(), a.frames.len(), a.size(), png.len(), t.elapsed());
}
