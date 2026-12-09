// 《创世菌株》星空背景：一个包住整个场景的大球，内表面画星星、星云和恒星。
// 纯 WGSL，只写片元阶段。

struct VertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) world_position: vec4<f32>,
    @location(1) world_normal: vec3<f32>,
};

struct SkyParams {
    // xyz：指向太阳的单位向量；w：动画时间（秒），按 170π 秒回绕：
    // 闪烁的角频率要是 1/85 rad/s 的整数倍，回绕时才正好转满整数圈、画面不跳。
    sun: vec4<f32>,
    // rgb：星云色；a：星云强度。
    nebula: vec4<f32>,
};

@group(3) @binding(0) var<uniform> params: SkyParams;

fn hash_u(x: u32) -> u32 {
    let v = x * 747796405u + 2891336453u;
    let word = ((v >> ((v >> 28u) + 4u)) ^ v) * 277803737u;
    return (word >> 22u) ^ word;
}

fn hash3i(c: vec3<i32>) -> u32 {
    let u = bitcast<vec3<u32>>(c);
    return hash_u(u.x ^ hash_u(u.y ^ hash_u(u.z)));
}

fn grad(c: vec3<i32>) -> vec3<f32> {
    let h = hash3i(c);
    return vec3<f32>(
        f32(h & 1023u),
        f32((h >> 10u) & 1023u),
        f32((h >> 20u) & 1023u),
    ) / 511.5 - vec3<f32>(1.0);
}

fn noise(p: vec3<f32>) -> f32 {
    let i = vec3<i32>(floor(p));
    let f = fract(p);
    let u = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
    let n000 = dot(grad(i + vec3<i32>(0, 0, 0)), f - vec3<f32>(0.0, 0.0, 0.0));
    let n100 = dot(grad(i + vec3<i32>(1, 0, 0)), f - vec3<f32>(1.0, 0.0, 0.0));
    let n010 = dot(grad(i + vec3<i32>(0, 1, 0)), f - vec3<f32>(0.0, 1.0, 0.0));
    let n110 = dot(grad(i + vec3<i32>(1, 1, 0)), f - vec3<f32>(1.0, 1.0, 0.0));
    let n001 = dot(grad(i + vec3<i32>(0, 0, 1)), f - vec3<f32>(0.0, 0.0, 1.0));
    let n101 = dot(grad(i + vec3<i32>(1, 0, 1)), f - vec3<f32>(1.0, 0.0, 1.0));
    let n011 = dot(grad(i + vec3<i32>(0, 1, 1)), f - vec3<f32>(0.0, 1.0, 1.0));
    let n111 = dot(grad(i + vec3<i32>(1, 1, 1)), f - vec3<f32>(1.0, 1.0, 1.0));
    let nx00 = mix(n000, n100, u.x);
    let nx10 = mix(n010, n110, u.x);
    let nx01 = mix(n001, n101, u.x);
    let nx11 = mix(n011, n111, u.x);
    return mix(mix(nx00, nx10, u.y), mix(nx01, nx11, u.y), u.z);
}

// 一层星星：把方向放大到 `scale` 倍，每个格子按概率放一颗。
fn stars(d: vec3<f32>, scale: f32, density: f32, time: f32) -> vec3<f32> {
    let q = d * scale;
    let cell = floor(q);
    let h = hash3i(vec3<i32>(cell));
    let r = f32(h & 65535u) / 65535.0;
    if (r > density) {
        return vec3<f32>(0.0);
    }
    let jitter = vec3<f32>(
        f32((h >> 16u) & 255u),
        f32((h >> 24u) & 255u),
        f32((h >> 8u) & 255u),
    ) / 255.0;
    let center = cell + vec3<f32>(0.25) + jitter * 0.5;
    let dist = length(q - center);
    let bright = 1.0 - r / density;
    let size = 0.12 + 0.22 * bright;
    let core = 1.0 - smoothstep(0.0, size, dist);
    let twinkle = 0.8 + 0.2 * sin(time * (1.0 + jitter.x * 3.0) + jitter.y * 20.0);
    let warm = mix(vec3<f32>(0.65, 0.78, 1.0), vec3<f32>(1.0, 0.82, 0.62), jitter.z);
    return warm * core * core * (0.6 + 4.0 * bright * bright) * twinkle;
}

@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    let d = normalize(in.world_position.xyz);
    let time = params.sun.w;
    var col = vec3<f32>(0.003, 0.005, 0.009);

    // 星云：两层低频噪声。
    let n1 = noise(d * 1.8 + vec3<f32>(4.0, 1.0, 2.0)) * 0.5 + 0.5;
    let n2 = noise(d * 4.3 + vec3<f32>(n1 * 2.0, 0.0, 7.0)) * 0.5 + 0.5;
    let cloud = smoothstep(0.45, 0.85, n1 * 0.7 + n2 * 0.4);
    col = col + params.nebula.rgb * cloud * params.nebula.a;
    col = col + vec3<f32>(0.05, 0.015, 0.06) * smoothstep(0.55, 0.95, n2) * params.nebula.a;

    col = col + stars(d, 70.0, 0.10, time);
    col = col + stars(d, 160.0, 0.06, time) * 0.7;
    col = col + stars(d, 380.0, 0.05, time) * 0.45;

    // 恒星本体与眩光。
    let s = max(dot(d, normalize(params.sun.xyz)), 0.0);
    col = col + vec3<f32>(1.0, 0.86, 0.62) * (pow(s, 3000.0) * 60.0 + pow(s, 120.0) * 0.6 + pow(s, 10.0) * 0.03);

    return vec4<f32>(col, 1.0);
}
