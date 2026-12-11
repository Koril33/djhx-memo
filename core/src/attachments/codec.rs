use image::codecs::{jpeg::JpegEncoder, png::PngEncoder};
use image::imageops::FilterType;
use image::metadata::Orientation;
use image::{DynamicImage, ExtendedColorType, ImageBuffer, ImageEncoder};
use sha2::{Digest, Sha256};
use std::io::{self, Cursor, Write};
use zune_core::{bytestream::ZCursor, colorspace::ColorSpace, options::DecoderOptions};
use zune_jpeg::{JpegDecoder, errors::DecodeErrors};

const MIB: u64 = 1024 * 1024;
const MAX_INPUT: usize = 64 * MIB as usize;
const MAX_OUTPUT: usize = 3 * MIB as usize;
const MAX_PIXELS: u64 = 16_000_000;
const MAX_SIDE: u32 = 16_384;
const MAX_JPEG_SCANS: usize = 64;
const MAX_CONTAINER_RECORDS: usize = 65_536;
const PNG_SIG: &[u8] = b"\x89PNG\r\n\x1a\n";

/// An allowed static image format, identified from bytes, not a file name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImageMime {
    /// `image/jpeg`.
    Jpeg,
    /// `image/png`.
    Png,
}

/// The result of re-encoding pixels; it has not been saved to a profile.
#[derive(Debug, PartialEq, Eq)]
pub struct PreparedImage {
    /// Final JPEG or PNG bytes, without source metadata or trailing bytes.
    pub bytes: Vec<u8>,
    /// SHA-256 of `bytes`, encoded as 64 lowercase hex characters.
    pub digest: String,
    /// Encoded image MIME kind.
    pub mime: ImageMime,
    /// Encoded pixel width after orientation and scaling.
    pub width: u32,
    /// Encoded pixel height after orientation and scaling.
    pub height: u32,
    /// Source had color information that was not converted to sRGB.
    pub may_shift_color: bool,
}

/// Failure category; source paths and decoder internals are not propagated.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImageError {
    /// Only JPEG and PNG are accepted.
    UnsupportedFormat,
    /// PNG animation markers were detected.
    AnimatedUnsupported,
    /// A color mode is not supported by this preparation pipeline.
    UnsupportedColor,
    /// Input exceeds the compressed byte limit.
    InputTooLarge,
    /// Dimensions, codec limits, or the caller's working-set budget were exceeded.
    DecodeBudgetExceeded,
    /// Invalid, truncated, or otherwise undecodable image.
    DecodeFailed,
    /// The final static output cannot fit the effective upload limit.
    OutputTooLarge,
    /// The encoder failed for a reason other than the output limit.
    EncodeFailed,
}

/// Re-encode static JPEG/PNG with orientation, a 2048-pixel longest edge and
/// SHA-256 over the final bytes. The `max_output` is clamped to 3 MiB. The caller
/// owns input I/O, the aggregate working-set reservation, and task scheduling;
/// `working_budget` gates a conservative estimate before pixel allocation, not
/// an operating-system RSS guarantee. This function performs no I/O and does not
/// publish a file or return any profile capability.
///
/// Returns a typed error without partial output on validation or codec failure.
pub fn prepare_image(
    input: &[u8],
    max_output: usize,
    working_budget: u64,
) -> Result<PreparedImage, ImageError> {
    if input.len() > MAX_INPUT {
        return Err(ImageError::InputTooLarge);
    }
    let max_output = max_output.min(MAX_OUTPUT);
    if max_output == 0 {
        return Err(ImageError::OutputTooLarge);
    }
    let (mime, mut pixel_data, orientation, may_shift_color) = if input.starts_with(PNG_SIG) {
        let (image, orientation, warning) = decode_png(input, working_budget)?;
        (ImageMime::Png, image, orientation, warning)
    } else if input.starts_with(b"\xff\xd8") {
        let (image, orientation, warning) = decode_jpeg(input, working_budget)?;
        (ImageMime::Jpeg, image, orientation, warning)
    } else {
        return Err(ImageError::UnsupportedFormat);
    };
    pixel_data.apply_orientation(orientation);

    let stages: &[(u32, u8)] = match mime {
        ImageMime::Jpeg => &[(2048, 82), (2048, 72), (1600, 72), (1280, 62)],
        ImageMime::Png => &[(2048, 0), (1600, 0), (1280, 0)],
    };
    let mut last_attempt = None;
    for &(edge, quality) in stages {
        if pixel_data.width().max(pixel_data.height()) > edge {
            pixel_data = pixel_data.resize(edge, edge, FilterType::Triangle);
        }
        let width = pixel_data.width();
        let height = pixel_data.height();
        if last_attempt == Some((width, height, quality)) {
            continue;
        }
        last_attempt = Some((width, height, quality));
        if let Some(bytes) = encode(&pixel_data, mime, quality, max_output)? {
            let digest = format!("{:x}", Sha256::digest(&bytes));
            return Ok(PreparedImage {
                bytes,
                digest,
                mime,
                width,
                height,
                may_shift_color,
            });
        }
    }
    Err(ImageError::OutputTooLarge)
}

