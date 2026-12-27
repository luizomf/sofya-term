//! What a view has to show after each frame.
#![cfg(target_os = "macos")]

use std::{
    ptr, slice, thread,
    time::{Duration, Instant},
};

use objc2::{MainThreadMarker, MainThreadOnly, rc::Retained};
use objc2_app_kit::NSView;
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_io_surface::{IOSurfaceLockOptions, IOSurfaceRef};
use sofya_canvas::{Canvas, Fate};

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

    // While the compositor reads one, nothing is painted on it.
    let reading = shown(&view);
    reading.increment_use_count();
    for _ in 0..5 {
        assert_eq!(canvas.show(fill(GREEN)), Fate::Shown);
    }
    assert_eq!(pixel(&reading), [0, 0, 255, 255]);
    reading.decrement_use_count();

    // And if it kept them all, there would be no more of them.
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

    // One that takes too long isn't waited for, and shows by itself when it's done.
    let mut much = 20;
    toil(&device, &queue, much);
    while canvas.show(fill(RED)) == Fate::Shown {
        much *= 2;
        toil(&device, &queue, much);
    }
    device.poll(wgpu::PollType::wait_indefinitely()).expect("it ends");
    assert!(canvas.catch_up());
    toil(&device, &queue, much * 4); // for sure, and for long enough to look at it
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

/// Keeps the GPU busy, for so many times a few milliseconds.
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
