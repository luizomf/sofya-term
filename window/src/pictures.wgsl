// // Draws a picture, or a part of one, at any size.

// // Row by row, with four bytes for each pixel.
@group(0) @binding(0) var<storage, read> pixels: array<u32>;

struct Tile {
    // // The corner and the size, on a target that goes from 0 to 1.
    @location(0) place: vec4<f32>,
    // // The corner and the size of the part to show, in pixels of the picture.
    @location(1) source: vec4<f32>,
    @location(2) picture: vec2<u32>,
}

struct Corner {
    @builtin(position) position: vec4<f32>,
    @location(0) texel: vec2<f32>,
    @location(1) @interpolate(flat) picture: vec2<u32>,
}

@vertex
fn vertex(@builtin(vertex_index) index: u32, tile: Tile) -> Corner {
    let corner = vec2<f32>(f32(index & 1u), f32(index >> 1u));
    let place = tile.place.xy + corner * tile.place.zw;
    var out: Corner;
    out.position = vec4<f32>(place.x * 2.0 - 1.0, 1.0 - place.y * 2.0, 0.0, 1.0);
    out.texel = tile.source.xy + corner * tile.source.zw;
    out.picture = tile.picture;
    return out;
}

// // Outside of the picture, takes the nearest pixel of its edge.
fn pixel(at: vec2<f32>, picture: vec2<u32>) -> vec4<f32> {
    let inside = vec2<u32>(clamp(at, vec2<f32>(0.0), vec2<f32>(picture - 1u)));
    return unpack4x8unorm(pixels[inside.y * picture.x + inside.x]);
}

@fragment
fn fragment(in: Corner) -> @location(0) vec4<f32> {
    let at = in.texel - 0.5;
    let first = floor(at);
    let past = at - first;
    let above = mix(pixel(first, in.picture), pixel(first + vec2<f32>(1.0, 0.0), in.picture), past.x);
    let below = mix(pixel(first + vec2<f32>(0.0, 1.0), in.picture), pixel(first + 1.0, in.picture), past.x);
    let color = mix(above, below, past.y);
    return vec4<f32>(color.rgb * color.a, color.a);
}
