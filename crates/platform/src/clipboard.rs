pub use arboard::Error as ClipboardError;
use editor::RenderedCrop;
use std::borrow::Cow;
thread_local! {
    static CLIP: std::cell::RefCell<Option<arboard::Clipboard>> = const {std::cell::RefCell::new(None)};
}
/// X11 and Wayland require that the selection owner survives the editor window.
pub fn copy_image(crop: &RenderedCrop) -> Result<(), ClipboardError> {
    CLIP.with_borrow_mut(|slot| {
        if slot.is_none() {
            *slot = Some(arboard::Clipboard::new()?);
        }
        let pixels = &crop.pixels;
        slot.as_mut().unwrap().set_image(arboard::ImageData {
            width: pixels.width() as usize,
            height: pixels.height() as usize,
            bytes: Cow::Borrowed(pixels.as_raw()),
        })
    })
}
