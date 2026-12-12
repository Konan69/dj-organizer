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
    var weight = 0.54;
    for (var i = 0; i < 5; i++) {
        sum += weight * noise(uv);
        uv = mat2x2f(1.64, 1.21, -1.21, 1.64) * uv + vec2f(8.7 + t, 3.5 - t * 0.6);
        weight *= 0.47;
    }
    return sum - 0.5;
}

fn eddy(p: vec2f, center: vec2f, strength: f32) -> vec2f {
    let d = p - center;
    let angle = strength * exp(-6.0 * dot(d, d));
    let c = cos(angle);
    let s = sin(angle);
    return center + mat2x2f(c, s, -s, c) * d;
}

fn sound(delay: f32) -> vec4f {
    let i = clamp(delay, 0.0, 7.999);
    let n = 2u + u32(i);
    return mix(u_rune.params[n], u_rune.params[n + 1u], smoothstep(0.0, 1.0, fract(i)));
}

@fragment
fn fs_main(input: RuneShaderIn) -> @location(0) vec4f {
    let uv = input.uv;
    let t = u_rune.time * 0.083;
    let tint = rune_linear_to_srgb(u_rune.params[0].rgb);
    let ember = mix(vec3f(1.0, 0.34, 0.15), tint, 0.55);
    let blue = vec3f(0.16, 0.58, 0.93);
    let width = clamp(u_rune.size.x / u_rune.size.y, 1.0, 2.3);
    var pos = (uv - 0.5) * vec2f(width, 1.0) * 2.0;
    let zone = exp(-3.5 * (pos.y - 0.44) * (pos.y - 0.44));
    let wave = sound(abs(uv.x - 0.56) * 14.0);
    let curl_hit = sound(abs(uv.x - 0.76) * 10.0);
    let impact = 0.18 * wave.x + 0.075 * wave.y;
    pos.y += zone * (impact - 0.055 * sound(abs(uv.x - 0.56) * 14.0 + 1.8).x);
    let left = vec2f(-0.19 * width, 0.50 + 0.15 * sin(t) - 0.10 * wave.w);
    let right = vec2f(0.48 * width + 0.15 * sin(t), 0.44 + 0.10 * cos(t) - 0.07 * curl_hit.y);
    let swirl = eddy(pos, right, 2.3 + sin(t) + 0.84 * curl_hit.y);
    let p = eddy(swirl, left, -2.1 - 0.6 * cos(t) - 1.12 * wave.x);
    let drift = vec2f(0.16 * t, 0.22 * t);
    let q = vec2f(fog(p * 0.78 + drift + 4.1, t), fog(p * 0.9 - drift + 11.7, -t));
    let curl = fog(p * 1.05 + 1.7 * q + drift + 7.7, 0.6 * t);
    let fold = fog(1.75 * p + q * 1.9 + vec2f(curl, -curl) + 3.0, t);
    let flutter = 0.056 * curl_hit.z * sin(18.0 * p.x + 12.0 * curl + 4.0 * t);
    let stream = flutter + p.y - 0.46 + 0.17 * sin(p.x * 2.4 - t) + 0.48 * q.y + 0.51 * curl + 0.19 * fold;
    let haze = exp(-3.5 * stream * stream);
    let veil = exp(-10.0 * abs(stream)) + 0.48 * exp(-18.0 * abs(stream + 0.17 + fold * 0.32));
    let wisps = exp(-52.0 * abs(stream - 0.03 + fold * 0.1)) + 0.55 * exp(-32.0 * abs(stream - 0.12 - 0.25 * curl - 0.13 * wave.z));
    let plume = 0.15 * haze + 0.20 * veil + 0.11 * wisps;
    let ribbon = mix(blue, ember, smoothstep(0.39, 0.94, uv.x + 0.57 * q.x + 0.36 * curl));
    let sky = exp(-3.85 * uv.y) * (0.21 + 0.18 * q.y);
    let grain = (hash2(input.pos.xy) - 0.5) * 0.009;
    let base = vec3f(0.050, 0.058, 0.078) + sky * mix(ember, blue, smoothstep(0.2, 0.88, uv.x));
    let smoke = base + ribbon * plume * (0.95 + 0.70 * fold) + grain;
    let art = rune_sample_srgb(uv).rgb * u_rune.params[1].x;
    let color = smoke + art * (1.0 - smoke) * (1.0 - smoothstep(0.5, 0.76, uv.y));
    return rune_from_srgb(vec4f(color, 1.0));
}