pub(super) fn validate_received_image(
    input: &[u8],
    mime: &str,
    dimensions: (u32, u32),
) -> Result<(), ImageError> {
    if input.is_empty() || input.len() > MAX_OUTPUT || dimensions.0.max(dimensions.1) > 2048 {
        return Err(ImageError::DecodeBudgetExceeded);
    }
    let (pixels, orientation, _) = match mime {
        "image/png" if input.starts_with(PNG_SIG) => decode_png(input, 144 * MIB)?,
        "image/jpeg" if input.starts_with(b"\xff\xd8") => decode_jpeg(input, 144 * MIB)?,
        _ => return Err(ImageError::UnsupportedFormat),
    };
    if orientation != Orientation::NoTransforms || (pixels.width(), pixels.height()) != dimensions {
        return Err(ImageError::DecodeFailed);
    }
    Ok(())
}

// Archives verify the stored encoding and declared dimensions without
// decoding pixels or allocating a full decompression buffer.
pub(crate) fn archive_image_header(input: &[u8], mime: &str, dimensions: (u32, u32)) -> bool {
    if input.is_empty()
        || input.len() > MAX_OUTPUT
        || !(1..=2048).contains(&dimensions.0)
        || !(1..=2048).contains(&dimensions.1)
    {
        return false;
    }
    match mime {
        "image/png" if input.starts_with(PNG_SIG) => input.get(8..33).is_some_and(|header| {
            be32(&header[..4]) == 13
                && &header[4..8] == b"IHDR"
                && (be32(&header[8..12]), be32(&header[12..16])) == dimensions
                && archive_png_chunks(&input[33..])
        }),
        "image/jpeg" if input.starts_with(b"\xff\xd8") => {
            let Ok((primary, _)) = jpeg_primary(input) else {
                return false;
            };
            if primary.len() != input.len() {
                return false;
            }
            let options = DecoderOptions::default()
                .set_strict_mode(true)
                .set_max_width(2048)
                .set_max_height(2048)
                .jpeg_set_max_scans(MAX_JPEG_SCANS);
            let mut decoder = JpegDecoder::new_with_options(ZCursor::new(primary), options);
            decoder.decode_headers().is_ok()
                && decoder.info().is_some_and(|info| {
                    (u32::from(info.width), u32::from(info.height)) == dimensions
                })
        }
        _ => false,
    }
}

// Stored attachments are static images without arbitrary or compressed
// metadata. Keep only the bounded structural chunks used by our encoders
// and accepted for server attachments.
fn archive_png_chunks(mut chunks: &[u8]) -> bool {
    let mut image_bytes = false;
    for _ in 0..MAX_CONTAINER_RECORDS {
        let Some(head) = chunks.get(..12) else {
            return false;
        };
        let n = be32(head) as usize;
        if n > chunks.len() - 12 {
            return false;
        }
        let remaining = &chunks[12 + n..];
        match &head[4..8] {
            b"IDAT" => image_bytes |= n != 0,
            b"IEND" => return image_bytes && n == 0 && remaining.is_empty(),
            b"PLTE" | b"tRNS" | b"sRGB" | b"gAMA" | b"cHRM" if !image_bytes => (),
            _ => return false,
        }
        chunks = remaining;
    }
    false
}

fn check_budget(
    width: u32,
    height: u32,
    compressed: usize,
    available: u64,
) -> Result<(), ImageError> {
    let (w, h) = (u64::from(width), u64::from(height));
    if width == 0 || height == 0 {
        return Err(ImageError::DecodeFailed);
    }
    // Padded dimensions cover block buffers in progressive JPEG, not just
    // visible RGBA output. Coefficients, color conversion and resizing need room.
    if width.max(height) > MAX_SIDE || w * h > MAX_PIXELS {
        return Err(ImageError::DecodeBudgetExceeded);
    }
    let estimate =
        32 * MIB + (compressed as u64 * 2) + w.next_multiple_of(32) * h.next_multiple_of(32) * 32;
    if estimate > available {
        return Err(ImageError::DecodeBudgetExceeded);
    }
    Ok(())
}

type Decoded = (DynamicImage, Orientation, bool);

