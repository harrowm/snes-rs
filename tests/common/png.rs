//! Reading reference screenshots.

/// A decoded PNG as `0xFFRRGGBB` pixels.
pub struct Image {
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<u32>,
}

pub fn load(path: &std::path::Path) -> Option<Image> {
    let bytes = std::fs::read(path).ok()?;
    let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::EXPAND);
    let mut reader = decoder.read_info().ok()?;
    let mut buf = vec![0; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buf).ok()?;
    let channels = match info.color_type {
        png::ColorType::Rgb => 3,
        png::ColorType::Rgba => 4,
        png::ColorType::Grayscale => 1,
        png::ColorType::GrayscaleAlpha => 2,
        png::ColorType::Indexed => return None,
    };
    let (width, height) = (info.width as usize, info.height as usize);
    let pixels = (0..width * height)
        .map(|i| {
            let p = &buf[i * channels..];
            let (r, g, b) = if channels >= 3 {
                (p[0], p[1], p[2])
            } else {
                (p[0], p[0], p[0])
            };
            0xFF00_0000 | u32::from(r) << 16 | u32::from(g) << 8 | u32::from(b)
        })
        .collect();
    Some(Image {
        width,
        height,
        pixels,
    })
}

/// The fraction of pixels whose channels are all within `tolerance` of each other.
pub fn similarity(a: &[u32], b: &[u32], tolerance: i32) -> f64 {
    assert_eq!(a.len(), b.len());
    let close = |x: u32, y: u32| {
        [16, 8, 0]
            .iter()
            .all(|&s| ((x >> s & 255) as i32 - (y >> s & 255) as i32).abs() <= tolerance)
    };
    a.iter().zip(b).filter(|&(&x, &y)| close(x, y)).count() as f64 / a.len() as f64
}
