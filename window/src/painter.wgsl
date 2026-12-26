// Every rectangle on the screen, a background or a character, is one instance.

struct View {
    size: vec2<f32>,
}

@group(0) @binding(0) var<uniform> view: View;
@group(0) @binding(1) var<storage, read> atlas: array<u32>;

const ATLAS_WIDTH: u32 = 1024u;

struct Quad {
    @location(0) position: vec2<i32>,
    @location(1) size: vec2<u32>,
    @location(2) source: vec2<u32>,
    @location(3) color: vec4<f32>,
}

struct Corner {
    @builtin(position) position: vec4<f32>,
    @location(0) texel: vec2<f32>,
    @location(1) @interpolate(flat) solid: u32,
    @location(2) @interpolate(flat) color: vec4<f32>,
}

// Outside the atlas: a plain rectangle.
const SOLID: u32 = 0xffffu;

@vertex
fn vertex(@builtin(vertex_index) index: u32, quad: Quad) -> Corner {
    let corner = vec2<f32>(f32(index & 1u), f32(index >> 1u)) * vec2<f32>(quad.size);
    let place = (vec2<f32>(quad.position) + corner) / view.size;
    var out: Corner;
    out.position = vec4<f32>(place.x * 2.0 - 1.0, 1.0 - place.y * 2.0, 0.0, 1.0);
    out.texel = vec2<f32>(quad.source) + corner;
    out.solid = u32(quad.source.x == SOLID);
    out.color = quad.color;
    return out;
}

@fragment
fn fragment(in: Corner) -> @location(0) vec4<f32> {
    if in.solid == 1u {
        return in.color;
    }
    let texel = vec2<u32>(in.texel);
    return in.color * unpack4x8unorm(atlas[texel.y * ATLAS_WIDTH + texel.x]);
}
