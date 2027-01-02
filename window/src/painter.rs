//! Draws a [`Frame`] in one instanced draw call: backgrounds, then characters, then the cursor. If there are pictures,
//! which go in between, there are a few calls.

use std::{ops::Range, sync::Arc};

use bytemuck::{Pod, Zeroable};
use compact_str::ToCompactString;
use sofya_wire::{Cell, Frame, IMAGES, Layer, Link, Look, Rgb, Shape, Underline};

use crate::{
    Outcome,
    fit::Metrics,
    font::{self, Image, Room, Style},
    glyphs::{ATLAS, Glyph, Glyphs, Pause, Upload},
    pictures::Pictures,
    settings, system,
    theme::{CURRENT, FOUND, Pair},
};

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod, Zeroable)]
struct Quad {
    position: [i16; 2],
    size: [u16; 2],
    source: [u16; 2],
    color: [u8; 4],
}

impl Quad {
    const ATTRIBUTES: [wgpu::VertexAttribute; 4] =
        wgpu::vertex_attr_array![0 => Sint16x2, 1 => Uint16x2, 2 => Uint16x2, 3 => Unorm8x4];

    const fn solid(position: [i16; 2], size: [u16; 2], color: Rgb) -> Self {
        Self { position, size, source: [u16::MAX; 2], color: opaque(color) }
    }

    const fn glyph([x, y]: [i16; 2], glyph: Glyph, color: Rgb) -> Self {
        // Nothing else is transparent, so the shader takes this for "it has its own colors".
        let color = if glyph.colored { [0; 4] } else { opaque(color) };
        let position = [x.saturating_add(glyph.offset[0]), y.saturating_add(glyph.offset[1])];
        Self { position, size: glyph.size, source: glyph.at, color }
    }
}

const fn opaque([r, g, b]: Rgb) -> [u8; 4] {
    [r, g, b, 255]
}

/// Lets the CPU write where the GPU reads. Every Mac can do this, and so can whatever has Vulkan.
const IN_PLACE: wgpu::Features = wgpu::Features::MAPPABLE_PRIMARY_BUFFERS;

/// How to show the cursor now, whatever style the program chose.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CursorLook {
    Hidden,
    Active,
    /// The window doesn't have the keyboard: an outline.
    Idle,
}

/// What a window shows below the marks: one terminal, or several beside each other.
#[derive(Clone, Copy, Debug)]
pub struct Scene<'a> {
    pub background: Rgb,
    /// None of these covers another.
    pub cards: &'a [Card<'a>],
}

/// A terminal and where it is.
#[derive(Clone, Copy, Debug)]
pub struct Card<'a> {
    pub pane: u32,
    /// What is behind it, if its background isn't that of the scene.
    pub behind: &'a [Mark],
    pub frame: &'a Frame,
    pub cursor: CursorLook,
    /// What an input method is composing, such as an accent that waits for its letter.
    pub composing: &'a str,
    /// The link under the pointer, to underline.
    pub link: Option<&'a Link>,
    pub origin: [i16; 2],
    /// The corner and the size of all that it may paint on, if others are beside it. Its frame may be for another size,
    /// as while another window has it.
    pub area: Option<[i32; 4]>,
}

/// What goes over the scene. Later ones cover earlier ones.
pub type Marks<'a> = [&'a [Mark]; 2];

/// Something over the scene: a rectangle in one color, or an image. In pixels.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mark {
    pub at: [i16; 2],
    pub size: [u16; 2],
    pub color: Rgb,
    pub image: Option<Part>,
}

/// A part of an image, of the size of its mark.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Part {
    pub image: Arc<Image>,
    pub from: [u16; 2],
}

pub struct Gpu {
    /// Makes surfaces, and has to be the instance that found the device.
    #[cfg(target_os = "linux")]
    pub instance: wgpu::Instance,
    #[cfg(target_os = "linux")]
    pub adapter: wgpu::Adapter,
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
}

/// The default limits, except that the largest picture fits in one buffer if the GPU allows that. This has to be asked
/// for.
fn with_room_for_a_picture(has: &wgpu::Limits) -> wgpu::Limits {
    let own = wgpu::Limits::default();
    wgpu::Limits {
        max_buffer_size: own.max_buffer_size.max(has.max_buffer_size.min(IMAGES as u64)),
        max_storage_buffer_binding_size: own
            .max_storage_buffer_binding_size
            .max(has.max_storage_buffer_binding_size.min(IMAGES as u64)),
        ..own
    }
}

/// The GPU to draw with.
pub fn adapter(instance: &wgpu::Instance) -> Result<wgpu::Adapter, wgpu::RequestAdapterError> {
    pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::LowPower,
        ..wgpu::RequestAdapterOptions::default()
    }))
}

impl Gpu {
    pub fn new() -> Outcome<Self> {
        let instance = system::instance();
        let adapter = adapter(&instance)?;
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            required_features: IN_PLACE,
            required_limits: with_room_for_a_picture(&adapter.limits()),
            memory_hints: wgpu::MemoryHints::MemoryUsage,
            ..wgpu::DeviceDescriptor::default()
        }))?;
        Ok(Self {
            #[cfg(target_os = "linux")]
            instance,
            #[cfg(target_os = "linux")]
            adapter,
            device,
            queue,
        })
    }
}

pub struct Painter {
    device: wgpu::Device,
    queue: wgpu::Queue,
    format: wgpu::TextureFormat,
    pipeline: wgpu::RenderPipeline,
    /// The size of the target, and the atlas: what the shader reads.
    bindings: wgpu::BindGroup,
    size: [u32; 2],
    atlas: wgpu::Buffer,
    glyphs: Glyphs,
    quads: Vec<Quad>,
    /// Those of each card.
    layers: Vec<Layers>,
    pictures: Pictures,
}

/// How many rectangles of the scene come before the pictures of each layer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Layers {
    back: usize,
    below_text: usize,
    /// Nothing of the card comes after these.
    above_text: usize,
}

impl Painter {
    pub fn new(gpu: &Gpu, format: wgpu::TextureFormat, font_size: f32) -> Self {
        let (device, queue) = (gpu.device.clone(), gpu.queue.clone());
        let shader = device.create_shader_module(wgpu::include_wgsl!("painter.wgsl"));
        let pipeline = new_pipeline(
            &device,
            &shader,
            format,
            wgpu::VertexBufferLayout {
                array_stride: size_of::<Quad>() as u64,
                step_mode: wgpu::VertexStepMode::Instance,
                attributes: &Quad::ATTRIBUTES,
            },
        );
        let glyphs = Glyphs::new(font_size);
        let atlas = new_atlas(&device, glyphs.height());
        atlas.unmap();
        let size = [0, 0];
        let bindings = bind(&device, &pipeline, size, &atlas);
        let pictures = Pictures::new(device.clone(), format);
        let (quads, layers) = (vec![], vec![]);
        Self { device, queue, format, pipeline, bindings, size, atlas, glyphs, quads, layers, pictures }
    }

    /// Sets the font size, in physical pixels, and returns the size of a cell.
    pub fn set_font_size(&mut self, size: f32) -> [u16; 2] {
        #[expect(clippy::float_cmp, reason = "the same setting gives the same number")]
        if self.glyphs.size() != size {
            self.glyphs = Glyphs::new(size);
        }
        self.glyphs.metrics().cell
    }

    pub const fn metrics(&self) -> &Metrics {
        self.glyphs.metrics()
    }

    pub fn renew_font(&mut self) {
        self.glyphs = Glyphs::new(self.glyphs.size());
    }

