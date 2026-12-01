//! Generate synthetic output samples consumed by Go envelope conformance tests.

use base64::{Engine, engine::general_purpose::STANDARD};
use djhx_memo_core::attachments::prepare_image;
use image::{
    ExtendedColorType, ImageEncoder,
    codecs::{jpeg::JpegEncoder, png::PngEncoder},
};
use serde_json::json;

fn main() {
    let rgb = [
        255, 0, 9, 0, 250, 25, 20, 0, 255, 55, 60, 65, 90, 0, 30, 0, 0, 0,
    ];
    let rgba: Vec<_> = rgb
        .as_chunks::<3>()
        .0
        .iter()
        .enumerate()
        .flat_map(|(i, p)| [p[0], p[1], p[2], (i * 51) as u8])
        .collect();
    let mut jpg = Vec::new();
    JpegEncoder::new_with_quality(&mut jpg, 90)
        .encode(&rgb, 2, 3, ExtendedColorType::Rgb8)
        .unwrap();
    let mut png = Vec::new();
    PngEncoder::new(&mut png)
        .write_image(&rgba, 2, 3, ExtendedColorType::Rgba8)
        .unwrap();
    let cases: Vec<_> = [
        ("core-png-rgba", "image/png", png),
        ("core-jpeg-rgb", "image/jpeg", jpg),
    ]
    .into_iter()
    .map(|(id, mime, input)| {
        let output = prepare_image(&input, 3 * 1024 * 1024, 192 * 1024 * 1024).unwrap();
        json!({
            "id": id, "mime": mime, "bytes_base64": STANDARD.encode(output.bytes),
            "sha256": output.digest, "width": output.width, "height": output.height,
        })
    })
    .collect();
    println!(
        "{}",
        serde_json::to_string_pretty(&json!({"fixture_version": 1, "cases": cases})).unwrap()
    );
}
