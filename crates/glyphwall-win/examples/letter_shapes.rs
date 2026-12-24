//! Prints the table in `glyphwall-core/src/shapes.rs`: how much ink each printable ASCII character
//! puts into the 2x4 parts of its cell, measured with the font the daemon uses.
//!
//! cargo run -p glyphwall-win --example letter_shapes

use glyphwall_win::font;

const W: usize = 32;
const H: usize = 64;

fn main() {
    let mut raster = font::rasterizer();
    for ch in ' '..='~' {
        let mut cell = vec![0u8; W * H];
        raster(ch, W as u16, H as u16, &mut cell);
        let parts: [u32; 8] = std::array::from_fn(|i| {
            let (x0, y0) = (i % 2 * W / 2, i / 2 * H / 4);
            let ink: u32 = (0..W * H / 8)
                .map(|p| cell[(y0 + p / (W / 2)) * W + x0 + p % (W / 2)] as u32)
                .sum();
            ink / (W * H / 8) as u32
        });
        println!("    {parts:?}, // {ch}");
    }
}
