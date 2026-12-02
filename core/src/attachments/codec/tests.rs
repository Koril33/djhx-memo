use super::*;

const BUDGET: u64 = 192 * MIB;

fn exif(orientation: u8) -> Vec<u8> {
    // Little-endian TIFF header and one IFD0 SHORT: Orientation.
    let mut data = b"II\x2a\x00\x08\x00\x00\x00\x01\x00\x12\x01\x03\x00\x01\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00".to_vec();
    data[18] = orientation;
    data
}

fn rgba_png(pixels: &[u8], orient: u8) -> Vec<u8> {
    let mut input = Vec::new();
    let mut encoder = PngEncoder::new(&mut input);
    encoder.set_exif_metadata(exif(orient)).unwrap();
    encoder
        .write_image(pixels, 2, 3, ExtendedColorType::Rgba8)
        .unwrap();
    input
}

#[test]
fn png_applies_all_orientations_without_preserving_metadata() {
    let colors: Vec<u8> = (1..=6).flat_map(|i| [i, 127, 0, 42]).collect();
    for (i, expected) in [
        [1, 2, 3, 4, 5, 6],
        [2, 1, 4, 3, 6, 5],
        [6, 5, 4, 3, 2, 1],
        [5, 6, 3, 4, 1, 2],
        [1, 3, 5, 2, 4, 6],
        [5, 3, 1, 6, 4, 2],
        [6, 4, 2, 5, 3, 1],
        [2, 4, 6, 1, 3, 5],
    ]
    .into_iter()
    .enumerate()
    {
        let input = rgba_png(&colors, (i + 1) as u8);
        let output = prepare_image(&input, MAX_OUTPUT, BUDGET).unwrap();
        assert_eq!(
            output.digest,
            format!("{:x}", Sha256::digest(&output.bytes))
        );
        assert_eq!(
            (output.width, output.height),
            if i < 4 { (2, 3) } else { (3, 2) }
        );
        assert_eq!(output.mime, ImageMime::Png);
        let mut reader = png::Decoder::new(Cursor::new(output.bytes))
            .read_info()
            .unwrap();
        assert!(reader.info().exif_metadata.is_none());
        let mut pixels = [0; 24];
        reader.next_frame(&mut pixels).unwrap();
        let (rgba, remainder) = pixels.as_chunks::<4>();
        assert!(remainder.is_empty());
        assert_eq!(
            rgba.iter().map(|p| p[0]).collect::<Vec<_>>(),
            expected,
            "orientation {}",
            i + 1
        );
        assert!(rgba.iter().all(|p| p[3] == 42));
    }
}

#[test]
fn png_color_key_transparency_survives_and_source_text_is_removed() {
    let mut input = Vec::new();
    let mut encoder = png::Encoder::new(&mut input, 2, 1);
    encoder.set_color(png::ColorType::Indexed);
    encoder.set_palette([255, 0, 0, 0, 255, 0].to_vec());
    encoder.set_trns([0, 255].to_vec());
    encoder
        .add_text_chunk("Comment".into(), "synthetic source metadata".into())
        .unwrap();
    encoder
        .write_header()
        .unwrap()
        .write_image_data(&[0, 1])
        .unwrap();
    let output = prepare_image(&input, MAX_OUTPUT, BUDGET).unwrap();
    let mut reader = png::Decoder::new(Cursor::new(output.bytes))
        .read_info()
        .unwrap();
    assert!(reader.info().uncompressed_latin1_text.is_empty());
    let mut pixels = [0; 8];
    assert_eq!(
        reader.next_frame(&mut pixels).unwrap().color_type,
        png::ColorType::Rgba
    );
    assert_eq!([pixels[3], pixels[7]], [0, 255]);
}

#[test]
fn jpeg_resizes_orients_and_discards_app_metadata_and_trailer() {
    let mut input = Vec::new();
    let mut encoder = JpegEncoder::new_with_quality(&mut input, 85);
    encoder.set_exif_metadata(exif(6)).unwrap();
    encoder
        .encode(&vec![128; 2100 * 8 * 3], 2100, 8, ExtendedColorType::Rgb8)
        .unwrap();
    input.extend_from_slice(b"synthetic motion photo trailer");
    let output = prepare_image(&input, MAX_OUTPUT, BUDGET).unwrap();
    assert_eq!(output.mime, ImageMime::Jpeg);
    assert_eq!((output.width, output.height), (8, 2048));
    assert_eq!(
        jpeg_primary(&output.bytes).unwrap().0.len(),
        output.bytes.len()
    );
    let mut decoder = JpegDecoder::new(ZCursor::new(&output.bytes));
    decoder.decode_headers().unwrap();
    assert!(decoder.exif().is_none());
    assert_eq!(
        output.digest,
        format!("{:x}", Sha256::digest(&output.bytes))
    );
    // Corrupted envelope after the SOS marker is not silently accepted.
    let cut = jpeg_primary(&input).unwrap().0.len() - 2;
    assert_eq!(
        prepare_image(&input[..cut], MAX_OUTPUT, BUDGET),
        Err(ImageError::DecodeFailed)
    );
}

#[test]
fn rejects_animation_even_under_static_png_signature() {
    let mut input = Vec::new();
    let mut encoder = png::Encoder::new(&mut input, 2, 2);
    encoder.set_animated(1, 0).unwrap();
    encoder
        .write_header()
        .unwrap()
        .write_image_data(&[0; 4])
        .unwrap();
    assert_eq!(
        prepare_image(&input, MAX_OUTPUT, BUDGET),
        Err(ImageError::AnimatedUnsupported)
    );
}

#[test]
fn limits_fail_closed_and_no_format_is_inferred_from_a_name() {
    assert_eq!(
        prepare_image(b"GIF89a", MAX_OUTPUT, BUDGET),
        Err(ImageError::UnsupportedFormat)
    );
    let mut image = rgba_png(&[8; 24], 1);
    assert_eq!(
        prepare_image(&image, 1, BUDGET),
        Err(ImageError::OutputTooLarge)
    );
    assert_eq!(
        prepare_image(&image, MAX_OUTPUT, MIB),
        Err(ImageError::DecodeBudgetExceeded)
    );
    image[16..20].copy_from_slice(&16_385_u32.to_be_bytes());
    assert_eq!(
        prepare_image(&image, MAX_OUTPUT, BUDGET),
        Err(ImageError::DecodeBudgetExceeded)
    );
    let mut image = rgba_png(&[8; 24], 1);
    image.push(0);
    assert_eq!(
        prepare_image(&image, MAX_OUTPUT, BUDGET),
        Err(ImageError::DecodeFailed)
    );
}
