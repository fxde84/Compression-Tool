use fast_image_resize::{
    FilterType, PixelType, ResizeAlg, ResizeOptions, Resizer, create_srgb_mapper, images::Image,
};
use std::{env, error::Error, fs, path::Path};

// Matches resize_pixels' no-ICC, untagged RGBA8 path. Only the convolution kernel changes.
fn main() -> Result<(), Box<dyn Error>> {
    let path = env::args()
        .nth(1)
        .ok_or("Pass a directory containing input.rgba")?;
    let dir = Path::new(&path);
    let source = fs::read(dir.join("input.rgba"))?;
    assert_eq!(source.len(), 512 * 512 * 4);
    let input = Image::from_vec_u8(512, 512, source, PixelType::U8x4)?;
    let mapper = create_srgb_mapper();
    let mut linear = Image::new(512, 512, PixelType::U16x4);
    mapper.forward_map(&input, &mut linear)?;
    for (name, kernel) in [
        ("bilinear", FilterType::Bilinear),
        ("lanczos3", FilterType::Lanczos3),
    ] {
        let mut filtered = Image::new(64, 64, PixelType::U16x4);
        let settings = ResizeOptions::new()
            .resize_alg(ResizeAlg::Convolution(kernel))
            .use_alpha(true);
        Resizer::new().resize(&linear, &mut filtered, &settings)?;
        let mut output = Image::new(64, 64, PixelType::U8x4);
        mapper.backward_map(&filtered, &mut output)?;
        for pixel in output.buffer_mut().chunks_exact_mut(4) {
            if pixel[3] == 0 {
                pixel[..3].fill(0);
            }
        }
        fs::write(dir.join(format!("{name}.rgba")), output.buffer())?;
    }
    Ok(())
}
