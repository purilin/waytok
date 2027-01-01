use std::{fs, io::BufWriter};

fn main() {
    // Generate the app mark from the same three rings as the navigation icon.
    fs::create_dir_all("icons").unwrap();
    let mut pixels = Vec::<u8>::new();
    for y in -64..64 {
        for x in -64..64 {
            let r = x * x + y * y;
            pixels.extend_from_slice(match r {
                0..=196 | 900..=1444 => &[212, 250, 205, 255],
                1445..=3969 | 197..=899 => &[21, 95, 80, 255],
                _ => &[0, 0, 0, 0],
            })
        }
    }
    let mut bytes = vec![];
    {
        let mut encoder = png::Encoder::new(BufWriter::new(&mut bytes), 128, 128);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder
            .write_header()
            .unwrap()
            .write_image_data(&pixels)
            .unwrap();
    }
    if fs::read("icons/icon.png").ok().as_ref() != Some(&bytes) {
        fs::write("icons/icon.png", bytes).unwrap()
    }
    tauri_build::build()
}
