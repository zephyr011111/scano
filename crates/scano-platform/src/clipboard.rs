use crate::PlatformError;
use image::RgbaImage;

/// Keep this instance alive in the daemon while it owns the clipboard.
pub struct SystemClipboard(arboard::Clipboard);

impl SystemClipboard {
    pub fn new() -> Result<Self, PlatformError> {
        Ok(Self(arboard::Clipboard::new()?))
    }

    pub fn set_text(&mut self, text: impl Into<String>) -> Result<(), PlatformError> {
        Ok(self.0.set_text(text.into())?)
    }

    pub fn get_text(&mut self) -> Result<String, PlatformError> {
        Ok(self.0.get_text()?)
    }

    pub fn set_image(&mut self, image: &RgbaImage) -> Result<(), PlatformError> {
        Ok(self.0.set_image(arboard::ImageData {
            width: image.width() as usize,
            height: image.height() as usize,
            bytes: image.as_raw().as_slice().into(),
        })?)
    }
}
