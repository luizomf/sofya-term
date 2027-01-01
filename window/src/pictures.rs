//! Draws the pictures of a frame. Until there's one, this holds no memory.

use std::{collections::HashMap, ops::Range};

use bytemuck::{Pod, Zeroable};
use sofya_wire::{Layer, Picture, Placement};

use crate::painter::{Card, filled_buffer};

/// A placement, as the shader reads it.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Tile {
    place: [f32; 4],
    source: [f32; 4],
    picture: [u32; 2],
}

impl Tile {
    const ATTRIBUTES: [wgpu::VertexAttribute; 3] =
        wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x4, 2 => Uint32x2];

    #[expect(clippy::cast_precision_loss, reason = "past 16 million pixels, nobody sees the difference")]
    fn new(placement: &Placement, picture: [u32; 2], target: [u32; 2], origin: [i16; 2]) -> Self {
        let Placement { at, size, from: [corner, part], .. } = placement;
        let along = |axis: usize, pixels: f32| pixels / target[axis] as f32;
        let start = |axis: usize| along(axis, at[axis] as f32 + f32::from(origin[axis]));
        Self {
            place: [start(0), start(1), along(0, size[0] as f32), along(1, size[1] as f32)],
            source: [corner[0], corner[1], part[0], part[1]].map(|side| side as f32),
            picture,
        }
    }
}

/// A pane and the number of a picture in it, since servers of two machines may use the same number.
type Name = (u32, u64);

/// Where a picture goes: the place of its card in the scene, and the layer there.
struct Placed {
    card: usize,
    layer: Layer,
    picture: Name,
}

pub struct Pictures {
    device: wgpu::Device,
    format: wgpu::TextureFormat,
    pipeline: Option<wgpu::RenderPipeline>,
    /// The pictures of the last frame, on the GPU.
    known: HashMap<Name, wgpu::BindGroup>,
    tiles: Vec<Placed>,
    places: Option<wgpu::Buffer>,
}

impl Pictures {
    pub fn new(device: wgpu::Device, format: wgpu::TextureFormat) -> Self {
        Self { device, format, pipeline: None, known: HashMap::new(), tiles: vec![], places: None }
    }

    /// Uploads the pictures of these cards, and drops all others.
    pub fn prepare(&mut self, cards: &[Card<'_>], target: [u32; 2]) {
        self.tiles.clear();
        self.places = None;
        self.known.retain(|(pane, picture), _| {
            let mut placements = cards.iter().filter(|card| card.pane == *pane).flat_map(|card| &card.frame.placements);
            placements.any(|placement| placement.picture == *picture)
        });
        let mut places = vec![];
        for (index, &Card { pane, frame, origin, .. }) in cards.iter().enumerate() {
            for placement in &frame.placements {
                let Some(picture) = frame.pictures.get(&placement.picture) else { continue };
                let name = (pane, placement.picture);
                if !self.known.contains_key(&name) {
                    let Some(group) = self.upload(picture) else { continue };
                    self.known.insert(name, group);
                }
                places.push(Tile::new(placement, picture.size, target, origin));
                self.tiles.push(Placed { card: index, layer: placement.layer, picture: name });
            }
        }
        if !places.is_empty() {
            let bytes = bytemuck::cast_slice(&places);
            self.places = Some(filled_buffer(&self.device, wgpu::BufferUsages::VERTEX, bytes));
        }
    }

    /// None if the number of pixels is wrong, or more than the GPU takes.
    fn upload(&mut self, Picture { size, pixels }: &Picture) -> Option<wgpu::BindGroup> {
        let whole = u64::from(size[0]).checked_mul(size[1].into())?.checked_mul(4)?;
        let most = self.device.limits().max_storage_buffer_binding_size;
        if pixels.is_empty() || pixels.len() as u64 != whole || whole > most {
            return None;
        }
        let pipeline = self.pipeline.get_or_insert_with(|| new_pipeline(&self.device, self.format));
        // Written in place, for the same reason as the atlas: see `Painter::prepare`.
        let buffer = filled_buffer(&self.device, wgpu::BufferUsages::STORAGE, pixels);
        Some(self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("picture"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: buffer.as_entire_binding() }],
        }))
    }

    pub const fn is_empty(&self) -> bool {
        self.tiles.is_empty()
    }

    /// Draws the pictures of a layer of a card, only inside of these pixels: the rest of the window isn't the program's.
    pub fn draw(&self, pass: &mut wgpu::RenderPass<'_>, card: usize, layer: Layer, [across, down]: [Range<u32>; 2]) {
        let (Some(pipeline), Some(places)) = (&self.pipeline, &self.places) else { return };
        if across.is_empty() || down.is_empty() {
            return;
        }
        pass.set_pipeline(pipeline);
        pass.set_vertex_buffer(0, places.slice(..));
        pass.set_scissor_rect(across.start, down.start, across.end - across.start, down.end - down.start);
        for (index, tile) in (0..).zip(&self.tiles).filter(|(_, tile)| tile.card == card && tile.layer == layer) {
            pass.set_bind_group(0, &self.known[&tile.picture], &[]);
            pass.draw(0..4, index..index + 1);
        }
    }
}

fn new_pipeline(device: &wgpu::Device, format: wgpu::TextureFormat) -> wgpu::RenderPipeline {
    let shader = device.create_shader_module(wgpu::include_wgsl!("pictures.wgsl"));
    crate::painter::new_pipeline(
        device,
        &shader,
        format,
        wgpu::VertexBufferLayout {
            array_stride: size_of::<Tile>() as u64,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &Tile::ATTRIBUTES,
        },
    )
}
