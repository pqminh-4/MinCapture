struct LayerUniforms {
    // [x_px, y_px, w_px, h_px] in canvas pixel coordinates (full uncropped transform box)
    rect_px: vec4<f32>,
    // [canvas_w, canvas_h, flip_h, flip_v]
    canvas_flip: vec4<f32>,
    // [crop_l, crop_t, crop_r, crop_b] in 0..0.45
    crop: vec4<f32>,
    // [opacity, corner_radius_px, border_width_px, chroma_enabled]
    style: vec4<f32>,
    // [border_r, border_g, border_b, brightness]
    border_bright: vec4<f32>,
    // [contrast, saturation, gamma, spill_reduction]
    color_adj: vec4<f32>,
    // [key_r, key_g, key_b, similarity]
    chroma_key: vec4<f32>,
    // [smoothness, rotation_rad, glow_pad_px, pad]
    chroma_extra: vec4<f32>,
};

@group(0) @binding(0) var<uniform> u: LayerUniforms;
@group(0) @binding(1) var src_tex: texture_2d<f32>;
@group(0) @binding(2) var src_samp: sampler;

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    // Local pixel coordinates relative to cropped box center (may extend into glow_pad)
    @location(0) local_px: vec2<f32>,
    // Cropped box size in pixels
    @location(1) box_size: vec2<f32>,
    @location(2) sample_uv: vec2<f32>,
    @location(3) local_uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) vid: u32) -> VsOut {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 0.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(0.0, 1.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(1.0, 1.0),
        vec2<f32>(0.0, 1.0),
    );
    let c = corners[vid];

    // Shrink drawn box by normalized edge crop fractions so cropping trims without stretching
    let cl = clamp(u.crop.x, 0.0, 0.45);
    let ct = clamp(u.crop.y, 0.0, 0.45);
    let cr = clamp(u.crop.z, 0.0, 0.45);
    let cb = clamp(u.crop.w, 0.0, 0.45);

    let cropped_x = u.rect_px.x + cl * u.rect_px.z;
    let cropped_y = u.rect_px.y + ct * u.rect_px.w;
    let cropped_w = max(u.rect_px.z * max(1.0 - cl - cr, 0.05), 1.0);
    let cropped_h = max(u.rect_px.w * max(1.0 - ct - cb, 0.05), 1.0);

    // Expand quad slightly when Obsidian border/glow is active so outer glow renders beyond edges
    let glow_pad = max(u.chroma_extra.z, 0.0);
    let half_box = vec2<f32>(cropped_w * 0.5, cropped_h * 0.5);
    let half_exp = half_box + vec2<f32>(glow_pad, glow_pad);

    let local_px = (c * 2.0 - vec2<f32>(1.0, 1.0)) * half_exp;

    // Apply 2D rotation around cropped box center
    let rot = u.chroma_extra.y;
    let cos_r = cos(rot);
    let sin_r = sin(rot);
    let rot_px = vec2<f32>(
        local_px.x * cos_r - local_px.y * sin_r,
        local_px.x * sin_r + local_px.y * cos_r,
    );

    let center_x = cropped_x + half_box.x;
    let center_y = cropped_y + half_box.y;
    let px = center_x + rot_px.x;
    let py = center_y + rot_px.y;

    let ndc_x = (px / max(u.canvas_flip.x, 1.0)) * 2.0 - 1.0;
    let ndc_y = 1.0 - (py / max(u.canvas_flip.y, 1.0)) * 2.0;

    // Pass unclamped local_uv inside cropped box to fragment shader so glow_pad expansion
    // NEVER compresses/clips the texture UV mapping!
    let box_uv = (local_px / max(vec2<f32>(cropped_w, cropped_h), vec2<f32>(1.0, 1.0))) + vec2<f32>(0.5, 0.5);

    var out: VsOut;
    out.pos = vec4<f32>(ndc_x, ndc_y, 0.0, 1.0);
    out.local_px = local_px;
    out.box_size = vec2<f32>(cropped_w, cropped_h);
    out.sample_uv = box_uv;
    out.local_uv = box_uv;
    return out;
}

fn rgb_to_cbcr(rgb: vec3<f32>) -> vec2<f32> {
    let cb = -0.168736 * rgb.r - 0.331264 * rgb.g + 0.5 * rgb.b;
    let cr = 0.5 * rgb.r - 0.418688 * rgb.g - 0.081312 * rgb.b;
    return vec2<f32>(cb, cr);
}

