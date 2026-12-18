//! Only decoded image formats ever reach the system clipboard. No file name,
//! URI, note text or WebView selection is passed to the native clipboard.
use super::{Preview, actions};
use djhx_memo_core::attachments::LocalImage;
use image::{ImageFormat, RgbaImage};
use tauri::{Manager, WebviewWindow};

const FAILED: &str = "ATTACHMENT_COPY_FAILED";

fn decode(image: &LocalImage) -> Result<RgbaImage, &'static str> {
    let format = match image.mime.as_str() {
        "image/png" => ImageFormat::Png,
        "image/jpeg" => ImageFormat::Jpeg,
        _ => return Err(FAILED),
    };
    let mut reader = image::ImageReader::with_format(std::io::Cursor::new(&image.bytes), format);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(2048);
    limits.max_image_height = Some(2048);
    reader.limits(limits);
    let decoded = reader.decode().map_err(|_| FAILED)?;
    if (decoded.width(), decoded.height()) != (image.width, image.height) {
        return Err(FAILED);
    }
    Ok(decoded.into_rgba8())
}

pub(super) fn copy(
    window: &WebviewWindow,
    serial: u64,
    image: LocalImage,
) -> Result<(), &'static str> {
    let pixels = decode(&image)?;
    let (send, receive) = std::sync::mpsc::sync_channel(1);
    let owner = window.clone();
    window
        .run_on_main_thread(move || {
            let result = actions::check(&owner.state::<Preview>(), serial)
                .and_then(|_| publish(&owner, pixels, image));
            let _ = send.send(result);
        })
        .map_err(|_| FAILED)?;
    receive.recv().map_err(|_| FAILED)?
}

#[cfg(target_os = "linux")]
fn publish(_: &WebviewWindow, pixels: RgbaImage, _: LocalImage) -> Result<(), &'static str> {
    use gtk::gdk_pixbuf::{Colorspace, Pixbuf};
    let width = pixels.width() as i32;
    let height = pixels.height() as i32;
    let pixbuf = Pixbuf::from_mut_slice(
        pixels.into_raw(),
        Colorspace::Rgb,
        true,
        8,
        width,
        height,
        width * 4,
    );
    let clipboard = gtk::Clipboard::get(&gtk::gdk::SELECTION_CLIPBOARD);
    clipboard.set_image(&pixbuf);
    Ok(())
}

#[cfg(not(any(windows, target_os = "linux")))]
fn publish(_: &WebviewWindow, _: RgbaImage, _: LocalImage) -> Result<(), &'static str> {
    Err(FAILED)
}

#[cfg(windows)]
use win32::publish;

#[cfg(windows)]
mod win32 {
    use super::*;
    use windows_sys::Win32::Foundation::{GlobalFree, HGLOBAL};
    use windows_sys::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
    };
    use windows_sys::Win32::System::Memory::{
        GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock,
    };
    use windows_sys::core::w;

    // Windows expects a movable global handle. On successful SetClipboardData
    // ownership transfers to the OS. Failure paths retain and free it here.
    struct Block(HGLOBAL);

    impl Drop for Block {
        fn drop(&mut self) {
            // SAFETY: we have unique ownership until submission succeeds.
            unsafe {
                GlobalFree(self.0);
            }
        }
    }

    impl Block {
        fn new(bytes: &[u8]) -> Result<Self, &'static str> {
            // SAFETY: the handle is locked for the copy and allocated for exactly bytes.len().
            unsafe {
                let handle = GlobalAlloc(GMEM_MOVEABLE, bytes.len());
                if handle.is_null() {
                    return Err(FAILED);
                }
                let block = Self(handle);
                let buffer = GlobalLock(handle);
                if buffer.is_null() {
                    return Err(FAILED);
                }
                std::ptr::copy_nonoverlapping(bytes.as_ptr(), buffer.cast(), bytes.len());
                GlobalUnlock(handle);
                Ok(block)
            }
        }

        fn set(self, format: u32) -> bool {
            // SAFETY: the caller has opened the clipboard and this handle is unlocked.
            if format == 0 || unsafe { SetClipboardData(format, self.0) }.is_null() {
                return false;
            }
            std::mem::forget(self);
            true
        }
    }

    fn dib(pixels: RgbaImage) -> Vec<u8> {
        // BITMAPV5HEADER, negative height for top-down BGRA with explicit alpha.
        let mut data = vec![0; 124];
        for (offset, value) in [
            (0, 124u32),
            (4, pixels.width()),
            (8, (-(pixels.height() as i32)) as u32),
            (12, 1 | (32 << 16)),
            (16, 3),
            (20, pixels.len() as u32),
            (40, 0x00ff0000),
            (44, 0x0000ff00),
            (48, 0x000000ff),
            (52, 0xff000000),
            (56, 0x73524742),
            (108, 4),
        ] {
            data[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
        }
        let mut bgra = pixels.into_raw();
        for pixel in bgra.as_chunks_mut::<4>().0 {
            pixel.swap(0, 2);
        }
        data.extend(bgra);
        data
    }

    pub(super) fn publish(
        owner: &WebviewWindow,
        pixels: RgbaImage,
        image: LocalImage,
    ) -> Result<(), &'static str> {
        const CF_DIBV5: u32 = 17;
        let hwnd = owner.hwnd().map_err(|_| FAILED)?;
        let bitmap = Block::new(&dib(pixels))?;
        // PNG-capable consumers prefer the original lossless alpha channel.
        let png = (image.mime == "image/png")
            .then(|| Block::new(&image.bytes))
            .transpose()?;
        // SAFETY: this runs on the owner window thread. Every successful Open
        // is matched by Close, including when either representation fails.
        unsafe {
            if OpenClipboard(hwnd.0) == 0 {
                return Err(FAILED);
            }
            let mut success = false;
            if EmptyClipboard() != 0 {
                if let Some(png) = png {
                    success = png.set(RegisterClipboardFormatW(w!("PNG")));
                }
                success |= bitmap.set(CF_DIBV5);
            }
            if CloseClipboard() == 0 || !success {
                return Err(FAILED);
            }
        }
        Ok(())
    }

    #[test]
    fn bitmap_rows_are_top_down_with_alpha() {
        let pixels = RgbaImage::from_raw(1, 2, vec![9, 10, 11, 12, 99, 101, 103, 0]).unwrap();
        let data = dib(pixels);
        assert_eq!(&data[8..12], &(-2i32).to_le_bytes());
        assert_eq!(&data[124..], &[11, 10, 9, 12, 103, 101, 99, 0]);
    }
}

#[test]
fn clipboard_preserves_rgba_and_checks_dimensions() {
    let rgba = RgbaImage::from_raw(2, 1, vec![1, 2, 3, 128, 4, 5, 6, 0]).unwrap();
    let mut bytes = std::io::Cursor::new(Vec::new());
    rgba.write_to(&mut bytes, ImageFormat::Png).unwrap();
    let mut image = LocalImage {
        bytes: bytes.into_inner(),
        width: 2,
        height: 1,
        mime: "image/png".into(),
    };
    assert_eq!(decode(&image).unwrap(), rgba);
    image.width = 3;
    assert_eq!(decode(&image).unwrap_err(), FAILED);
}
