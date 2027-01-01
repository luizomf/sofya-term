//! Pictures that turn over the canvas, as the sign of something that works for hours does.
//!
//! The compositor turns them. The app has nothing to do meanwhile and paints nothing, and can free the memory of its
//! frames. Nobody sees a window that is covered or minimized, so the compositor turns nothing there.

use std::{f64::consts::TAU, ptr, time::Duration};

use objc2::{rc::Retained, runtime::AnyObject};
use objc2_core_foundation::{CFData, CFRetained, CGPoint, CGRect, CGSize};
use objc2_core_graphics::{
    CGBitmapInfo, CGColorRenderingIntent, CGColorSpace, CGDataProvider, CGImage, CGImageAlphaInfo, kCGColorSpaceSRGB,
};
use objc2_foundation::{NSNumber, ns_string};
use objc2_quartz_core::{CABasicAnimation, CAFrameRateRange, CALayer, CAMediaTiming};

/// How many steps a second. Each costs the compositor the same, and in one the edge of a sign moves about a pixel.
/// Screens with 60 and with 120 frames a second can keep to this.
const RATE: f32 = 30.0;

/// A picture in one color, as wide as it's high, that turns around its middle.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Turning {
    /// In pixels, from the upper left corner of the canvas.
    pub at: [i16; 2],
    pub side: u16,
    pub color: [u8; 3],
    /// How much ink is at each pixel.
    pub ink: Vec<u8>,
    /// How long it takes to go around.
    pub takes: Duration,
}

impl Turning {
    /// Adds it to the layer of a canvas that is so many pixels wide.
    pub(crate) fn begin(&self, wide: u32, canvas: &CALayer) -> Option<Retained<CALayer>> {
        let CGSize { width, height } = canvas.bounds().size;
        let scale = width / f64::from(wide);
        // A layer counts from the bottom, and the other way in a view that counts from the top, such as a window's.
        let goes_down = canvas.contentsAreFlipped();
        let side = f64::from(self.side) * scale;
        let [x, y] = self.at.map(|at| f64::from(at).mul_add(scale, side / 2.0));
        let layer = CALayer::new();
        layer.setBounds(CGRect { origin: CGPoint { x: 0.0, y: 0.0 }, size: CGSize { width: side, height: side } });
        layer.setPosition(CGPoint { x, y: if goes_down { y } else { height - y } });
        let image = self.image()?;
        let image: &AnyObject = (*image).as_ref();
        // SAFETY: a layer can show a `CGImage`.
        unsafe { layer.setContents(Some(image)) };
        layer.addAnimation_forKey(&self.turn(if goes_down { TAU } else { -TAU }), Some(ns_string!("turn")));
        canvas.addSublayer(&layer);
        Some(layer)
    }

    fn turn(&self, angle: f64) -> Retained<CABasicAnimation> {
        let turn = CABasicAnimation::animationWithKeyPath(Some(ns_string!("transform.rotation.z")));
        // SAFETY: this key takes a number.
        unsafe { turn.setFromValue(Some(&NSNumber::new_f64(0.0))) };
        // SAFETY: the same.
        unsafe { turn.setToValue(Some(&NSNumber::new_f64(angle))) };
        turn.setDuration(self.takes.as_secs_f64());
        turn.setRepeatCount(f32::INFINITY);
        turn.setBeginTime(1.0); // long ago, so that all turn together, however often they're made again
        turn.setRemovedOnCompletion(false);
        turn.setPreferredFrameRateRange(CAFrameRateRange::new(RATE, RATE, RATE));
        turn
    }

    fn image(&self) -> Option<CFRetained<CGImage>> {
        let [red, green, blue] = self.color;
        let part =
            |color: u8, ink: u8| u8::try_from((u16::from(color) * u16::from(ink) + 127) / 255).unwrap_or(u8::MAX);
        let pixels: Vec<u8> =
            self.ink.iter().flat_map(|ink| [part(red, *ink), part(green, *ink), part(blue, *ink), *ink]).collect();
        let pixels = CGDataProvider::with_cf_data(Some(&CFData::from_bytes(&pixels)))?;
        // SAFETY: a constant of the system.
        let colors = CGColorSpace::with_name(Some(unsafe { kCGColorSpaceSRGB }))?;
        let side = usize::from(self.side);
        let order = CGBitmapInfo(CGImageAlphaInfo::PremultipliedLast.0);
        // SAFETY: there are so many pixels, and the last pointer may be null.
        unsafe {
            CGImage::new(
                side,
                side,
                8,
                32,
                side * 4,
                Some(&colors),
                order,
                Some(&pixels),
                ptr::null(),
                true,
                CGColorRenderingIntent::RenderingIntentDefault,
            )
        }
    }
}
