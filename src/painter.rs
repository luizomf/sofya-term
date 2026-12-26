//! Draws a [`Frame`] with one instanced draw call: backgrounds, then characters, then
//! the cursor.

use bytemuck::{Pod, Zeroable};
use libghostty_vt::terminal::CursorStyle;

use crate::{
    frame::{Cell, Frame, Look, Rgb},
    glyphs::{ATLAS, Glyph, Glyphs, Upload},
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

    const fn glyph(position: [i16; 2], glyph: Glyph, height: u16, color: Rgb) -> Self {
        let color = if glyph.colored { [255; 3] } else { color };
        Self { position, size: [glyph.width, height], source: glyph.at, color: opaque(color) }
    }
}

const fn opaque([r, g, b]: Rgb) -> [u8; 4] {
    [r, g, b, 255]
}

/// Lets the CPU write where the GPU reads, on machines where they share memory.
pub const IN_PLACE: wgpu::Features = wgpu::Features::MAPPABLE_PRIMARY_BUFFERS;

/// How to show the cursor right now, whatever style the program chose.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CursorLook {
    Hidden,
    /// The window has the keyboard.
    Active,
    /// It doesn't: an outline.
    Idle,
}

/// Everything there is to paint.
#[derive(Clone, Copy, Debug)]
pub struct Scene<'a> {
    pub frame: &'a Frame,
    pub cursor: CursorLook,
    /// What an input method is still composing, such as an accent waiting for its letter.
    pub composing: &'a str,
    /// Around the text, in pixels.
    pub margin: i16,
}

pub struct Painter {
    device: wgpu::Device,
    queue: wgpu::Queue,
    format: wgpu::TextureFormat,
    pipeline: wgpu::RenderPipeline,
    view: wgpu::Buffer,
    /// What `view` holds.
    viewed: [u32; 2],
    atlas: wgpu::Texture,
    bindings: wgpu::BindGroup,
    glyphs: Glyphs,
    /// Kept between frames for its memory.
    quads: Vec<Quad>,
}

impl Painter {
    pub fn new(device: wgpu::Device, queue: wgpu::Queue, format: wgpu::TextureFormat, font_size: f32) -> Self {
        let shader = device.create_shader_module(wgpu::include_wgsl!("painter.wgsl"));
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("cells"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: None,
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: size_of::<Quad>() as u64,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &Quad::ATTRIBUTES,
                })],
            },
            primitive: wgpu::PrimitiveState { topology: wgpu::PrimitiveTopology::TriangleStrip, ..Default::default() },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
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
        });
        let view = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("view"),
            size: size_of::<[f32; 2]>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let atlas = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("characters"),
            size: wgpu::Extent3d { width: ATLAS, height: ATLAS, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let bindings = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("cells"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: view.as_entire_binding() },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(
                        &atlas.create_view(&wgpu::TextureViewDescriptor::default()),
                    ),
                },
            ],
        });
        Self {
            device,
            queue,
            format,
            pipeline,
            view,
            atlas,
            bindings,
            viewed: [0, 0],
            glyphs: Glyphs::new(font_size),
            quads: vec![],
        }
    }

    /// Sets the size of the font, in physical pixels, and returns the size of a cell.
    pub fn set_font_size(&mut self, size: f32) -> [u16; 2] {
        #[expect(clippy::float_cmp, reason = "the same setting gives the same number")]
        if self.glyphs.size() != size {
            self.glyphs.resize(size);
        }
        self.glyphs.cell()
    }

    /// Paints `scene` over the whole of `target`, which is `size` pixels.
    pub fn paint(&mut self, target: &wgpu::TextureView, size: [u32; 2], scene: Scene<'_>) {
        let quads = self.prepare(size, scene);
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
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.bindings, &[]);
        pass.set_vertex_buffer(0, quads.slice(..));
        pass.draw(0..4, 0..u32::try_from(self.quads.len()).unwrap_or(u32::MAX));
        drop(pass);
        self.queue.submit([encoder.finish()]);
    }

    pub fn present(&self, texture: wgpu::SurfaceTexture) {
        self.queue.present(texture);
    }

    /// Paints `scene` out of sight and returns its pixels, four bytes each.
    pub fn shot(&mut self, [width, height]: [u32; 2], scene: Scene<'_>) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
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
        self.paint(&texture.create_view(&wgpu::TextureViewDescriptor::default()), [width, height], scene);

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

    /// Uploads what the draw call needs and returns the quads.
    ///
    /// `Queue::write_buffer` would copy through the GPU, and one copy a frame is enough for
    /// Metal's driver to hold 160 MB more. So that's only for what rarely changes, and the
    /// quads are written in place, in a buffer of their own.
    fn prepare(&mut self, size: [u32; 2], scene: Scene<'_>) -> wgpu::Buffer {
        let mut uploads = vec![];
        if compose(scene, &mut self.glyphs, &mut uploads, &mut self.quads).is_none() {
            // Full: start over with only what this frame uses. If even that doesn't fit, the rest stays blank.
            self.glyphs.clear();
            uploads.clear();
            let _ = compose(scene, &mut self.glyphs, &mut uploads, &mut self.quads);
        }
        let height = self.glyphs.cell()[1];
        for upload in &uploads {
            self.upload(upload, height);
        }
        if self.viewed != size {
            self.viewed = size;
            #[expect(clippy::cast_precision_loss, reason = "no screen has 16 million pixels a side")]
            self.queue.write_buffer(&self.view, 0, bytemuck::bytes_of(&size.map(|side| side as f32)));
        }
        quad_buffer(&self.device, &self.quads)
    }

    fn upload(&self, Upload { glyph, pixels }: &Upload, height: u16) {
        let [x, y] = glyph.at.map(u32::from);
        self.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &self.atlas,
                mip_level: 0,
                origin: wgpu::Origin3d { x, y, z: 0 },
                aspect: wgpu::TextureAspect::All,
            },
            pixels,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(u32::from(glyph.width) * 4),
                rows_per_image: None,
            },
            wgpu::Extent3d { width: glyph.width.into(), height: height.into(), depth_or_array_layers: 1 },
        );
    }
}

