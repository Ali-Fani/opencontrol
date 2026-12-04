use std::collections::HashMap;
use std::io::Cursor;

use png::{ColorType, Transformations};
use slint::{Image, Rgba8Pixel, SharedPixelBuffer};

#[derive(Default)]
pub struct IconStore {
    cache: HashMap<i64, Option<SharedPixelBuffer<Rgba8Pixel>>>,
}

impl IconStore {
    #[cfg(test)]
    pub fn has_entry(&self, binary_id: i64) -> bool {
        self.cache.contains_key(&binary_id)
    }

    pub fn insert_png(&mut self, binary_id: i64, bytes: Option<&[u8]>) {
        let buf = bytes.and_then(decode_png_rgba);
        self.cache.insert(binary_id, buf);
    }

    pub fn get_image(&self, binary_id: i64) -> Option<Image> {
        self.cache
            .get(&binary_id)
            .and_then(|opt| opt.as_ref())
            .map(|buf| Image::from_rgba8(buf.clone()))
    }
}

pub fn decode_png_rgba(bytes: &[u8]) -> Option<SharedPixelBuffer<Rgba8Pixel>> {
    let mut decoder = png::Decoder::new(Cursor::new(bytes));
    decoder.set_transformations(Transformations::EXPAND | Transformations::ALPHA);
    let mut reader = decoder.read_info().ok()?;
    let mut buf = vec![0u8; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buf).ok()?;
    let raw = &buf[..info.buffer_size()];

    let rgba: Vec<u8> = match info.color_type {
        ColorType::Rgba => raw.to_vec(),
        ColorType::Rgb => raw
            .chunks_exact(3)
            .flat_map(|c| [c[0], c[1], c[2], 255])
            .collect(),
        ColorType::GrayscaleAlpha => raw
            .chunks_exact(2)
            .flat_map(|c| [c[0], c[0], c[0], c[1]])
            .collect(),
        ColorType::Grayscale => raw.iter().flat_map(|&g| [g, g, g, 255]).collect(),
        ColorType::Indexed => return None,
    };

    Some(SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(
        &rgba,
        info.width,
        info.height,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_minimal_rgba_png() {
        let mut out = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut out, 2, 2);
            enc.set_color(ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            let mut writer = enc.write_header().unwrap();
            writer.write_image_data(&[255u8; 16]).unwrap();
        }
        let buf = decode_png_rgba(&out).expect("should decode 2x2 png");
        assert_eq!(buf.width(), 2);
        assert_eq!(buf.height(), 2);

        let mut store = IconStore::default();
        store.insert_png(42, Some(&out));
        assert!(store.has_entry(42));
        assert!(store.get_image(42).is_some());
    }
}
