fn hash2(p: vec2f) -> f32 {
    let k = bitcast<vec2u>(vec2i(p));
    var h = k.x * 1597334677u + k.y * 3812015801u;
    h = (h ^ (h >> 16u)) * 2246822519u;
    return f32(h ^ (h >> 13u)) / 4294967296.0;
}

fn noise(p: vec2f) -> f32 {
    let q = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    return mix(mix(hash2(q), hash2(q + vec2f(1, 0)), u.x),
               mix(hash2(q + vec2f(0, 1)), hash2(q + 1.0), u.x), u.y);
}

fn fog(p: vec2f, t: f32) -> f32 {
    var uv = p;
    var sum = 0.0;
    var weight = 0.62;
    for (var i = 0; i < 3; i++) {
        sum += weight * noise(uv);
        uv = mat2x2f(1.64, 1.21, -1.21, 1.64) * uv + vec2f(8.7 + t, 3.5 - t * 0.6);
        weight *= 0.37;
    }
    return sum - 0.5;
}

fn sound(delay: f32) -> vec4f {
    let i = clamp(delay, 0.0, 7.999);
    let n = 2u + u32(i);
    return mix(u_rune.params[n], u_rune.params[n + 1u], smoothstep(0.0, 1.0, fract(i)));
}

@fragment
fn fs_main(input: RuneShaderIn) -> @location(0) vec4f {
    let uv = input.uv;
    let t = u_rune.time * 0.15;
    let tint = rune_linear_to_srgb(u_rune.params[0].rgb);
    let ember = mix(vec3f(1.0, 0.34, 0.15), tint, 0.55);
    let blue = vec3f(0.16, 0.58, 0.93);
    let width = clamp(u_rune.size.x / u_rune.size.y, 1.0, 2.3);
    var pos = (uv - 0.5) * vec2f(width, 1.0) * 2.0;
    let sweep = sound(uv.y * 8.0);
    let delay = abs(uv.x - 0.56) * 14.0;
    let wave = sound(delay);
    pos.x += (0.22 * sweep.x + 0.10 * sweep.y) * sin(2.2 * pos.x - t);
    pos.y += 0.17 * wave.x + 0.09 * wave.y + 0.06 * sound(delay + 1.0).x + 0.10 * wave.w;
    let drift = vec2f(0.24 * t, -0.40 * t);
    let q = vec2f(fog(pos * 0.82 + drift + 4.1, t), fog(pos * 0.90 - drift + 11.7, -t));
    let p = pos + 1.18 * q;
    let curl = fog(p * 1.05 + drift + 7.7, 0.6 * t);
    let fold = fog(1.22 * p - drift + vec2f(curl, -curl) + 3.0, t);
    let air = vec2f(sweep.z * 0.13, wave.z * 0.10);
    let lower = p.y - 0.36 + 0.45 * sin(p.x * 2.04 + t + curl) + 0.68 * curl + air.y;
    let upper = p.y + 0.51 - 0.39 * sin(p.x * 1.76 - t + fold) - 0.74 * fold + air.x;
    let sway = p.x + 0.59 * sin(2.74 * p.y - 1.12 * t) + 0.67 * fold + air.x;
    let wisp = lower - 0.23 + 0.42 * fold;
    let veil = upper + 0.19 + 0.57 * curl;
    let near = 0.19 * exp(-6.5 * lower * lower) + 0.075 * exp(-38.0 * wisp * wisp);
    let far = 0.18 * exp(-7.4 * upper * upper) + 0.08 * exp(-35.0 * veil * veil);
    let flow = mix(blue, ember, smoothstep(0.13, 1.15, p.x + curl)) * near * (1.0 + fold)
        + mix(ember, blue, smoothstep(-1.2, 0.6, p.x + fold)) * far * (0.97 + curl)
        + mix(blue, ember, smoothstep(-0.8, 0.4, p.y)) * (0.125 * exp(-6.0 * sway * sway));
    let grain = (hash2(input.pos.xy) - 0.5) * 0.005;
    let base = vec3f(0.050, 0.058, 0.078);
    let smoke = base + flow / (1.0 + 1.35 * dot(flow, vec3f(0.21, 0.72, 0.07))) + grain;
    let art = rune_sample_srgb(uv).rgb * u_rune.params[1].x;
    let color = smoke + art * (1.0 - smoke) * (1.0 - smoothstep(0.5, 0.76, uv.y));
    return rune_from_srgb(vec4f(color, 1.0));
}
