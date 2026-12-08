struct TransitionUniforms {
    // [progress 0..1, mode 0..5, pad, pad]
    // mode: 0=cut, 1=fade, 2=slide_left, 3=slide_right, 4=obsidian_wipe, 5=zoom
    params: vec4<f32>,
};

@group(0) @binding(0) var<uniform> u: TransitionUniforms;
@group(0) @binding(1) var tex_a: texture_2d<f32>;
@group(0) @binding(2) var tex_b: texture_2d<f32>;
@group(0) @binding(3) var samp: sampler;

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) vid: u32) -> VsOut {
    var pts = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 0.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(0.0, 1.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(1.0, 1.0),
        vec2<f32>(0.0, 1.0),
    );
    let c = pts[vid];
    var out: VsOut;
    out.pos = vec4<f32>(c.x * 2.0 - 1.0, 1.0 - c.y * 2.0, 0.0, 1.0);
    out.uv = c;
    return out;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let raw_t = clamp(u.params.x, 0.0, 1.0);
    // Smooth cubic ease-in-out
    let t = raw_t * raw_t * (3.0 - 2.0 * raw_t);
    let mode = i32(round(u.params.y));

    if (mode == 0) {
        // Cut
        if (raw_t >= 0.5) {
            return textureSampleLevel(tex_b, samp, in.uv, 0.0);
        }
        return textureSampleLevel(tex_a, samp, in.uv, 0.0);
    }

    if (mode == 2) {
        // Slide Left (Scene B enters from right) — uses textureSampleLevel for WGSL uniform-flow compliance
        let split = 1.0 - t;
        if (in.uv.x < split) {
            return textureSampleLevel(tex_a, samp, vec2<f32>(in.uv.x + t, in.uv.y), 0.0);
        }
        return textureSampleLevel(tex_b, samp, vec2<f32>(in.uv.x - split, in.uv.y), 0.0);
    }

    if (mode == 3) {
        // Slide Right (Scene B enters from left)
        if (in.uv.x < t) {
            return textureSampleLevel(tex_b, samp, vec2<f32>(in.uv.x + (1.0 - t), in.uv.y), 0.0);
        }
        return textureSampleLevel(tex_a, samp, vec2<f32>(in.uv.x - t, in.uv.y), 0.0);
    }

    if (mode == 4) {
        // Signature Obsidian Wipe with Cyber Cyan -> Quantum Violet glowing laser edge
        let edge = mix(-0.12, 1.12, t);
        let diag = in.uv.x * 0.88 + in.uv.y * 0.12;
        let mask = smoothstep(edge - 0.055, edge + 0.055, diag);
        let ca = textureSampleLevel(tex_a, samp, in.uv, 0.0);
        let cb = textureSampleLevel(tex_b, samp, in.uv, 0.0);
        var blended = mix(cb, ca, mask);

        let beam = exp(-pow((diag - edge) * 34.0, 2.0)) * sin(t * 3.14159265);
        let glow_col = mix(vec3<f32>(0.133, 0.827, 0.933), vec3<f32>(0.545, 0.361, 0.965), in.uv.y);
        blended = vec4<f32>(clamp(blended.rgb + glow_col * beam * 0.75, vec3<f32>(0.0), vec3<f32>(1.0)), 1.0);
        return blended;
    }

    if (mode == 5) {
        // Zoom Fade
        let scale_a = 1.0 + t * 0.12;
        let uv_a = (in.uv - vec2<f32>(0.5)) / scale_a + vec2<f32>(0.5);
        let ca = textureSampleLevel(tex_a, samp, clamp(uv_a, vec2<f32>(0.0), vec2<f32>(1.0)), 0.0);
        let cb = textureSampleLevel(tex_b, samp, in.uv, 0.0);
        return mix(ca, cb, t);
    }

    // Default: Smooth Fade (mode == 1)
    let ca = textureSampleLevel(tex_a, samp, in.uv, 0.0);
    let cb = textureSampleLevel(tex_b, samp, in.uv, 0.0);
    return mix(ca, cb, t);
}
