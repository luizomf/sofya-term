// // Every rectangle on the screen, for a background or a character, is one instance.

struct View {
    size: vec2<f32>,
}

@group(0) @binding(0) var<uniform> view: View;
// // Rows of 4096 bytes. A pixel is one byte, for how much ink there is, or four, for its own color.
@group(0) @binding(1) var<storage, read> atlas: array<u32>;

const ROW: u32 = 4096u;

struct Quad {
    @location(0) position: vec2<i32>,
    @location(1) size: vec2<u32>,
    @location(2) source: vec2<u32>,
    @location(3) color: vec4<f32>,
}

struct Corner {
    @builtin(position) position: vec4<f32>,
    @location(0) texel: vec2<f32>,
    @location(1) @interpolate(flat) source: vec2<u32>,
    @location(2) @interpolate(flat) color: vec4<f32>,
}

// // Instead of a place in the atlas: a rectangle in one color.
const SOLID: u32 = 0xffffu;

@vertex
fn vertex(@builtin(vertex_index) index: u32, quad: Quad) -> Corner {
    let corner = vec2<f32>(f32(index & 1u), f32(index >> 1u)) * vec2<f32>(quad.size);
    let place = (vec2<f32>(quad.position) + corner) / view.size;
    var out: Corner;
    out.position = vec4<f32>(place.x * 2.0 - 1.0, 1.0 - place.y * 2.0, 0.0, 1.0);
    out.texel = corner;
    out.source = quad.source;
    out.color = quad.color;
    return out;
}

@fragment
fn fragment(in: Corner) -> @location(0) vec4<f32> {
    if in.source.x == SOLID {
        return in.color;
    }
    let texel = vec2<u32>(in.texel);
    let row = (in.source.y + texel.y) * ROW + in.source.x;
    if in.color.a == 0.0 {
        return unpack4x8unorm(atlas[row / 4u + texel.x]);
    }
    let byte = row + texel.x;
    return in.color * unpack4x8unorm(atlas[byte / 4u])[byte % 4u];
}
