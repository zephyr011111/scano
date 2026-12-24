struct SolidVertexInput {
    @builtin(vertex_index) vertex_index: u32,
    @location(0) color: vec4<f32>,
    @location(1) pos: vec2<f32>,
    @location(2) scale: vec2<f32>,
    @location(3) border_color: vec4<f32>,
    @location(4) border_radius: vec4<f32>,
    @location(5) border_width: f32,
    @location(6) shadow_color: vec4<f32>,
    @location(7) shadow_offset: vec2<f32>,
    @location(8) shadow_blur_radius: f32,
    @location(9) snap: u32,
}

struct SolidVertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) color: vec4<f32>,
    @location(1) border_color: vec4<f32>,
    @location(2) pos: vec2<f32>,
    @location(3) scale: vec2<f32>,
    @location(4) border_radius: vec4<f32>,
    @location(5) border_width: f32,
    @location(6) shadow_color: vec4<f32>,
    @location(7) shadow_offset: vec2<f32>,
    @location(8) shadow_blur_radius: f32,
}

// Fast analytic 2D Gaussian rounded-box shadow (Evan Wallace / Figma / Zed GPUI).
fn erf_approx(x: vec2<f32>) -> vec2<f32> {
    let s = sign(x);
    let a = abs(x);
    let x2 = 1.0 + (0.278393 + (0.230389 + 0.078108 * (a * a)) * a) * a;
    let x4 = x2 * x2;
    return s - s / (x4 * x4);
}

fn rounded_box_shadow_x(x: f32, y: f32, sigma: f32, corner: f32, half_size: vec2<f32>) -> f32 {
    let delta = min(half_size.y - corner - abs(y), 0.0);
    let curved = half_size.x - corner + sqrt(max(0.0, corner * corner - delta * delta));
    let integral = 0.5 + 0.5 * erf_approx((vec2<f32>(x) + vec2<f32>(-curved, curved)) * (sqrt(0.5) / sigma));
    return integral.y - integral.x;
}

fn rounded_box_shadow(lower: vec2<f32>, upper: vec2<f32>, point: vec2<f32>, sigma: f32, corner: f32) -> f32 {
    let center = (lower + upper) * 0.5;
    let half_size = (upper - lower) * 0.5;
    let p = point - center;
    let low = p.y - half_size.y;
    let high = p.y + half_size.y;
    let start = clamp(-3.0 * sigma, low, high);
    let end = clamp(3.0 * sigma, low, high);
    let step = (end - start) / 4.0;
    var y = start + step * 0.5;
    var value = 0.0;
    for (var i = 0; i < 4; i = i + 1) {
        value = value + rounded_box_shadow_x(p.x, p.y - y, sigma, corner, half_size)
            * exp(-y * y / (2.0 * sigma * sigma)) * step;
        y = y + step;
    }
    return value / (sqrt(2.0 * 3.14159265) * sigma);
}

@vertex
fn solid_vs_main(input: SolidVertexInput) -> SolidVertexOutput {
    var out: SolidVertexOutput;

    // Snap the card box itself first (fixes iced #3555 fractional-DPI shadow shift),
    // then expand the vertex quad around the snapped card for the Gaussian blur tail.
    let card_pos = input.pos * globals.scale;
    let card_scale = input.scale * globals.scale;
    var snapped_pos = card_pos;
    var snapped_scale = card_scale;
    if bool(input.snap) {
        snapped_pos = round(card_pos + vec2(0.001, 0.001));
        snapped_scale = round(card_pos + card_scale + vec2(0.001, 0.001)) - snapped_pos;
    }

    let shadow_offset = input.shadow_offset * globals.scale;
    let shadow_blur = input.shadow_blur_radius * globals.scale;
    let expand = select(0.0, ceil(shadow_blur * 1.5), input.shadow_color.a > 0.0);

    let quad_min = floor(snapped_pos + min(shadow_offset, vec2<f32>(0.0, 0.0)) - expand);
    let quad_max = ceil(snapped_pos + snapped_scale + max(shadow_offset, vec2<f32>(0.0, 0.0)) + expand);
    let quad_scale = quad_max - quad_min;

    let border_radius = min(input.border_radius, vec4(min(input.scale.x, input.scale.y) / 2.0));

    var transform: mat4x4<f32> = mat4x4<f32>(
        vec4<f32>(quad_scale.x + 1.0, 0.0, 0.0, 0.0),
        vec4<f32>(0.0, quad_scale.y + 1.0, 0.0, 0.0),
        vec4<f32>(0.0, 0.0, 1.0, 0.0),
        vec4<f32>(quad_min - vec2<f32>(0.5, 0.5), 0.0, 1.0)
    );

    out.position = globals.transform * transform * vec4<f32>(vertex_position(input.vertex_index), 0.0, 1.0);
    out.color = premultiply(input.color);
    out.border_color = premultiply(input.border_color);
    out.pos = snapped_pos;
    out.scale = snapped_scale;
    out.border_radius = border_radius * globals.scale;
    out.border_width = input.border_width * globals.scale;
    out.shadow_color = premultiply(input.shadow_color);
    out.shadow_offset = shadow_offset;
    out.shadow_blur_radius = shadow_blur;

    return out;
}

@fragment
fn solid_fs_main(
    input: SolidVertexOutput
) -> @location(0) vec4<f32> {
    var mixed_color: vec4<f32> = input.color;

    var dist = rounded_box_sdf(
        -(input.position.xy - input.pos - input.scale * 0.5) * 2.0,
        input.scale,
        input.border_radius * 2.0
    ) / 2.0;

    if (input.border_width > 0.0) {
        mixed_color = mix(
            input.color,
            input.border_color,
            smoothstep(-input.border_width - 0.5, -input.border_width + 0.5, dist)
        );
    }

    var quad_alpha: f32 = 1.0 - smoothstep(-0.5, 0.5, dist);
    let quad_color = mixed_color * quad_alpha;

    if input.shadow_color.a > 0.0 {
        let sigma = max(input.shadow_blur_radius * 0.5, 0.5);
        let lower = input.pos + input.shadow_offset;
        let upper = lower + input.scale;
        let corner = min(
            max(max(input.border_radius.x, input.border_radius.y), max(input.border_radius.z, input.border_radius.w)),
            min(input.scale.x, input.scale.y) * 0.5
        );
        let shadow_alpha = rounded_box_shadow(lower, upper, input.position.xy, sigma, corner);

        // Shadow-only quads (e.g. pinned image frame with transparent background and no border)
        // must NOT punch out the shadow along the AA corner band; otherwise compositing the
        // rounded image on top creates a visible translucent halo/gap around all 4 corners.
        let is_shadow_only = input.color.a <= 0.001 && input.border_width <= 0.001;
        let mask = select(1.0 - quad_alpha, 1.0, is_shadow_only);
        return quad_color + input.shadow_color * (shadow_alpha * mask);
    } else {
        return quad_color;
    }
}
