// Fullscreen quad mapped onto an aspect-correct viewport rectangle.
// The rectangle is supplied in NDC by the CPU (see emerald_common::fit_viewport).

struct Params {
    // left, top, right, bottom in NDC (top is +1, bottom is -1)
    rect: vec4f,
};

@group(0) @binding(0) var frame_tex: texture_2d<f32>;
@group(0) @binding(1) var frame_sampler: sampler;
@group(1) @binding(0) var<uniform> params: Params;

struct VertexOut {
    @builtin(position) position: vec4f,
    @location(0) uv: vec2f,
};

@vertex
fn vs_main(@location(0) corner: vec2f) -> VertexOut {
    var out: VertexOut;
    let x = mix(params.rect.x, params.rect.z, corner.x);
    let y = mix(params.rect.y, params.rect.w, corner.y);
    out.position = vec4f(x, y, 0.0, 1.0);
    out.uv = corner;
    return out;
}

@fragment
fn fs_main(in: VertexOut) -> @location(0) vec4f {
    return textureSample(frame_tex, frame_sampler, in.uv);
}
