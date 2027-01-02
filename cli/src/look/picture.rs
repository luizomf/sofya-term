//! Reads a picture, in this process alone: if a file breaks the decoder, only this ends.

use std::{fs::File, io::BufReader};

use image::{
    DynamicImage, ImageDecoder as _, ImageFormat, ImageReader, Limits, RgbaImage,
    imageops::{FilterType, resize},
};
use sofya_wire::IMAGES;

/// The most bytes of a file, and pixels at one side.
const LARGEST: u64 = 50_000_000;
const LONGEST: u32 = 30_000;

/// The first picture of a file, upright, or why there's none, as it goes on after the name.
pub fn read(file: &mut File, format: ImageFormat) -> Result<RgbaImage, String> {
    let wrong = |error: &dyn std::error::Error| format!("can't be shown: {error}");
    let length = file.metadata().map_err(|error| wrong(&error))?.len();
    if length > LARGEST {
        return Err(format!("is too large to show: {} MB", length / 1_000_000));
    }
    let mut reader = ImageReader::with_format(BufReader::new(file), format);
    let mut limits = Limits::default();
    (limits.max_image_width, limits.max_image_height) = (Some(LONGEST), Some(LONGEST));
    limits.max_alloc = Some(IMAGES as u64);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().map_err(|error| wrong(&error))?;
    // Checked before anything is decoded: a small file can hold a huge picture.
    let (width, height) = decoder.dimensions();
    if decoder.total_bytes().max(u64::from(width) * u64::from(height) * 4) > IMAGES as u64 {
        return Err(format!("is too large to show: {width} × {height} pixels"));
    }
    let turned = decoder.orientation().map_err(|error| wrong(&error))?;
    let mut picture = DynamicImage::from_decoder(decoder).map_err(|error| wrong(&error))?;
    picture.apply_orientation(turned);
    Ok(picture.into_rgba8())
}

/// The size that it has within this one. It never grows, since that only blurs it.
pub fn fit([width, height]: [u32; 2], [widest, highest]: [u32; 2]) -> [u32; 2] {
    let by = |side: u32, other: u32, most: u32| {
        u32::try_from(u64::from(side) * u64::from(most) / u64::from(other.max(1))).unwrap_or(u32::MAX).max(1)
    };
    if width <= widest && height <= highest {
        [width, height]
    } else if u64::from(width) * u64::from(highest) > u64::from(height) * u64::from(widest) {
        [widest, by(height, width, widest)]
    } else {
        [by(width, height, highest), highest]
    }
}

pub fn scale(picture: &RgbaImage, [width, height]: [u32; 2]) -> RgbaImage {
    if picture.width() == width && picture.height() == height {
        return picture.clone();
    }
    resize(picture, width, height, FilterType::Triangle)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_keeps_its_shape_and_never_grows() {
        assert_eq!(fit([100, 50], [200, 200]), [100, 50]);
        assert_eq!(fit([400, 200], [200, 200]), [200, 100]);
        assert_eq!(fit([200, 400], [200, 200]), [100, 200]);
        assert_eq!(fit([30_000, 1], [200, 200]), [200, 1], "a side never goes");
    }
}