    /// Paints `scene`, and `marks` over it, on all of `target`, which has `size` in pixels.
    pub fn paint(&mut self, target: &wgpu::TextureView, size: [u32; 2], scene: Scene<'_>, marks: Marks<'_>) {
        let quads = self.prepare(size, scene, marks);
        self.pictures.prepare(scene.cards, size);
        let mut encoder = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("cells"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
            })],
            ..wgpu::RenderPassDescriptor::default()
        });
        let mut drawn = 0;
        let all = self.quads.len();
        let whole = [0..size[0], 0..size[1]];
        let mut draw = |pass: &mut wgpu::RenderPass<'_>, until: usize, [across, down]: [Range<u32>; 2]| {
            // If the frame never fit in the atlas there are fewer rectangles than the layers say.
            let until = u32::try_from(until.min(all)).unwrap_or(u32::MAX).max(drawn);
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &self.bindings, &[]);
            pass.set_vertex_buffer(0, quads.slice(..));
            pass.set_scissor_rect(across.start, down.start, across.end - across.start, down.end - down.start);
            pass.draw(0..4, drawn..until);
            drawn = until;
        };
        if scene.cards.iter().any(|card| card.area.is_some()) {
            draw(&mut pass, 1, whole.clone()); // the background of the scene
        }
        for (index, (card, layers)) in scene.cards.iter().zip(&self.layers).enumerate() {
            let area = card.area.map_or_else(|| whole.clone(), |area| within(area, size));
            let &Layers { back, below_text, above_text } = layers;
            if !self.pictures.is_empty() {
                let [screen, area] = [self.screen(size, card), area.clone()];
                let screen = [0, 1].map(|axis| common(&screen[axis], &area[axis]));
                let layers = [(back, Layer::Back), (below_text, Layer::BelowText), (above_text, Layer::AboveText)];
                for (until, layer) in layers {
                    draw(&mut pass, until, area.clone());
                    self.pictures.draw(&mut pass, index, layer, screen.clone());
                }
            }
            if card.area.is_some() {
                draw(&mut pass, above_text, area);
            }
        }
        draw(&mut pass, self.quads.len(), whole);
        drop(pass);
        self.queue.submit([encoder.finish()]);
    }

    /// The part of the target that belongs to the program of a card, across and down.
    fn screen(&self, size: [u32; 2], Card { frame, origin, .. }: &Card<'_>) -> [Range<u32>; 2] {
        let cell = self.glyphs.metrics().cell;
        let along = |start: i16, step: u16, count: usize, most: u32| {
            let start = u32::try_from(start).unwrap_or(0).min(most);
            let length = u32::try_from(count).unwrap_or(u32::MAX).saturating_mul(step.into());
            start..start.saturating_add(length).min(most)
        };
        [along(origin[0], cell[0], frame.cols.into(), size[0]), along(origin[1], cell[1], frame.rows().len(), size[1])]
    }

    /// Paints `scene` off the screen and returns its pixels, four bytes each.
    pub fn shot(&mut self, [width, height]: [u32; 2], scene: Scene<'_>, marks: Marks<'_>) -> Outcome<Vec<u8>> {
        let size = wgpu::Extent3d { width, height, depth_or_array_layers: 1 };
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("shot"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: self.format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        self.paint(&texture.create_view(&wgpu::TextureViewDescriptor::default()), [width, height], scene, marks);

        let stride = (width * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("shot"),
            size: u64::from(stride) * u64::from(height),
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut encoder = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        encoder.copy_texture_to_buffer(
            texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(stride), rows_per_image: None },
            },
            size,
        );
        self.queue.submit([encoder.finish()]);
        buffer.map_async(wgpu::MapMode::Read, .., |_| ());
        self.device.poll(wgpu::PollType::wait_indefinitely())?;
        let mapped = buffer.get_mapped_range(..)?;
        Ok(mapped.chunks(stride as usize).flat_map(|row| &row[..width as usize * 4]).copied().collect())
    }

    /// Uploads what the draw call needs, and returns the rectangles.
    ///
    /// Without `Queue::write_buffer` or a texture, since both copy with the GPU, and a single copy in each frame makes
    /// Metal's driver hold 160 MB more. Instead, the CPU writes in place, and only what is new.
    fn prepare(&mut self, size: [u32; 2], scene: Scene<'_>, marks: Marks<'_>) -> wgpu::Buffer {
        let mut uploads = vec![];
        let mut emptied = false;
        self.glyphs.begin();
        loop {
            let layers = compose(scene, &mut self.glyphs, &mut uploads, &mut self.quads);
            let pause = match layers {
                Ok(layers) => {
                    self.layers = layers;
                    let mut lay = |marks| lay(marks, &mut self.glyphs, &mut uploads, &mut self.quads);
                    match marks.into_iter().try_for_each(&mut lay) {
                        Ok(()) => break,
                        Err(pause) => pause,
                    }
                }
                Err(pause) => pause,
            };
            if pause == Pause::Crowded {
                self.glyphs.prepare(scene.cards.iter().flat_map(|card| texts(card.frame)));
                continue;
            }
            if self.glyphs.grow() {
                continue;
            }
            // The atlas can't grow any more, so it starts over with only what this frame uses.
            if emptied {
                break;
            }
            emptied = true;
            self.glyphs.clear();
            uploads.clear();
        }
        let room = atlas_size(self.glyphs.height());
        let resized = self.size != size;
        self.size = size;
        if self.atlas.size() != room {
            self.replace_atlas(room.min(self.atlas.size()));
        } else if resized {
            self.bindings = bind(&self.device, &self.pipeline, size, &self.atlas);
        }
        self.write(&uploads);
        filled_buffer(&self.device, wgpu::BufferUsages::VERTEX, bytemuck::cast_slice(&self.quads))
    }

    /// Makes an atlas of the size that the glyphs need, with the first `kept` bytes of the old one. The CPU copies
    /// them: see `prepare`.
    fn replace_atlas(&mut self, kept: u64) {
        let atlas = new_atlas(&self.device, self.glyphs.height());
        self.map(wgpu::MapMode::Read);
        let old = self.atlas.get_mapped_range(..kept).expect("it was just mapped");
        atlas.get_mapped_range_mut(..kept).expect("it was created mapped").copy_from_slice(&old);
        drop(old);
        self.atlas.unmap();
        atlas.unmap();
        self.atlas = atlas;
        self.bindings = bind(&self.device, &self.pipeline, self.size, &self.atlas);
    }

    /// Waits for the last frame, which is on the screen by now.
    fn map(&self, mode: wgpu::MapMode) {
        self.atlas.map_async(mode, .., |_| ());
        let done = self.device.poll(wgpu::PollType::wait_indefinitely());
        done.expect("the GPU finishes a frame");
    }

    fn write(&self, uploads: &[Upload]) {
        if uploads.is_empty() {
            return;
        }
        self.map(wgpu::MapMode::Write);
        let mut atlas = self.atlas.get_mapped_range_mut(..).expect("it was just mapped");
        for Upload { glyph, pixels } in uploads {
            let [x, y] = glyph.at.map(usize::from);
            let width = usize::from(glyph.size[0]) * if glyph.colored { 4 } else { 1 };
            for (row, line) in pixels.chunks_exact(width.max(1)).enumerate() {
                let start = (y + row) * ATLAS as usize + x;
                atlas.slice(start..start + width).copy_from_slice(line);
            }
        }
        drop(atlas);
        self.atlas.unmap();
    }
}