fn quad_buffer(device: &wgpu::Device, quads: &[Quad]) -> wgpu::Buffer {
    let bytes = bytemuck::cast_slice(quads);
    let in_place = device.features().contains(IN_PLACE);
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("quads"),
        // Never empty, which isn't allowed.
        size: (bytes.len() + size_of::<Quad>()) as u64,
        usage: wgpu::BufferUsages::VERTEX
            | if in_place { wgpu::BufferUsages::MAP_WRITE } else { wgpu::BufferUsages::empty() },
        mapped_at_creation: true,
    });
    let mapped = buffer.get_mapped_range_mut(..bytes.len() as u64);
    mapped.expect("it was created mapped").copy_from_slice(bytes);
    buffer.unmap();
    buffer
}

/// Turns the frame into rectangles. None when the atlas has no room for one of its characters.
fn compose(scene: Scene<'_>, glyphs: &mut Glyphs, uploads: &mut Vec<Upload>, quads: &mut Vec<Quad>) -> Option<()> {
    let Scene { frame, cursor: look, composing, margin } = scene;
    let [width, height] = glyphs.cell();
    let place = |col: usize, row: usize| {
        let along = |index: usize, step: u16| {
            i16::try_from(index * usize::from(step)).unwrap_or(i16::MAX).saturating_add(margin)
        };
        [along(col, width), along(row, height)]
    };
    quads.clear();
    quads.push(Quad::solid([0, 0], [u16::MAX >> 1; 2], frame.background));

    for (y, row) in frame.rows().enumerate() {
        let mut x = 0;
        for run in row.chunk_by(|a, b| a.bg == b.bg) {
            if let Some(color) = run[0].bg {
                let cells = u16::try_from(run.len()).unwrap_or(u16::MAX);
                quads.push(Quad::solid(place(x, y), [width.saturating_mul(cells), height], color));
            }
            x += run.len();
        }
    }
    let mut write = |cell: &Cell, at: [i16; 2], color: Rgb, quads: &mut Vec<Quad>| {
        let look = cell.look;
        if !cell.text.is_empty() && cell.text != " " {
            let glyph = glyphs.find(&cell.text, look.bold, look.italic, look.wide, uploads)?;
            quads.push(Quad::glyph(at, glyph, height, color));
        }
        let line = (height / 14).max(1);
        for (wanted, down) in [(look.underline, height - 2 * line), (look.strikethrough, height / 2)] {
            if wanted {
                quads.push(Quad::solid(below(at, down), [width, line], color));
            }
        }
        Some(())
    };
    for (y, row) in frame.rows().enumerate() {
        for (x, cell) in row.iter().enumerate() {
            write(cell, place(x, y), cell.fg, quads)?;
        }
    }

    let Some(cursor) = frame.cursor.filter(|_| look != CursorLook::Hidden) else { return Some(()) };
    let (x, y) = (usize::from(cursor.col), usize::from(cursor.row));
    let Some(cell) = frame.cells.get(y * usize::from(frame.cols) + x) else { return Some(()) };
    let at = place(x, y);
    if !composing.is_empty() {
        for (offset, character) in composing.chars().enumerate() {
            let at = place(x + offset, y);
            quads.push(Quad::solid(at, [width, height], frame.background));
            let look = Look { underline: true, ..Look::default() };
            write(&Cell { text: character.into(), look, ..Cell::default() }, at, frame.foreground, quads)?;
        }
        return Some(());
    }
    let line = (height / 14).max(1);
    let wide = if cell.look.wide { 2 * width } else { width };
    let style = if look == CursorLook::Idle { CursorStyle::BlockHollow } else { cursor.style };
    let mut solid = |at, size| quads.push(Quad::solid(at, size, frame.foreground));
    match style {
        CursorStyle::Bar => solid(at, [line, height]),
        CursorStyle::Underline => solid(below(at, height - line), [wide, line]),
        CursorStyle::BlockHollow => {
            solid(at, [wide, line]);
            solid(below(at, height - line), [wide, line]);
            solid(at, [line, height]);
            solid([at[0].saturating_add_unsigned(wide - line), at[1]], [line, height]);
        }
        _ => {
            solid(at, [wide, height]);
            write(cell, at, cell.bg.unwrap_or(frame.background), quads)?;
        }
    }
    Some(())
}

const fn below([x, y]: [i16; 2], pixels: u16) -> [i16; 2] {
    [x, y.saturating_add_unsigned(pixels)]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frame::Cursor;

    fn quads(frame: &Frame, cursor: CursorLook) -> Vec<Quad> {
        let mut quads = vec![];
        compose(Scene { frame, cursor, composing: "", margin: 5 }, &mut Glyphs::new(20.0), &mut vec![], &mut quads)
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
        let [width, height] = Glyphs::new(20.0).cell();
        let drawn = quads(&frame, CursorLook::Hidden);
        assert_eq!(drawn.len(), 3, "the window, and two runs of red");
        assert_eq!(drawn[1], Quad::solid([5, 5], [2 * width, height], [255, 0, 0]));
        assert_eq!(drawn[2].size, [width, height]);
    }

    #[test]
    fn a_block_cursor_keeps_the_character_under_it_readable() {
        let cursor = Cursor { col: 0, row: 0, style: CursorStyle::Block, blinking: false };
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
}