fn decode_png(input: &[u8], budget: u64) -> Result<Decoded, ImageError> {
    let header = input.get(8..33).ok_or(ImageError::DecodeFailed)?;
    if be32(&header[..4]) != 13 || &header[4..8] != b"IHDR" {
        return Err(ImageError::DecodeFailed);
    }
    let (width, height) = (be32(&header[8..12]), be32(&header[12..16]));
    check_budget(width, height, input.len(), budget)?;
    let warning = scan_png(&input[8..])?;
    let mut decoder = png::Decoder::new_with_limits(
        Cursor::new(input),
        png::Limits {
            bytes: 16 * MIB as usize,
        },
    );
    // We're re-encoding pixels. Do not decompress user text or ICC metadata
    // that is going to be discarded. A color fallback is reported separately.
    decoder.set_ignore_text_chunk(true);
    decoder.set_ignore_iccp_chunk(true);
    decoder.ignore_checksums(false);
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().map_err(png_error)?;
    let orientation = reader
        .info()
        .exif_metadata
        .as_deref()
        .and_then(Orientation::from_exif_chunk)
        .unwrap_or(Orientation::NoTransforms);
    let size = reader
        .output_buffer_size()
        .ok_or(ImageError::DecodeBudgetExceeded)?;
    if size as u64 > u64::from(width) * u64::from(height) * 4 {
        return Err(ImageError::DecodeBudgetExceeded);
    }
    let mut pixels = vec![0; size];
    let info = reader.next_frame(&mut pixels).map_err(png_error)?;
    reader.finish().map_err(png_error)?;
    if (info.width, info.height) != (width, height) || size != info.buffer_size() {
        return Err(ImageError::DecodeFailed);
    }
    let image = match info.color_type {
        png::ColorType::Grayscale => {
            ImageBuffer::from_raw(width, height, pixels).map(DynamicImage::ImageLuma8)
        }
        png::ColorType::GrayscaleAlpha => {
            ImageBuffer::from_raw(width, height, pixels).map(DynamicImage::ImageLumaA8)
        }
        png::ColorType::Rgb => {
            ImageBuffer::from_raw(width, height, pixels).map(DynamicImage::ImageRgb8)
        }
        png::ColorType::Rgba => {
            ImageBuffer::from_raw(width, height, pixels).map(DynamicImage::ImageRgba8)
        }
        png::ColorType::Indexed => return Err(ImageError::DecodeFailed),
    }
    .ok_or(ImageError::DecodeFailed)?;
    Ok((image, orientation, warning))
}

fn be32(bytes: &[u8]) -> u32 {
    u32::from_be_bytes(bytes[..4].try_into().expect("fixed-length field"))
}

fn scan_png(mut chunks: &[u8]) -> Result<bool, ImageError> {
    let mut srgb = false;
    let mut other_description = false;
    let mut icc = false;
    for _ in 0..MAX_CONTAINER_RECORDS {
        let head = chunks.get(..8).ok_or(ImageError::DecodeFailed)?;
        let n = be32(head) as usize;
        if n > chunks.len().saturating_sub(12) || chunks.len() < 12 {
            return Err(ImageError::DecodeFailed);
        }
        let data = &chunks[8..8 + n];
        chunks = &chunks[12 + n..];
        match &head[4..8] {
            b"acTL" | b"fcTL" | b"fdAT" => return Err(ImageError::AnimatedUnsupported),
            b"iCCP" => icc = true,
            b"sRGB" => srgb = true,
            b"gAMA" | b"cHRM" => other_description = true,
            b"cICP" | b"mDCV" | b"cLLI" => return Err(ImageError::UnsupportedColor),
            b"IEND" if data.is_empty() && chunks.is_empty() => {
                return Ok(icc || (other_description && !srgb));
            }
            b"IEND" => return Err(ImageError::DecodeFailed),
            _ => {}
        }
    }
    Err(ImageError::DecodeBudgetExceeded)
}

fn png_error(err: png::DecodingError) -> ImageError {
    match err {
        png::DecodingError::LimitsExceeded => ImageError::DecodeBudgetExceeded,
        _ => ImageError::DecodeFailed,
    }
}