pub fn new_pipeline(
    device: &wgpu::Device,
    shader: &wgpu::ShaderModule,
    format: wgpu::TextureFormat,
    instances: wgpu::VertexBufferLayout<'_>,
) -> wgpu::RenderPipeline {
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: None,
        layout: None,
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: None,
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            buffers: &[Some(instances)],
        },
        primitive: wgpu::PrimitiveState { topology: wgpu::PrimitiveTopology::TriangleStrip, ..Default::default() },
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: None,
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        multiview_mask: None,
        cache: None,
    })
}

/// The buffer is mapped from the start.
fn new_atlas(device: &wgpu::Device, height: u32) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("atlas"),
        size: atlas_size(height),
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::MAP_WRITE,
        mapped_at_creation: true,
    })
}

fn atlas_size(height: u32) -> u64 {
    u64::from(ATLAS) * u64::from(height)
}

fn bind(
    device: &wgpu::Device,
    pipeline: &wgpu::RenderPipeline,
    size: [u32; 2],
    atlas: &wgpu::Buffer,
) -> wgpu::BindGroup {
    #[expect(clippy::cast_precision_loss, reason = "no screen has 16 million pixels a side")]
    let size = size.map(|side| side as f32);
    let size = filled_buffer(device, wgpu::BufferUsages::UNIFORM, bytemuck::bytes_of(&size));
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("cells"),
        layout: &pipeline.get_bind_group_layout(0),
        entries: &[
            wgpu::BindGroupEntry { binding: 0, resource: size.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 1, resource: atlas.as_entire_binding() },
        ],
    })
}

pub fn filled_buffer(device: &wgpu::Device, usage: wgpu::BufferUsages, bytes: &[u8]) -> wgpu::Buffer {
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: bytes.len() as u64,
        usage: usage | wgpu::BufferUsages::MAP_WRITE,
        mapped_at_creation: true,
    });
    buffer.get_mapped_range_mut(..).expect("it was created mapped").copy_from_slice(bytes);
    buffer.unmap();
    buffer
}

/// The pixels of this area, across and down, that are in a target of this size.
fn within([left, top, width, height]: [i32; 4], size: [u32; 2]) -> [Range<u32>; 2] {
    let along = |start: i32, length: i32, most: u32| {
        let [start, end] = [start, start.saturating_add(length)].map(|at| u32::try_from(at).unwrap_or(0).min(most));
        start..end.max(start)
    };
    [along(left, width, size[0]), along(top, height, size[1])]
}

fn common(one: &Range<u32>, other: &Range<u32>) -> Range<u32> {
    let start = one.start.max(other.start);
    start..one.end.min(other.end).max(start)
}

/// Turns the scene into rectangles, and returns where the pictures of each card go among them.
fn compose(
    Scene { background, cards }: Scene<'_>,
    glyphs: &mut Glyphs,
    uploads: &mut Vec<Upload>,
    quads: &mut Vec<Quad>,
) -> Result<Vec<Layers>, Pause> {
    quads.clear();
    quads.push(Quad::solid([0, 0], [u16::MAX >> 1; 2], background));
    cards.iter().map(|card| compose_card(card, glyphs, uploads, quads)).collect()
}

fn compose_card(
    card: &Card<'_>,
    glyphs: &mut Glyphs,
    uploads: &mut Vec<Upload>,
    quads: &mut Vec<Quad>,
) -> Result<Layers, Pause> {
    let &Card { behind, frame, cursor: look, composing, link, origin, .. } = card;
    let Metrics { cell: [width, height], underline, strikethrough, .. } = *glyphs.metrics();
    let place = |col: usize, row: usize| {
        let along = |index: usize, step: u16, start: i16| {
            i16::try_from(index * usize::from(step)).unwrap_or(i16::MAX).saturating_add(start)
        };
        [along(col, width, origin[0]), along(row, height, origin[1])]
    };
    let selected = settings::now().theme.selected;
    lay(behind, glyphs, uploads, quads)?;
    let mut layers = Layers { back: quads.len(), ..Layers::default() };

    backgrounds(frame, selected, [width, height], place, quads);
    layers.below_text = quads.len();
    if let Some(link) = link {
        let first = usize::from(link.start[1]) * usize::from(frame.cols) + usize::from(link.start[0]);
        for index in first..frame.cells.len().min(first + usize::from(link.cells)) {
            let at = place(index % usize::from(frame.cols), index / usize::from(frame.cols));
            quads.push(Quad::solid(below(at, underline[0]), [width, underline[1]], frame.cells[index].fg));
        }
    }
    let mut inks: Vec<Rgb> = vec![]; // of a row
    let mut write = |cell: &Cell, spare: bool, at: [i16; 2], color: Rgb, quads: &mut Vec<Quad>| {
        if let Some((kind, line_color)) = cell.underline {
            // Below the letters, which stay readable over a line of another color.
            let color = if color == cell.fg { line_color } else { color };
            quads.push(match kind {
                Underline::Single => Quad::solid(below(at, underline[0]), [width, underline[1]], color),
                _ => Quad::glyph(at, glyphs.underline(kind, uploads)?, color),
            });
        }
        if !is_blank(cell) {
            let glyph = glyphs.find(&cell.text, style(cell, spare), uploads)?;
            if glyph.size != [0, 0] {
                quads.push(Quad::glyph(at, glyph, color));
            }
        }
        if cell.look.strikethrough {
            quads.push(Quad::solid(below(at, strikethrough[0]), [width, strikethrough[1]], color));
        }
        Ok(())
    };
    for (y, row) in frame.rows().enumerate() {
        inks.clear();
        inks.extend(row.iter().map(|cell| cell.fg));
        for ([start, end], Pair { foreground, .. }) in covers(frame, y, selected) {
            let covered = inks.iter_mut().take(usize::from(end) + 1).skip(start.into());
            covered.for_each(|ink| *ink = foreground);
        }
        for [first, last] in frame.overlines.get(y).into_iter().flatten() {
            for (x, ink) in inks.iter().enumerate().take(usize::from(*last) + 1).skip((*first).into()) {
                quads.push(Quad::solid(place(x, y), [width, underline[1]], *ink));
            }
        }
        for (x, (cell, ink)) in row.iter().zip(&inks).enumerate() {
            write(cell, roomy(row, x), place(x, y), *ink, quads)?;
        }
    }

    // What is being composed shows even if the program hides the cursor.
    if let Some([x, y]) = frame.caret.filter(|_| !composing.is_empty()) {
        for (offset, character) in composing.chars().enumerate() {
            let at = place(usize::from(x) + offset, y.into());
            quads.push(Quad::solid(at, [width, height], frame.background));
            let fg = frame.foreground;
            let underline = Some((Underline::Single, fg));
            write(
                &Cell { text: character.to_compact_string(), underline, fg, ..Cell::default() },
                false,
                at,
                fg,
                quads,
            )?;
        }
        layers.above_text = quads.len();
        return Ok(layers);
    }
    layers.above_text = quads.len();
    let Some(cursor) = frame.cursor.filter(|_| look != CursorLook::Hidden) else { return Ok(layers) };
    let (x, y) = (usize::from(cursor.col), usize::from(cursor.row));
    let Some(cell) = frame.cells.get(y * usize::from(frame.cols) + x) else { return Ok(layers) };
    let at = place(x, y);
    let line = underline[1];
    let wide = if cell.look.wide { 2 * width } else { width };
    let shape = if look == CursorLook::Idle { Shape::HollowBlock } else { cursor.shape };
    let mut solid = |at, size| quads.push(Quad::solid(at, size, cursor.color));
    match shape {
        Shape::Bar => solid(at, [line, height]),
        Shape::Underline => solid(below(at, height - line), [wide, line]),
        Shape::HollowBlock => {
            solid(at, [wide, line]);
            solid(below(at, height - line), [wide, line]);
            solid(at, [line, height]);
            solid([at[0].saturating_add_unsigned(wide - line), at[1]], [line, height]);
        }
        Shape::Block => {
            solid(at, [wide, height]);
            let row = &frame.cells[y * usize::from(frame.cols)..][..frame.cols.into()];
            write(cell, roomy(row, x), at, cell.bg.unwrap_or(frame.background), quads)?;
        }
    }
    layers.above_text = quads.len();
    Ok(layers)
}

