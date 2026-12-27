//! What a view has to show after each frame.
#![cfg(target_os = "macos")]

use std::{ptr, slice};

use objc2::{MainThreadMarker, MainThreadOnly, rc::Retained};
use objc2_app_kit::NSView;
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_io_surface::{IOSurfaceLockOptions, IOSurfaceRef};
use sofya_canvas::Canvas;

const SIZE: [u32; 2] = [40, 20];
const RED: wgpu::Color = wgpu::Color { r: 1.0, g: 0.0, b: 0.0, a: 1.0 };
const GREEN: wgpu::Color = wgpu::Color { r: 0.0, g: 1.0, b: 0.0, a: 1.0 };

fn main() {
    let main = MainThreadMarker::new().expect("it runs with no harness");
    let frame = CGRect { origin: CGPoint { x: 0.0, y: 0.0 }, size: CGSize { width: 20.0, height: 10.0 } };
    let view = NSView::initWithFrame(NSView::alloc(main), frame);
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default())).expect("a GPU");
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default())).expect("one");
    let fill = |color| {
        let (device, queue) = (&device, &queue);
        move |sheet: &wgpu::TextureView| clear(device, queue, sheet, color)
    };

    let mut canvas = Canvas::new(&view, &device).expect("a view has a layer");
    assert!(!canvas.show(fill(RED)), "it has no size yet");
    canvas.resize(SIZE);
    assert!(canvas.show(fill(RED)));
    let red = shown(&view);
    assert_eq!((size(&red), pixel(&red)), (SIZE, [0, 0, 255, 255]));
    assert!(canvas.show(fill(GREEN)));
    let green = shown(&view);
    assert_eq!(pixel(&green), [0, 255, 0, 255]);
    assert_eq!(pixel(&red), [0, 0, 255, 255], "the one that was on the screen stays as it was");
    canvas.resize([60, 30]);
    assert_eq!(pixel(&shown(&view)), [0, 255, 0, 255], "until there's another to show");
    assert!(canvas.show(fill(RED)));
    assert_eq!(size(&shown(&view)), [60, 30]);

    // While the compositor reads one, nothing is painted on it.
    let reading = shown(&view);
    reading.increment_use_count();
    for _ in 0..5 {
        assert!(canvas.show(fill(GREEN)));
    }
    assert_eq!(pixel(&reading), [0, 0, 255, 255]);
    reading.decrement_use_count();

    // And if it kept them all, there would be no more of them.
    let mut kept = vec![];
    while canvas.show(fill(GREEN)) {
        kept.push(shown(&view));
        kept.last().expect("that one").increment_use_count();
        assert!(kept.len() < 9, "{} sheets", canvas.sheets());
    }
    for sheet in kept {
        sheet.decrement_use_count();
    }
    assert!(canvas.show(fill(RED)) && canvas.sheets() > 1);
    canvas.rest();
    assert_eq!((canvas.sheets(), pixel(&shown(&view))), (1, [0, 0, 255, 255]), "what shows stays");
    drop(canvas);
    // SAFETY: nothing else changes the layers of this view.
    assert!(unsafe { view.layer().expect("its own").sublayers() }.is_none_or(|layers| layers.is_empty()));
}

fn clear(device: &wgpu::Device, queue: &wgpu::Queue, sheet: &wgpu::TextureView, color: wgpu::Color) {
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
    drop(encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: sheet,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations { load: wgpu::LoadOp::Clear(color), store: wgpu::StoreOp::Store },
        })],
        ..wgpu::RenderPassDescriptor::default()
    }));
    queue.submit([encoder.finish()]);
}

fn shown(view: &NSView) -> Retained<IOSurfaceRef> {
    // SAFETY: nothing else changes the layers of this view.
    let layers = unsafe { view.layer().expect("its own").sublayers() }.expect("the canvas's");
    // SAFETY: only what a canvas gave its layer.
    let contents = unsafe { layers.objectAtIndex(0).contents() }.expect("a frame");
    // SAFETY: that's an `IOSurface`.
    unsafe { Retained::cast_unchecked(contents) }
}

fn size(surface: &IOSurfaceRef) -> [u32; 2] {
    [surface.width(), surface.height()].map(|side| u32::try_from(side).expect("a small one"))
}

/// The first one: blue, green, red and alpha.
fn pixel(surface: &IOSurfaceRef) -> [u8; 4] {
    // SAFETY: a null seed is for whoever doesn't want it.
    unsafe { surface.lock(IOSurfaceLockOptions::ReadOnly, ptr::null_mut()) };
    // SAFETY: it's locked, and has more than four bytes.
    let bytes = unsafe { slice::from_raw_parts(surface.base_address().as_ptr().cast::<u8>(), 4) };
    let pixel = bytes.try_into().expect("four");
    // SAFETY: as above.
    unsafe { surface.unlock(IOSurfaceLockOptions::ReadOnly, ptr::null_mut()) };
    pixel
}
