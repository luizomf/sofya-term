//! Decodes PNG images for the terminal, except those that are too large to keep.

use libghostty_vt::{
    alloc::Allocator,
    sys::{DecodePng, DecodedImage, RustPngDecoder},
};

use sofya_wire::IMAGES;

/// A file of a few hundred KB can hold 400 MB of pixels, and the terminal only finds that it has no room once it has
/// them all.
#[derive(Debug)]
pub struct Decoder(RustPngDecoder);

impl Decoder {
    pub const fn new() -> Self {
        Self(RustPngDecoder::new())
    }
}

impl DecodePng for Decoder {
    fn decode_png<'alloc>(&self, alloc: &'alloc Allocator<'_>, data: &[u8]) -> Option<DecodedImage<'alloc>> {
        (weight(data)? <= IMAGES as u64).then(|| self.0.decode_png(alloc, data))?
    }
}

/// The size of the pixels in bytes, from the header: the width and the height come after the signature and the length
/// and name of the first chunk.
fn weight(png: &[u8]) -> Option<u64> {
    let ([width, height], _) = png.get(16..24)?.as_chunks::<4>() else { return None };
    let [width, height] = [width, height].map(|side| u64::from(u32::from_be_bytes(*side)));
    width.checked_mul(height)?.checked_mul(4)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn its_size_is_read_before_anything_else() {
        let png = |width: u32, height: u32| {
            [b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".as_slice(), &width.to_be_bytes(), &height.to_be_bytes()].concat()
        };
        assert_eq!(weight(&png(3840, 2160)), Some(33_177_600));
        assert!(weight(&png(10_000, 10_000)) > Some(IMAGES as u64));
        assert_eq!(weight(&png(u32::MAX, u32::MAX)), None);
        assert_eq!(weight(b"\x89PNG"), None);
    }
}