/// The backgrounds of the cells that have one, and of what is found or selected.
fn backgrounds(
    frame: &Frame,
    selected: Pair,
    [width, height]: [u16; 2],
    place: impl Fn(usize, usize) -> [i16; 2],
    quads: &mut Vec<Quad>,
) {
    for (y, row) in frame.rows().enumerate() {
        let mut x = 0;
        for run in row.chunk_by(|a, b| a.bg == b.bg) {
            if let Some(color) = run[0].bg {
                let cells = u16::try_from(run.len()).unwrap_or(u16::MAX);
                quads.push(Quad::solid(place(x, y), [width.saturating_mul(cells), height], color));
            }
            x += run.len();
        }
        for ([start, end], Pair { background, .. }) in covers(frame, y, selected) {
            let cells = end.saturating_sub(start).saturating_add(1);
            quads.push(Quad::solid(place(start.into(), y), [width.saturating_mul(cells), height], background));
        }
    }
}

fn lay(marks: &[Mark], glyphs: &mut Glyphs, uploads: &mut Vec<Upload>, quads: &mut Vec<Quad>) -> Result<(), Pause> {
    for &Mark { at, size, color, ref image } in marks {
        quads.push(match image {
            None => Quad::solid(at, size, color),
            Some(Part { image, from }) => {
                let glyph = glyphs.place(image, uploads)?;
                let across = if glyph.colored { 4 * from[0] } else { from[0] };
                let source = [glyph.at[0] + across, glyph.at[1] + from[1]];
                Quad::glyph(at, Glyph { at: source, size, offset: [0, 0], ..glyph }, color)
            }
        });
    }
    Ok(())
}

/// The text of each cell with its style.
fn texts(frame: &Frame) -> impl Iterator<Item = (&str, Style)> {
    let cells = frame.rows().flat_map(|row| row.iter().enumerate().map(move |(x, cell)| (cell, roomy(row, x))));
    cells.filter(|(cell, _)| !is_blank(cell)).map(|(cell, spare)| (cell.text.as_str(), style(cell, spare)))
}

fn is_blank(cell: &Cell) -> bool {
    cell.text.is_empty() || cell.text == " "
}

/// `spare` means that the next cell can be used.
const fn style(cell: &Cell, spare: bool) -> Style {
    let Look { bold, italic, wide, .. } = cell.look;
    let room = if wide {
        Room::Wide
    } else if spare {
        Room::Spare
    } else {
        Room::Cell
    };
    Style { bold, italic, room }
}

/// The columns of a row that don't have their own colors: first what a search found, then what is selected, which
/// covers that.
fn covers(frame: &Frame, row: usize, selected: Pair) -> impl Iterator<Item = ([u16; 2], Pair)> {
    // Sorted by row: see `Frame::apply`.
    let spans = frame.matches.as_ref().map_or(&[][..], |matches| matches.spans.as_slice());
    let first = spans.partition_point(|span| usize::from(span.row) < row);
    let found = spans[first..].iter().take_while(move |span| usize::from(span.row) == row);
    let found = found.map(|span| (span.cols, if span.current { CURRENT } else { FOUND }));
    found.chain(frame.selected.get(row).copied().flatten().map(move |cols| (cols, selected)))
}

/// Whether the character at `x` may use the next cell: it's a symbol, that cell is blank, and there's no other symbol
/// beside it, since several look better at one size.
///
/// Translated from `constraintWidth` in Ghostty 1.4.0's `renderer/cell.zig`. Copyright (c) 2024 Mitchell Hashimoto,
/// Ghostty contributors; MIT, in licenses/ghostty.txt.
fn roomy(row: &[Cell], x: usize) -> bool {
    let first = |x: usize| row.get(x).map(|cell| cell.text.chars().next());
    let is_symbol = |character: Option<char>| character.is_some_and(font::is_symbol);
    let joins = |character: Option<char>| matches!(character, Some('\u{e0b0}'..='\u{e0d7}'));
    let stands_apart = |before: Option<char>| !is_symbol(before) || joins(before);
    is_symbol(first(x).flatten())
        && stands_apart(x.checked_sub(1).and_then(first).flatten())
        && first(x + 1).is_some_and(|next| matches!(next, None | Some(' ' | '\u{2002}')))
}

const fn below([x, y]: [i16; 2], pixels: u16) -> [i16; 2] {
    [x, y.saturating_add_unsigned(pixels)]
}

#[cfg(test)]
mod tests {
    use sofya_wire::{Cursor, Line, Matches, Picture, Placement, Progress, Screen, Span, State};

    use super::*;
    use std::slice;

    use crate::{shot, theme::OWN};

    const SELECTED: Pair = OWN.selected;