fn sdf_rounded_box(p: vec2<f32>, b: vec2<f32>, r: f32) -> f32 {
    let q = abs(p) - b + vec2<f32>(r, r);
    return min(max(q.x, q.y), 0.0) + length(max(q, vec2<f32>(0.0, 0.0))) - r;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    // Clamp local_uv in fragment shader (per-pixel) so border glow_pad expansion preserves exact 1:1 UV
    let cl = clamp(u.crop.x, 0.0, 0.45);
    let ct = clamp(u.crop.y, 0.0, 0.45);
    let cr = clamp(u.crop.z, 0.0, 0.45);
    let cb = clamp(u.crop.w, 0.0, 0.45);
    var uv_x = mix(cl, 1.0 - cr, clamp(in.local_uv.x, 0.0, 1.0));
    var uv_y = mix(ct, 1.0 - cb, clamp(in.local_uv.y, 0.0, 1.0));
    if (u.canvas_flip.z > 0.5) {
        uv_x = 1.0 - uv_x;
    }
    if (u.canvas_flip.w > 0.5) {
        uv_y = 1.0 - uv_y;
    }
    var col = textureSampleLevel(src_tex, src_samp, vec2<f32>(uv_x, uv_y), 0.0);
    var rgb = col.rgb;
    let layer_opacity = u.style.x;
    var alpha = col.a * layer_opacity;

    // 1. Real-Time YCbCr Chroma Key (Green / Blue Screen removal + spill suppression)
    if (u.style.w > 0.5) {
        let key_cbcr = rgb_to_cbcr(u.chroma_key.xyz);
        let px_cbcr = rgb_to_cbcr(rgb);
        let dist = distance(px_cbcr, key_cbcr);
        let sim = u.chroma_key.w;
        let smooth_w = max(u.chroma_extra.x, 0.005);
        let mask = smoothstep(sim, sim + smooth_w, dist);
        alpha = alpha * mask;

        // Spill reduction desaturates green/blue fringe near hair & shoulders
        let spill = u.color_adj.w;
        if (spill > 0.01) {
            let spill_factor = 1.0 - smoothstep(sim, sim + smooth_w * 2.2, dist);
            let luma = dot(rgb, vec3<f32>(0.299, 0.587, 0.114));
            rgb = mix(rgb, vec3<f32>(luma), spill_factor * spill * 0.75);
        }
    }

    // 2. Color Correction (Brightness, Contrast, Saturation, Gamma)
    let brightness = u.border_bright.w;
    let contrast = u.color_adj.x;
    let saturation = u.color_adj.y;
    let gamma = max(u.color_adj.z, 0.1);

    rgb = (rgb - vec3<f32>(0.5)) * contrast + vec3<f32>(0.5) + vec3<f32>(brightness);
    let gray = dot(rgb, vec3<f32>(0.299, 0.587, 0.114));
    rgb = mix(vec3<f32>(gray), rgb, saturation);
    rgb = clamp(rgb, vec3<f32>(0.0), vec3<f32>(1.0));
    if (abs(gamma - 1.0) > 0.001) {
        rgb = pow(max(rgb, vec3<f32>(1e-6)), vec3<f32>(1.0 / gamma));
    }

    // 3. Anti-aliased SDF Rounded Corners, Obsidian Specular Rim & Outer Atmospheric Glow
    let radius = u.style.y;
    let border_w = u.style.z;
    let half_size = max(in.box_size * 0.5, vec2<f32>(0.5, 0.5));
    let clamped_r = min(max(radius, 0.0), min(half_size.x, half_size.y));
    let d = sdf_rounded_box(in.local_px, half_size, clamped_r);

    // Smooth 1px outer anti-aliasing on content boundary
    let inside_alpha = 1.0 - smoothstep(-0.75, 0.75, d);
    var out_rgb = rgb;
    var out_alpha = alpha * inside_alpha;

    if (border_w > 0.25) {
        // Specular top-left sheen along the rim (not hole-punched by Chroma Key)
        let sheen = 0.84 + 0.28 * clamp(1.0 - in.local_uv.y * 1.1, 0.0, 1.0);
        let border_col = clamp(u.border_bright.xyz * sheen, vec3<f32>(0.0), vec3<f32>(1.0));

        // Crisp inner rim border
        let rim = smoothstep(-border_w - 0.75, -border_w + 0.5, d) * inside_alpha;
        let rim_a = rim * layer_opacity;

        // Soft Obsidian outer atmospheric glow radiating beyond the rounded edge with smooth window
        // fading cleanly to 0 before the expanded quad boundary (no rectangular cutoff!)
        let glow_pad = max(u.chroma_extra.z, 1.0);
        let glow_radius = max(border_w * 1.8 + 2.5, 4.0);
        let outside_mask = smoothstep(-0.5, 0.5, d);
        let edge_fade = 1.0 - smoothstep(glow_pad * 0.45, glow_pad - 0.5, max(d, 0.0));
        let glow_a = exp(-max(d, 0.0) / glow_radius) * outside_mask * edge_fade * 0.52 * layer_opacity;

        let combined_border_a = max(rim_a, glow_a);
        if (combined_border_a > 0.004) {
            let final_a = combined_border_a + out_alpha * (1.0 - combined_border_a);
            out_rgb = (border_col * combined_border_a + out_rgb * out_alpha * (1.0 - combined_border_a)) / max(final_a, 0.0001);
            out_alpha = final_a;
        }
    }

    if (out_alpha < 0.004) {
        discard;
    }

    return vec4<f32>(out_rgb, out_alpha);
}
