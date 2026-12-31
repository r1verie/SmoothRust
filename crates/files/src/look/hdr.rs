//! A display-referred preview only. Never change the floating point source.
use super::Pic;
use std::path::Path;

pub(super) fn supported(p: &Path) -> bool {
    p.extension().and_then(|e| e.to_str()).is_some_and(|e| ["exr", "hdr", "rgbe"].iter().any(|s| e.eq_ignore_ascii_case(s)))
}
fn pixel(r: f32, g: f32, b: f32, a: f32) -> u32 {
    // Reinhard shoulder and approximate display gamma, with premultiplied output.
    let alpha = (a.clamp(0., 1.) * 255.).round() as u32;
    let channel = |v: f32| {
        let v = v.clamp(0., 65504.);
        ((v / (1. + v)).sqrt() * alpha as f32).round() as u32
    };
    (alpha << 24) | (channel(r) << 16) | (channel(g) << 8) | channel(b)
}
fn canvas(w: usize, h: usize, limit: usize) -> Pic {
    let n = w.max(h).max(1);
    let scale = limit.min(n);
    let dim = |x: usize| ((x as u64 * scale as u64 + n as u64 / 2) / n as u64).max(1) as i32;
    let (w, h) = (dim(w), dim(h));
    Pic { w, h, bits: vec![0; (w * h) as usize] }
}
pub(super) fn load(path: &Path, most: i32, go: &dyn Fn() -> bool) -> Option<Pic> {
    use exr::prelude::*;
    use image::{ImageDecoder, codecs::hdr::HdrDecoder};
    let limit = most.clamp(1, 4096) as usize;
    if !go() {
        return None;
    }
    if path.extension()?.eq_ignore_ascii_case("exr") {
        // Write directly to preview resolution, without a full-size float buffer or thread pool.
        let image = read()
            .no_deep_data()
            .largest_resolution_level()
            .rgba_channels(
                move |size, _| (size, canvas(size.width(), size.height(), limit)),
                |(size, p), pos, (r, g, b, a): (f32, f32, f32, f32)| {
                    let x = pos.x() * p.w as usize / size.width();
                    let y = pos.y() * p.h as usize / size.height();
                    if (x * size.width()).div_ceil(p.w as usize) == pos.x() && (y * size.height()).div_ceil(p.h as usize) == pos.y() {
                        p.bits[y * p.w as usize + x] = pixel(r, g, b, a);
                    }
                },
            )
            .first_valid_layer()
            .all_attributes()
            .non_parallel()
            .from_file(path)
            .ok()?;
        return go().then_some(image.layer_data.channel_data.pixels.1);
    }
    let decoder = HdrDecoder::new(std::io::BufReader::new(std::fs::File::open(path).ok()?)).ok()?;
    let (w, h) = decoder.dimensions();
    let bytes = decoder.total_bytes();
    if w == 0 || h == 0 || bytes > 128 * 1024 * 1024 || bytes != w as u64 * h as u64 * 12 {
        return None;
    }
    let mut raw = vec![0; bytes as usize];
    decoder.read_image(&mut raw).ok()?;
    let mut p = canvas(w as usize, h as usize, limit);
    let f = |i: usize| f32::from_ne_bytes(raw[i..i + 4].try_into().unwrap());
    for y in 0..p.h as usize {
        if !go() {
            return None;
        }
        let row = (y * h as usize / p.h as usize) * w as usize;
        for x in 0..p.w as usize {
            let i = (row + x * w as usize / p.w as usize) * 12;
            p.bits[y * p.w as usize + x] = pixel(f(i), f(i + 4), f(i + 8), 1.);
        }
    }
    Some(p)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn previews_both_formats() {
        let base = std::env::temp_dir().join(format!("smooth-test-{}", std::process::id()));
        for ext in ["exr", "hdr"] {
            let path = base.with_extension(ext);
            if ext == "exr" {
                exr::prelude::write_rgb_file(&path, 16, 8, |_, _| (1f32, 0f32, 0f32)).unwrap();
            } else {
                image::codecs::hdr::HdrEncoder::new(std::fs::File::create(&path).unwrap()).encode(&[image::Rgb([1., 0., 0.]); 128], 16, 8).unwrap();
            }
            let pic = load(&path, 8, &|| true);
            std::fs::remove_file(path).unwrap();
            let p = pic.unwrap();
            assert_eq!((p.w, p.h), (8, 4));
            assert!(p.bits.iter().all(|v| v & 0xff00ffff == 0xff000000 && v & 0xff0000 != 0));
        }
    }
}