    fn card(frame: &Frame) -> Card<'_> {
        let cursor = CursorLook::Hidden;
        Card { pane: 1, behind: &[], frame, cursor, composing: "", link: None, origin: [0, 0], area: None }
    }

    fn alone<'a>(card: &'a Card<'a>) -> Scene<'a> {
        Scene { background: card.frame.background, cards: slice::from_ref(card) }
    }

    fn quads(frame: &Frame, cursor: CursorLook) -> Vec<Quad> {
        quads_composing(frame, cursor, "")
    }

    fn quads_composing(frame: &Frame, cursor: CursorLook, composing: &str) -> Vec<Quad> {
        let mut quads = vec![];
        compose(
            alone(&Card { cursor, composing, origin: [5, 5], ..card(frame) }),
            &mut Glyphs::new(20.0),
            &mut vec![],
            &mut quads,
        )
        .expect("room in the atlas");
        quads
    }

    fn cell(text: &str, bg: Option<Rgb>) -> Cell {
        Cell { text: text.into(), fg: [9; 3], bg, ..Cell::default() }
    }

    #[test]
    fn neighbours_with_one_background_share_a_rectangle() {
        let red = Some([255, 0, 0]);
        let frame = Frame {
            cols: 4,
            cells: vec![cell("", red), cell("", red), cell("", None), cell("", red)],
            ..Frame::default()
        };
        let [width, height] = Glyphs::new(20.0).metrics().cell;
        let drawn = quads(&frame, CursorLook::Hidden);
        assert_eq!(drawn.len(), 3, "the window, and two runs of red");
        assert_eq!(drawn[1], Quad::solid([5, 5], [2 * width, height], [255, 0, 0]));
        assert_eq!(drawn[2].size, [width, height]);
    }

    #[test]
    fn what_is_selected_has_colors_of_its_own() {
        let red = Some([255, 0, 0]);
        let cells = vec![cell("a", red), cell("b", red), cell("c", red)];
        let frame = Frame { cols: 3, cells, selected: vec![Some([1, 1])], ..Frame::default() };
        let [width, height] = Glyphs::new(20.0).metrics().cell;
        let drawn = quads(&frame, CursorLook::Hidden);
        let at = [5_i16.saturating_add_unsigned(width), 5];
        assert_eq!(drawn[2], Quad::solid(at, [width, height], SELECTED.background), "over the red");
        let colors: Vec<_> = drawn[3..].iter().map(|quad| quad.color[0]).collect();
        assert_eq!(colors, [9, SELECTED.foreground[0], 9]);
    }

    #[test]
    fn an_overline_goes_along_the_top_of_its_cells() {
        let cells = ["a", " ", "c"].map(|text| cell(text, None)).into();
        let frame = Frame { cols: 3, cells, overlines: vec![vec![[0, 1]]], ..Frame::default() };
        let Metrics { cell: [width, _], underline, .. } = *Glyphs::new(20.0).metrics();
        let line = |x: i16| Quad::solid([5 + x * width.cast_signed(), 5], [width, underline[1]], [9; 3]);
        assert_eq!(quads(&frame, CursorLook::Hidden)[1..3], [line(0), line(1)]);
    }

    /// When each row looked at all matches, a frame could take most of a second.
    #[test]
    fn a_row_has_what_was_found_in_it_and_looks_at_nothing_else() {
        let span = |row, col| Span { row, cols: [col, col], current: false };
        let spans = vec![span(0, 1), span(0, 0), span(2, 3)];
        let frame = Frame { cols: 4, matches: Some(Matches { spans, ..Matches::default() }), ..Frame::default() };
        let found = |row| covers(&frame, row, FOUND).map(|(cols, _)| cols[0]).collect::<Vec<_>>();
        assert_eq!([found(0), found(1), found(2), found(3)], [vec![1, 0], vec![], vec![3], vec![]]);
    }

    #[test]
    fn what_was_found_shows_and_what_is_selected_goes_over_it() {
        let cells = ["a", "b", "c"].map(|text| cell(text, None)).into();
        let span = |col, current| Span { row: 0, cols: [col, col + 1], current };
        let matches =
            Matches { total: 2, current: Some(1), spans: vec![span(0, false), span(1, true)], ..Matches::default() };
        let frame = Frame { cols: 3, cells, selected: vec![Some([2, 2])], matches: Some(matches), ..Frame::default() };
        let drawn = quads(&frame, CursorLook::Hidden);
        let behind: Vec<_> = drawn[1..4].iter().map(|quad| quad.color).collect();
        assert_eq!(behind, [FOUND, CURRENT, SELECTED].map(|pair| opaque(pair.background)));
        let letters: Vec<_> = drawn[4..].iter().map(|quad| quad.color).collect();
        assert_eq!(letters, [FOUND, CURRENT, SELECTED].map(|pair| opaque(pair.foreground)));
    }

    #[test]
    fn a_block_cursor_keeps_the_character_under_it_readable() {
        let cursor = Cursor { col: 0, row: 0, shape: Shape::Block, blinking: false, color: [8; 3] };
        let frame = Frame {
            cols: 1,
            cells: vec![cell("x", None)],
            background: [1; 3],
            foreground: [8; 3],
            cursor: Some(cursor),
            ..Frame::default()
        };
        let drawn = quads(&frame, CursorLook::Active);
        let colors: Vec<_> = drawn.iter().map(|quad| quad.color[0]).collect();
        assert_eq!(colors, [1, 9, 8, 1], "window, character, cursor, character again in the background's color");
        assert_eq!(quads(&frame, CursorLook::Hidden).len(), 2);
    }

    #[test]
    fn a_bar_shows_before_the_first_letter_of_a_line() {
        let cursor = Cursor { col: 0, row: 0, shape: Shape::Bar, blinking: false, color: [8; 3] };
        let frame = Frame { cols: 1, cells: vec![cell("", None)], ..Frame::default() };
        let without = quads(&frame, CursorLook::Active);
        let with = quads(&Frame { cursor: Some(cursor), ..frame }, CursorLook::Active);
        assert_eq!(with.len(), without.len() + 1);
        let bar = with.last().unwrap();
        assert!(bar.position[0] >= 0 && bar.size[0] > 0 && bar.size[1] > 0, "{bar:?}");
    }

    #[test]
    fn a_dead_key_shows_whether_or_not_the_cursor_does() {
        let cursor = Cursor { col: 0, row: 0, shape: Shape::Block, blinking: true, color: [8; 3] };
        let frame = Frame {
            cols: 1,
            cells: vec![cell("", None)],
            cursor: Some(cursor),
            caret: Some([0, 0]),
            ..Frame::default()
        };
        let shown = quads_composing(&frame, CursorLook::Active, "´");
        assert_eq!(shown.len(), 4, "the window, its cell, a line under it and the accent");
        assert_eq!(quads_composing(&frame, CursorLook::Hidden, "´"), shown, "between two blinks");
        let hidden = Frame { cursor: None, ..frame };
        assert_eq!(quads_composing(&hidden, CursorLook::Active, "´"), shown, "in a program that draws its own");
    }

    #[test]
    fn an_icon_spreads_over_a_blank_cell_unless_it_has_company() {
        let row: Vec<_> = ["\u{f09b}", "", "x", "\u{f09b}", "\u{f07c}", " ", "\u{e0b0}", "\u{f07c}", " ", "\u{f07c}"]
            .map(|text| cell(text, None))
            .into();
        let spread: Vec<_> = (0..row.len()).filter(|x| roomy(&row, *x)).collect();
        assert_eq!(spread, [0, 7]);
    }

    fn rows(painter: &mut Painter, characters: &[char]) -> Vec<Vec<u8>> {
        const COLS: usize = 40;
        let [width, height] = painter.glyphs.metrics().cell.map(u32::from);
        let cells = characters.iter().flat_map(|character| {
            let mut wide = cell(&character.to_string(), None);
            wide.look.wide = true;
            [wide, cell("", None)]
        });
        let frame = Frame { cols: 80, cells: cells.collect(), ..Frame::default() };
        let count = u32::try_from(characters.len() / COLS).expect("a few");
        let card = card(&frame);
        let pixels = painter.shot([width * 80, height * count], alone(&card), [&[]; 2]).expect("a picture");
        pixels.chunks((width * 80 * height * 4) as usize).map(<[u8]>::to_vec).collect()
    }

    #[test]
    fn a_screen_with_more_characters_than_the_atlas_holds_is_drawn_whole() {
        let characters: Vec<char> = ('\u{4e00}'..).take(1000).collect();
        let mut painter = shot::painter(48.0).expect("a GPU, or something that acts as one");
        let height = painter.glyphs.height();
        let crowded = rows(&mut painter, &characters);
        assert!(painter.glyphs.height() > height, "they don't fit at first");
        // On other systems, letters may be a pixel higher than their cell, and reach into the next line.
        let edge =
            if cfg!(target_os = "macos") { 0 } else { 2 * usize::from(painter.glyphs.metrics().cell[0]) * 80 * 4 };
        let inside = |row: &[u8]| row[edge..row.len() - edge].to_vec();
        for (row, alone) in crowded.iter().zip(characters.chunks(40)) {
            painter.glyphs = Glyphs::new(48.0);
            assert!(row.iter().any(|&level| level > 0 && level < 255), "there are letters in it");
            assert!(
                inside(row) == inside(&rows(&mut painter, alone)[0]),
                "{alone:?} look the same with the others and without"
            );
        }
    }

    #[test]
    fn what_was_drawn_before_the_atlas_grew_is_still_right() {
        let mut painter = shot::painter(48.0).expect("a GPU, or something that acts as one");
        let first: Vec<char> = ('\u{4e00}'..).take(40).collect();
        let before = rows(&mut painter, &first);
        let height = painter.glyphs.height();
        rows(&mut painter, &('\u{5000}'..).take(1000).collect::<Vec<_>>());
        assert!(painter.glyphs.height() > height, "these need more room");
        painter.glyphs.begin();
        assert!(rows(&mut painter, &first) == before, "they were copied to the larger one");
    }

    /// A screen may come from another machine, which can send anything.
    #[test]
    fn a_screen_that_makes_no_sense_is_drawn_anyhow() {
        const FAR: u16 = u16::MAX;
        let mut painter = shot::painter(20.0).expect("a GPU, or something that acts as one");
        let cells = ["", "a", "\u{7}", "e\u{301}\u{302}", &"long ".repeat(1000), "\u{1f468}\u{200d}\u{1f469}"];
        let line = |row| Line {
            row,
            selected: Some([FAR, 1]),
            overlines: vec![[FAR, 0], [3, FAR]],
            cells: cells.iter().map(|text| cell(text, None)).collect(),
        };
        let place = |at, size, from| Placement { picture: 1, layer: Layer::Back, at, size, from };
        let span = |row, cols| Span { row, cols, current: true };
        for [col, row] in [[FAR, FAR], [0, FAR], [FAR, 0], [6, 1]] {
            let mut frame = Frame::default();
            frame.collect(1, [2, 2], &[1; 7]);
            frame.collect(2, [u32::MAX, u32::MAX], &[1; 16]);
            frame.apply(Screen { cols: FAR, rows: FAR, lines: vec![line(0)], ..Screen::default() });
            assert!(frame.cells.is_empty(), "no window is so large");
            frame.apply(Screen {
                cols: 6,
                rows: 2,
                cursor: Some(Cursor { col, row, shape: Shape::Block, blinking: true, color: [1; 3] }),
                caret: Some([col, row]),
                progress: Some(Progress { state: State::Going, percent: Some(255) }),
                lines: vec![line(0), line(1), line(FAR)],
                placements: vec![
                    place([i32::MIN, i32::MAX], [u32::MAX; 2], [[u32::MAX; 2]; 2]),
                    Placement { picture: 2, ..place([0, 0], [0, 0], [[0, 0]; 2]) },
                    Placement { picture: 3, ..place([0, 0], [1, 1], [[0, 0]; 2]) },
                ],
                matches: Some(Matches {
                    total: 0,
                    current: Some(u32::MAX),
                    spans: vec![span(FAR, [FAR, 0]), span(0, [5, FAR])],
                    looking: true,
                }),
                ..Screen::default()
            });
            let pointed = Link { address: "a".into(), start: [col, row], cells: FAR };
            let card = Card { cursor: CursorLook::Active, composing: "x", link: Some(&pointed), ..card(&frame) };
            painter.shot([100, 50], alone(&card), [&[]; 2]).expect("a picture");
        }
    }

    /// The text never fits in the atlas, and the picture makes the painter draw in layers.
    #[test]
    fn a_cell_with_no_end_after_a_picture_is_drawn_anyhow() {
        let mut painter = shot::painter(20.0).expect("a GPU, or something that acts as one");
        let placement =
            Placement { picture: 1, layer: Layer::BelowText, at: [0, 0], size: [1, 1], from: [[0, 0], [1, 1]] };
        let mut frame = Frame::default();
        frame.collect(1, [1, 1], &[255; 4]);
        let line =
            Line { row: 0, selected: None, overlines: vec![], cells: vec![cell("a", Some([1; 3])), cell("b", None)] };
        frame.apply(Screen { cols: 2, rows: 1, lines: vec![line], placements: vec![placement], ..Screen::default() });
        let marks = [Mark { at: [0, 0], size: [1, 1], color: [200, 100, 50], image: None }];
        for text in ["a".to_owned(), "a".repeat(5000), "\u{1f468}".repeat(2000)] {
            frame.cells[0].text = text.into();
            let card = card(&frame);
            let pixels = painter.shot([100, 50], alone(&card), [&marks, &[]]).expect("a picture");
            assert_eq!(pixels[..3], [200, 100, 50], "what is over the cells is still there");
        }
    }

    /// A program such as `htop` paints every cell, and covered the light that was under the letters.
    #[test]
    fn where_a_terminal_would_land_shows_over_a_program_that_paints_every_cell() {
        let mut painter = shot::painter(20.0).expect("a GPU, or something that acts as one");
        let green = [0, 215, 175];
        let frame = Frame { cols: 8, cells: vec![cell("", Some(green)); 24], ..Frame::default() };
        let card = card(&frame);
        let [wide, high] = painter.glyphs.metrics().cell.map(u32::from);
        let [width, height] = [8 * wide, 3 * high];
        let at = |pixels: &[u8], x: u32, y: u32| {
            let from = usize::try_from(4 * (y * width + x)).unwrap();
            [pixels[from], pixels[from + 1], pixels[from + 2]]
        };
        let plain = painter.shot([width, height], alone(&card), [&[], &[]]).expect("a picture");
        assert_eq!([at(&plain, width / 2, 0), at(&plain, 0, height / 2)], [green; 2], "the program paints it all");
        let area = [0, 0, width, height].map(|length| i32::try_from(length).unwrap());
        let marks = crate::block::Look::new(2.0).lands(area, [240; 3]);
        let lit = painter.shot([width, height], alone(&card), [&marks, &[]]).expect("a picture");
        for step in 0..4 {
            let edges = [
                at(&lit, width / 2, step),
                at(&lit, width / 2, height - 1 - step),
                at(&lit, step, height / 2),
                at(&lit, width - 1 - step, height / 2),
            ];
            assert_eq!(edges, [[240; 3]; 4], "{step} from the edge");
        }
        // A little of the same color is over what is inside, and the program's own shows through it.
        let inside = at(&lit, width / 2, height / 2);
        assert_ne!(inside, green, "the program doesn't cover it");
        let near = |one: u8, other: u8| one.abs_diff(other) <= 2;
        let mixed = crate::theme::mix(green, [240; 3], 28.0 / 255.0);
        assert!(inside.iter().zip(mixed).all(|(one, other)| near(*one, other)), "{inside:?} and {mixed:?}");
    }

    #[test]
    fn a_mark_shows_the_part_of_its_image_that_it_asks_for() {
        let mut painter = shot::painter(20.0).expect("a GPU, or something that acts as one");
        // A column of ink on the right, and an image with its own colors.
        let ink = Image { size: [3, 2], pixels: vec![0, 0, 255, 0, 0, 255], ..Image::default() };
        let blue = Image { size: [1, 2], colored: true, pixels: [[9, 9, 9, 255], [0, 0, 255, 255]].concat(), ..ink };
        let part = |image: &Image, from| Some(Part { image: Arc::new(image.clone()), from });
        let mark = |x, image| Mark { at: [x, 0], size: [1, 1], color: [200, 100, 50], image };
        let marks =
            [mark(0, None), mark(1, part(&ink, [1, 0])), mark(2, part(&ink, [2, 1])), mark(3, part(&blue, [0, 1]))];
        let frame = Frame::default();
        let card = card(&frame);
        let pixels = painter.shot([4, 1], alone(&card), [&marks, &[]]).expect("a picture");
        let colors: Vec<_> = pixels.chunks(4).map(|pixel| [pixel[0], pixel[1], pixel[2]]).collect();
        assert_eq!(colors, [[200, 100, 50], [0, 0, 0], [200, 100, 50], [0, 0, 255]]);
    }

    #[test]
    fn pictures_go_between_the_layers_and_stay_on_the_screen() {
        let mut painter = shot::painter(20.0).expect("a GPU, or something that acts as one");
        let [width, height] = painter.glyphs.metrics().cell.map(u32::from);
        let picture = |color: [u8; 4]| Picture::new([1, 1], &color).unwrap();
        let placement = |picture, layer, col: u32| Placement {
            picture,
            layer,
            at: [i32::try_from(col * width).unwrap(), 0],
            size: [width, 10 * height],
            from: [[0, 0], [1, 1]],
        };
        // Four cells with a background, then four without. Each group has a picture on all but the first.
        let red = Some([255, 0, 0]);
        let cells = (0..8).map(|col| cell(if col % 4 == 2 { "\u{2588}" } else { "" }, red.filter(|_| col < 4)));
        let placements = (0..8).map(|col| {
            let layer = [Layer::Back, Layer::Back, Layer::BelowText, Layer::AboveText][col as usize % 4];
            placement(if col % 4 == 0 { 9 } else { u64::from(col % 4 == 3) }, layer, col)
        });
        let pictures = [(0, picture([0, 0, 255, 255])), (1, picture([0, 255, 0, 128]))].into();
        let frame =
            Frame { cols: 8, cells: cells.collect(), placements: placements.collect(), pictures, ..Frame::default() };
        let card = card(&frame);
        let pixels = painter.shot([8 * width, 2 * height], alone(&card), [&[]; 2]).expect("a picture");
        let at = |col: u32, y: u32| {
            let start = ((y * 8 * width + col * width + width / 2) * 4) as usize;
            [pixels[start], pixels[start + 1], pixels[start + 2]]
        };
        let row: Vec<_> = (0..8).map(|col| at(col, height / 2)).collect();
        assert_eq!(row[..4], [[255, 0, 0], [255, 0, 0], [9; 3], [127, 128, 0]], "over a background");
        assert_eq!(row[4..], [[0; 3], [0, 0, 255], [9; 3], [0, 128, 0]], "over nothing");
        assert!((0..8).all(|col| at(col, height + 1) == [0; 3]), "there is one row of cells");
    }

    #[test]
    fn a_picture_is_scaled_and_shows_the_part_asked_for() {
        let mut painter = shot::painter(20.0).expect("a GPU, or something that acts as one");
        let shades = [0, 100, 200, 40].map(|level: u8| [level, level, level, 255]).concat();
        let mut show = |size: [u32; 2], from| {
            let placement = Placement { picture: 1, layer: Layer::AboveText, at: [0, 0], size, from };
            let pictures = [(1, Picture::new([4, 1], &shades).unwrap())].into();
            let frame = Frame {
                cols: 1,
                cells: vec![cell("", None)],
                placements: vec![placement],
                pictures,
                ..Frame::default()
            };
            let card = card(&frame);
            let pixels = painter.shot([4, 1], alone(&card), [&[]; 2]).expect("a picture");
            pixels.chunks(4).map(|pixel| pixel[0]).collect::<Vec<_>>()
        };
        assert_eq!(show([4, 1], [[0, 0], [4, 1]]), [0, 100, 200, 40], "as it is");
        assert_eq!(show([4, 1], [[1, 0], [2, 1]]), [75, 125, 175, 160], "twice as wide, from its middle");
    }

    /// The number of a picture has the process of its server in it, and two machines may use the same.
    #[test]
    fn a_picture_of_one_pane_is_never_shown_for_that_of_another_with_its_number() {
        let mut painter = shot::painter(20.0).expect("a GPU, or something that acts as one");
        let placement =
            Placement { picture: 1, layer: Layer::AboveText, at: [0, 0], size: [1, 1], from: [[0, 0], [1, 1]] };
        for (pane, color) in [(1, [255, 0, 0, 255]), (2, [0, 0, 255, 255]), (1, [255, 0, 0, 255])] {
            let pictures = [(1, Picture::new([1, 1], &color).unwrap())].into();
            let frame = Frame {
                cols: 1,
                cells: vec![cell("", None)],
                placements: vec![placement],
                pictures,
                ..Frame::default()
            };
            let card = Card { pane, ..card(&frame) };
            assert_eq!(painter.shot([1, 1], alone(&card), [&[]; 2]).expect("a picture"), color, "%{pane}");
        }
    }

    impl Painter {
        /// Somewhere to paint, which nobody sees.
        fn target(&self, [width, height]: [u32; 2]) -> wgpu::TextureView {
            let texture = self.device.create_texture(&wgpu::TextureDescriptor {
                label: None,
                size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: self.format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                view_formats: &[],
                texture_binding_view_dimension: None,
            });
            texture.create_view(&wgpu::TextureViewDescriptor::default())
        }
    }

    /// Each frame has 780 random characters of 20,901, in four styles: half of a large screen, in a benchmark where no
    /// cache helps.
    #[test]
    #[ignore = "it measures; run it alone, in release"]
    fn new_characters_in_every_frame() {
        const COLS: u16 = 78;
        const FRAMES: u32 = 150;
        let mut painter = shot::painter(48.0).expect("a GPU, or something that acts as one");
        let [width, height] = painter.glyphs.metrics().cell.map(u32::from);
        let size = [width * u32::from(COLS), height * 20];
        let view = painter.target(size);
        let mut seed = 1_u32;
        let mut random = |below: u32| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 8) % below
        };
        let mut times = vec![];
        for _ in 0..FRAMES {
            let cells = (0..780).flat_map(|_| {
                let mut wide = cell(&char::from_u32(0x4e00 + random(20_901)).expect("an ideograph").to_string(), None);
                let style = random(8);
                wide.look = Look { wide: true, bold: style == 0, italic: style == 1, ..Look::default() };
                [wide, cell("", None)]
            });
            let frame = Frame { cols: COLS, cells: cells.collect(), ..Frame::default() };
            let started = std::time::Instant::now();
            let card = card(&frame);
            painter.paint(&view, size, alone(&card), [&[]; 2]);
            times.push(started.elapsed());
            painter.device.poll(wgpu::PollType::wait_indefinitely()).expect("it draws");
        }
        let height = painter.glyphs.height();
        for (name, times) in [("first", &mut times[..30].to_vec()), ("last", &mut times[120..].to_vec())] {
            times.sort_unstable();
            println!("{name} 30 frames: half take {:.1?}, the slowest {:.1?}", times[15], times[29]);
        }
        println!("the atlas has {} MB", atlas_size(height) >> 20);
    }

    /// The same letters in one terminal and in four, each with a quarter of them.
    #[test]
    #[ignore = "it measures; run it alone, in release"]
    fn one_terminal_and_four() {
        const FRAMES: u32 = 300;
        let mut painter = shot::painter(26.0).expect("a GPU, or something that acts as one");
        let [width, height] = painter.glyphs.metrics().cell;
        let frame = |cols: u16, rows: u16, turn: u32| {
            let letters = (0..u32::from(cols) * u32::from(rows)).map(|at| char::from(b'!' + ((at + turn) % 90) as u8));
            Frame { cols, cells: letters.map(|letter| cell(&letter.to_string(), None)).collect(), ..Frame::default() }
        };
        let size = [u32::from(width) * 160, u32::from(height) * 48];
        let target = painter.target(size);
        for (many, [cols, rows]) in [(1, [160, 48]), (4, [80, 24])] {
            let mut times = vec![];
            for turn in 0..FRAMES {
                let frames: Vec<_> = (0..many).map(|one| frame(cols, rows, turn + one)).collect();
                let cards = frames.iter().zip(0_u16..).map(|(frame, at)| {
                    let origin = [at % 2 * cols * width, at / 2 * rows * height].map(u16::cast_signed);
                    Card { pane: at.into(), origin, ..card(frame) }
                });
                let (started, cards) = (std::time::Instant::now(), cards.collect::<Vec<_>>());
                painter.paint(&target, size, Scene { background: [0; 3], cards: &cards }, [&[]; 2]);
                times.push(started.elapsed());
                painter.device.poll(wgpu::PollType::wait_indefinitely()).expect("it draws");
            }
            times.drain(..30);
            times.sort_unstable();
            println!("{many}: half take {:.1?}, the slowest in a hundred {:.1?}", times[135], times[267]);
        }
    }

    fn busy_frame(width: u32, height: u32) -> Frame {
        let red = Some([90, 0, 0]);
        let texts = ["a", "B", "\u{f09b}", "", "é", "\u{1f468}", "", "=>", "x", "\u{2588}", "w", " "];
        let cells = (0..240_usize).map(|at| {
            let mut cell = cell(texts[at % 12], red.filter(|_| at % 7 < 2));
            cell.look.wide = at % 12 == 5;
            cell.look.bold = at % 5 == 0;
            cell.look.italic = at % 9 == 0;
            cell.look.strikethrough = at % 11 == 0;
            cell.underline = (at % 13 == 0).then_some((Underline::Curly, [0, 200, 0]));
            cell
        });
        let placement = |picture, layer, col: u32| Placement {
            picture,
            layer,
            at: [i32::try_from(col * width).unwrap(), 0],
            size: [3 * width, 20 * height],
            from: [[0, 0], [1, 1]],
        };
        Frame {
            cols: 24,
            cells: cells.collect(),
            background: [12, 14, 30],
            foreground: [200; 3],
            cursor: Some(Cursor { col: 4, row: 3, shape: Shape::Block, blinking: false, color: [250, 120, 10] }),
            caret: Some([4, 3]),
            selected: (0..10).map(|row| (row == 2).then_some([1, 9])).collect(),
            overlines: (0..10).map(|row| if row == 5 { vec![[2, 6]] } else { vec![] }).collect(),
            placements: vec![
                placement(1, Layer::Back, 1),
                placement(2, Layer::BelowText, 8),
                placement(1, Layer::AboveText, 20),
            ],
            pictures: [
                (1, Picture::new([1, 1], &[0, 0, 255, 128]).unwrap()),
                (2, Picture::new([1, 1], &[0, 255, 0, 255]).unwrap()),
            ]
            .into(),
            ..Frame::default()
        }
    }

    #[test]
    fn each_of_several_cards_looks_as_it_would_alone_in_its_place() {
        const SIZE: [u32; 2] = [1200, 900];
        let mut painter = shot::painter(26.0).expect("a GPU, or something that acts as one");
        let [width, height] = painter.glyphs.metrics().cell.map(u32::from);
        let frame = busy_frame(width, height);
        // In another program the same number is another picture.
        let mut other = busy_frame(width, height);
        other.background = [40, 0, 0];
        other.pictures.insert(2, Picture::new([1, 1], &[255, 0, 255, 255]).unwrap());
        let plain = frame.without_pictures();
        let behind = [Mark { at: [600, 0], size: [600, 440], color: other.background, image: None }];
        let first = Card { origin: [20, 30], ..card(&frame) };
        let cards = [
            first,
            Card { pane: 2, behind: &behind, cursor: CursorLook::Idle, origin: [620, 30], ..card(&other) },
            Card { pane: 3, cursor: CursorLook::Active, composing: "\u{b4}", origin: [20, 470], ..card(&plain) },
            Card { pane: 4, cursor: CursorLook::Active, origin: [620, 470], ..first },
        ];
        let background = frame.background;
        let marks = [Mark { at: [590, 440], size: [20, 20], color: [200, 100, 50], image: None }];
        let all = painter.shot(SIZE, Scene { background, cards: &cards }, [&marks, &[]]).expect("a picture");
        assert_ne!(painter.layers[0], painter.layers[1]);
        // Each in its quarter, without the mark in the middle.
        let quarter = |pixels: &[u8], [right, low]: [usize; 2]| {
            let rows = pixels.chunks(SIZE[0] as usize * 4).skip(low * 460).take(430);
            rows.flat_map(|row| &row[right * 615 * 4..][..585 * 4]).copied().collect::<Vec<_>>()
        };
        for (card, place) in cards.into_iter().zip([[0, 0], [1, 0], [0, 1], [1, 1]]) {
            let alone = Scene { background, cards: &[card] };
            let alone = painter.shot(SIZE, alone, [&[]; 2]).expect("a picture");
            assert!(quarter(&all, place) == quarter(&alone, place), "%{}", card.pane);
        }
        let at = |x: usize, y: usize| all[(y * SIZE[0] as usize + x) * 4..][..3].to_vec();
        assert_eq!([at(5, 5), at(605, 5), at(600, 450)], [[12, 14, 30], [40, 0, 0], [200, 100, 50]]);
    }

    /// As one has for a moment when it gets less room, and for as long as another window shows it.
    #[test]
    fn a_frame_of_another_size_stays_inside_of_its_border_with_its_pictures() {
        const SIZE: [u32; 2] = [1200, 900];
        let mut painter = shot::painter(26.0).expect("a GPU, or something that acts as one");
        let [width, height] = painter.glyphs.metrics().cell.map(u32::from);
        let frame = busy_frame(width, height);
        for pictures in [true, false] {
            let plain = frame.without_pictures();
            let frame = if pictures { &frame } else { &plain };
            let wide = Card { origin: [60, 60], ..card(frame) };
            let small = [40, 40, 100, 90];
            let background = frame.background;
            let mut shot =
                |card: &[Card<'_>]| painter.shot(SIZE, Scene { background, cards: card }, [&[]; 2]).expect("a picture");
            let (all, cut) = (shot(&[wide]), shot(&[Card { area: Some(small), ..wide }]));
            let (mut inside, mut outside) = (0, 0);
            for (index, (one, other)) in all.chunks(4).zip(cut.chunks(4)).enumerate() {
                let [x, y] = [index % SIZE[0] as usize, index / SIZE[0] as usize];
                if (40..140).contains(&x) && (40..130).contains(&y) {
                    assert_eq!(one, other, "{x} {y}");
                    inside += usize::from(one[..3] != background);
                } else {
                    assert_eq!(other[..3], background, "{x} {y}");
                    outside += usize::from(one[..3] != background);
                }
            }
            assert!(inside > 0 && outside > 0, "there was something to cut: {inside} {outside}");
        }
    }

    #[test]
    fn an_area_out_of_the_target_has_no_pixel_of_it() {
        assert_eq!(within([10, 20, 30, 40], [100, 100]), [10..40, 20..60]);
        assert_eq!(within([-10, 90, 30, 40], [100, 100]), [0..20, 90..100]);
        assert_eq!(within([200, 5, 10, -3], [100, 100]), [100..100, 5..5]);
        assert_eq!([common(&(0..5), &(3..9)), common(&(0..2), &(3..9))], [3..5, 3..3]);
    }
}
