#![cfg(target_os = "macos")]

use std::{
    ptr, slice, thread,
    time::{Duration, Instant},
};

use objc2::{MainThreadMarker, MainThreadOnly, rc::Retained};
use objc2_app_kit::NSView;
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{NSNumber, ns_string};
use objc2_io_surface::{IOSurfaceLockOptions, IOSurfaceRef};
use objc2_quartz_core::{CAAnimation, CABasicAnimation, CALayer, CAMediaTiming as _};
use sofya_canvas::{Canvas, Fate, Turning};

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
    assert_eq!(canvas.show(fill(RED)), Fate::Unpainted, "it has no size yet");
    canvas.resize(SIZE);
    assert_eq!(canvas.show(fill(RED)), Fate::Shown);
    let red = shown(&view);
    assert_eq!((size(&red), pixel(&red)), (SIZE, [0, 0, 255, 255]));
    assert_eq!(canvas.show(fill(GREEN)), Fate::Shown);
    let green = shown(&view);
    assert_eq!(pixel(&green), [0, 255, 0, 255]);
    assert_eq!(pixel(&red), [0, 0, 255, 255], "the one that was on the screen stays as it was");
    canvas.resize([60, 30]);
    assert_eq!(pixel(&shown(&view)), [0, 255, 0, 255], "until there's another to show");
    assert_eq!(canvas.show(fill(RED)), Fate::Shown);
    assert_eq!(size(&shown(&view)), [60, 30]);
    view.setFrameSize(CGSize { width: 30.0, height: 15.0 });
    turn(&view, &mut canvas);

    // While the compositor reads a sheet, nothing is painted on it.
    let reading = shown(&view);
    reading.increment_use_count();
    for _ in 0..5 {
        assert_eq!(canvas.show(fill(GREEN)), Fate::Shown);
    }
    assert_eq!(pixel(&reading), [0, 0, 255, 255]);
    reading.decrement_use_count();

    // If the compositor kept all of them, no more would be made.
    let mut kept = vec![];
    while canvas.show(fill(GREEN)) == Fate::Shown {
        kept.push(shown(&view));
        kept.last().expect("that one").increment_use_count();
        assert!(kept.len() < 9, "{} sheets", canvas.sheets());
    }
    for sheet in kept {
        sheet.decrement_use_count();
    }
    assert_eq!(canvas.show(fill(RED)), Fate::Shown);
    assert!(canvas.sheets() > 1);
    canvas.rest();
    assert_eq!((canvas.sheets(), pixel(&shown(&view))), (1, [0, 0, 255, 255]), "what shows stays");

    // A frame that takes too long isn't waited for, and shows later.
    let mut much = 20;
    toil(&device, &queue, much);
    while canvas.show(fill(RED)) == Fate::Shown {
        much *= 2;
        toil(&device, &queue, much);
    }
    device.poll(wgpu::PollType::wait_indefinitely()).expect("it ends");
    assert!(canvas.catch_up());
    toil(&device, &queue, much * 4); // long enough to look at it meanwhile
    assert_eq!(canvas.show(fill(GREEN)), Fate::Late);
    assert_eq!(canvas.show(|_| panic!("the GPU is busy")), Fate::Unpainted);
    assert_eq!(pixel(&shown(&view)), [0, 0, 255, 255], "the one before");
    let started = Instant::now();
    while !canvas.catch_up() {
        assert!(started.elapsed() < Duration::from_secs(20), "it never ended");
        thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(pixel(&shown(&view)), [0, 255, 0, 255]);
    assert_eq!(canvas.show(fill(RED)), Fate::Shown);
    drop(canvas);
    // SAFETY: nothing else changes the layers of this view.
    assert!(unsafe { view.layer().expect("its own").sublayers() }.is_none_or(|layers| layers.is_empty()));
}

/// Keeps the GPU busy, for a few milliseconds each time.
fn toil(device: &wgpu::Device, queue: &wgpu::Queue, times: u32) {
    let code = "@group(0) @binding(0) var<storage, read_write> sum: atomic<u32>;
        @compute @workgroup_size(1) fn toil() {
            for (var i = 0u; i < 100000u; i++) { atomicAdd(&sum, i ^ atomicLoad(&sum)); }
        }";
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: None,
        source: wgpu::ShaderSource::Wgsl(code.into()),
    });
    let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: None,
        layout: None,
        module: &module,
        entry_point: None,
        compilation_options: wgpu::PipelineCompilationOptions::default(),
        cache: None,
    });
    let sum = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: 4,
        usage: wgpu::BufferUsages::STORAGE,
        mapped_at_creation: false,
    });
    let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &pipeline.get_bind_group_layout(0),
        entries: &[wgpu::BindGroupEntry { binding: 0, resource: sum.as_entire_binding() }],
    });
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
    let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor::default());
    pass.set_pipeline(&pipeline);
    pass.set_bind_group(0, &group, &[]);
    for _ in 0..times {
        pass.dispatch_workgroups(1, 1, 1);
    }
    drop(pass);
    queue.submit([encoder.finish()]);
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

