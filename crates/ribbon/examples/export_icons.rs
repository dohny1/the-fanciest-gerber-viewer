//! Writes every icon as the app draws it, plus `icons.json`, for the `ribbon-design` checker:
//! `cargo run -p ribbon --example export_icons -- <folder>`

use eframe::egui::Color32;
use ribbon::{Icon, icons, theme};
use std::io::BufWriter;

fn main() {
    let dir = std::path::PathBuf::from(std::env::args().nth(1).expect("output folder"));
    std::fs::create_dir_all(&dir).expect("output folder");
    let hex = |c: Color32| format!("#{:02x}{:02x}{:02x}", c.r(), c.g(), c.b());
    let mut list = Vec::new();
    for dark in [true, false] {
        let pal = theme::palette(dark);
        let all = Icon::ALL.map(|i| (i, false)).into_iter().chain([(Icon::Layers, true), (Icon::Open, true), (Icon::Folder, true)]);
        for (icon, mark) in all {
            let name = format!("{icon:?}{}", if mark { "+mark" } else { "" });
            for size in [24, 16] {
                let accent = if size == 24 { pal.tone(icon.hue()) } else { pal.small_tone(icon.hue()) };
                for scale in [1.0, 1.25, 1.5, 2.0] {
                    let px = (size as f32 * scale).round() as usize;
                    let mode = if dark { "dark" } else { "light" };
                    let file = format!("{name}-{size}@{scale}-{mode}.png");
                    let img = icons::image(icon, mark, px, scale, pal.icon, accent);
                    let bytes: Vec<u8> = img.pixels.iter().flat_map(|c| c.to_srgba_unmultiplied()).collect();
                    let f = std::fs::File::create(dir.join(&file)).expect("icon file");
                    let [w, h] = img.size;
                    let mut e = png::Encoder::new(BufWriter::new(f), w as u32, h as u32);
                    e.set_color(png::ColorType::Rgba);
                    e.write_header().and_then(|mut w| w.write_image_data(&bytes)).expect("icon file");
                    list.push(format!(
                        "{{\"name\": \"{name}\", \"file\": \"{file}\", \"size\": {size}, \"scale\": {scale}, \"theme\": \"{mode}\", \"background\": \"{}\", \"colors\": [\"{}\", \"{}\"]}}",
                        hex(pal.bar), hex(pal.icon), hex(accent)
                    ));
                }
            }
        }
    }
    std::fs::write(dir.join("icons.json"), format!("[\n{}\n]\n", list.join(",\n"))).expect("icons.json");
}