fn decode_jpeg(input: &[u8], budget: u64) -> Result<Decoded, ImageError> {
    let (primary, warning) = jpeg_primary(input)?;
    let options = DecoderOptions::default()
        .set_strict_mode(true)
        .set_max_width(MAX_SIDE as usize)
        .set_max_height(MAX_SIDE as usize)
        .jpeg_set_max_scans(MAX_JPEG_SCANS)
        .jpeg_set_out_colorspace(ColorSpace::RGB);
    let mut decoder = JpegDecoder::new_with_options(ZCursor::new(primary), options);
    decoder.decode_headers().map_err(jpeg_error)?;
    let info = decoder.info().ok_or(ImageError::DecodeFailed)?;
    let (width, height) = (u32::from(info.width), u32::from(info.height));
    check_budget(width, height, input.len(), budget)?;
    if !matches!(
        decoder.input_colorspace(),
        Some(ColorSpace::RGB | ColorSpace::YCbCr | ColorSpace::Luma)
    ) {
        return Err(ImageError::UnsupportedColor);
    }
    let orientation = decoder
        .exif()
        .and_then(|exif| Orientation::from_exif_chunk(exif))
        .unwrap_or(Orientation::NoTransforms);
    let size = decoder
        .output_buffer_size()
        .ok_or(ImageError::DecodeBudgetExceeded)?;
    let pixels_per_frame = width as usize * height as usize;
    if size != pixels_per_frame && size != pixels_per_frame * 3 {
        return Err(ImageError::DecodeFailed);
    }
    let mut pixels = vec![0; size];
    decoder.decode_into(&mut pixels).map_err(jpeg_error)?;
    let image = if size == pixels_per_frame {
        ImageBuffer::from_raw(width, height, pixels).map(DynamicImage::ImageLuma8)
    } else {
        ImageBuffer::from_raw(width, height, pixels).map(DynamicImage::ImageRgb8)
    }
    .ok_or(ImageError::DecodeFailed)?;
    Ok((image, orientation, warning))
}

// Bound work on headers and distinguish a truncated primary image from legal
// attached data (e.g. motion-photo video after the first EOI). The actual image
// validity is enforced by the strict decoder, never by this marker walk alone.
fn jpeg_primary(input: &[u8]) -> Result<(&[u8], bool), ImageError> {
    let mut i = 2;
    let mut scans = 0;
    let mut records = 0;
    let mut entropy = false;
    let mut icc = false;
    while let Some(&byte) = input.get(i) {
        if byte != 0xff {
            if !entropy {
                return Err(ImageError::DecodeFailed);
            }
            i += 1;
            continue;
        }
        while input.get(i) == Some(&0xff) {
            i += 1;
        }
        let marker = *input.get(i).ok_or(ImageError::DecodeFailed)?;
        i += 1;
        if entropy && (marker == 0 || (0xd0..=0xd7).contains(&marker)) {
            continue;
        }
        entropy = false;
        records += 1;
        if records > MAX_CONTAINER_RECORDS {
            return Err(ImageError::DecodeBudgetExceeded);
        }
        match marker {
            0xd9 if scans > 0 => return Ok((&input[..i], icc)),
            0xd8 | 0xd9 | 0xd0..=0xd7 | 0 => return Err(ImageError::DecodeFailed),
            _ => {}
        }
        let len = usize::from(u16::from_be_bytes(
            input
                .get(i..i + 2)
                .ok_or(ImageError::DecodeFailed)?
                .try_into()
                .expect("length field"),
        ));
        if len < 2 || len > input.len() - i {
            return Err(ImageError::DecodeFailed);
        }
        if marker == 0xe2 && input[i + 2..i + len].starts_with(b"ICC_PROFILE\0") {
            icc = true;
        }
        if marker == 0xda {
            scans += 1;
            if scans > MAX_JPEG_SCANS {
                return Err(ImageError::DecodeBudgetExceeded);
            }
            entropy = true;
        }
        i += len;
    }
    Err(ImageError::DecodeFailed)
}

fn jpeg_error(err: DecodeErrors) -> ImageError {
    match err {
        DecodeErrors::LargeDimensions(_) => ImageError::DecodeBudgetExceeded,
        _ => ImageError::DecodeFailed,
    }
}

struct LimitedOutput {
    bytes: Vec<u8>,
    max: usize,
    overflow: bool,
}

impl Write for LimitedOutput {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if buf.len() > self.max - self.bytes.len() {
            self.overflow = true;
            return Err(io::Error::other("encoded image exceeds output limit"));
        }
        self.bytes.extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn encode(
    image: &DynamicImage,
    mime: ImageMime,
    quality: u8,
    max: usize,
) -> Result<Option<Vec<u8>>, ImageError> {
    let mut out = LimitedOutput {
        bytes: Vec::new(),
        max,
        overflow: false,
    };
    let result = match mime {
        ImageMime::Jpeg => JpegEncoder::new_with_quality(&mut out, quality).encode_image(image),
        ImageMime::Png => PngEncoder::new(&mut out).write_image(
            image.as_bytes(),
            image.width(),
            image.height(),
            ExtendedColorType::from(image.color()),
        ),
    };
    if out.overflow {
        return Ok(None);
    }
    result.map_err(|_| ImageError::EncodeFailed)?;
    Ok(Some(out.bytes))
}

#[cfg(test)]
mod tests;