/// A picture in the lower right corner, and where its layer is. The canvas has two pixels for each point.
fn turn(view: &NSView, canvas: &mut Canvas) {
    let one = Turning { at: [52, 22], side: 8, color: [9; 3], ink: vec![255; 64], takes: Duration::from_secs(1) };
    canvas.turn(vec![one.clone()]);
    let layer = turning(view).pop().expect("one");
    assert_eq!(corner(&layer), [26.0, 0.0, 4.0, 4.0], "from the bottom up");
    // SAFETY: a number is what it has.
    let angle = |layer: &CALayer| unsafe { layer.animationForKey(ns_string!("turn")) }.map(|turn| angle(&turn));
    assert!(angle(&layer) < Some(0.0), "clockwise");
    let actions = self::layer(view).actions().expect("none of them an animation");
    assert!(actions.objectForKey(ns_string!("sublayers")).is_some(), "it comes and goes at once");
    canvas.turn(vec![one.clone()]);
    assert_eq!(turning(view), [layer], "it goes on");
    canvas.resize([120, 60]);
    canvas.turn(vec![one.clone()]);
    assert_eq!(corner(&turning(view)[0]), [13.0, 7.5, 2.0, 2.0], "with four pixels for each point");
    canvas.resize([60, 30]);
    canvas.turn(vec![Turning { at: [0, 0], ..one.clone() }, one.clone()]);
    assert_eq!(turning(view).len(), 2);
    canvas.turn(vec![]);
    assert_eq!(turning(view), []);
    // As the view of a window does.
    view.layer().expect("its own").setGeometryFlipped(true);
    canvas.turn(vec![one]);
    let layer = turning(view).pop().expect("one");
    assert_eq!(corner(&layer), [26.0, 11.0, 4.0, 4.0], "from the top down");
    assert!(angle(&layer) > Some(0.0), "clockwise too");
    view.layer().expect("its own").setGeometryFlipped(false);
}

fn corner(layer: &CALayer) -> [f64; 4] {
    let CGRect { origin, size } = layer.frame();
    [origin.x, origin.y, size.width, size.height]
}

fn angle(turn: &CAAnimation) -> f64 {
    let turn = turn.downcast_ref::<CABasicAnimation>().expect("from one angle to another");
    assert!(turn.repeatCount().is_infinite() && turn.beginTime() > 0.0, "for hours, and all of them together");
    assert!(turn.preferredFrameRateRange().maximum <= 30.0, "each step costs");
    turn.toValue().expect("an angle").downcast_ref::<NSNumber>().expect("a number").as_f64()
}

fn turning(view: &NSView) -> Vec<Retained<CALayer>> {
    // SAFETY: nothing else changes the layers of this canvas.
    unsafe { layer(view).sublayers() }.map_or_default(|layers| layers.to_vec())
}

fn layer(view: &NSView) -> Retained<CALayer> {
    // SAFETY: nothing else changes the layers of this view.
    let layers = unsafe { view.layer().expect("its own").sublayers() }.expect("the canvas's");
    layers.objectAtIndex(0)
}

fn shown(view: &NSView) -> Retained<IOSurfaceRef> {
    // SAFETY: the contents are what a canvas gave its layer.
    let contents = unsafe { layer(view).contents() }.expect("a frame");
    // SAFETY: they're an `IOSurface`.
    unsafe { Retained::cast_unchecked(contents) }
}

fn size(surface: &IOSurfaceRef) -> [u32; 2] {
    [surface.width(), surface.height()].map(|side| u32::try_from(side).expect("a small one"))
}

/// The first pixel: blue, green, red and alpha.
fn pixel(surface: &IOSurfaceRef) -> [u8; 4] {
    // SAFETY: the seed may be null.
    unsafe { surface.lock(IOSurfaceLockOptions::ReadOnly, ptr::null_mut()) };
    // SAFETY: it's locked, and has more than four bytes.
    let bytes = unsafe { slice::from_raw_parts(surface.base_address().as_ptr().cast::<u8>(), 4) };
    let pixel = bytes.try_into().expect("four");
    // SAFETY: as above.
    unsafe { surface.unlock(IOSurfaceLockOptions::ReadOnly, ptr::null_mut()) };
    pixel
}
