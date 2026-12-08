// 《创世菌株》大气层：一层略大于星球的透明球壳。
//
// 边缘散射的颜色随大气成分变化（甲烷烟霾偏橙、富氧偏蓝），浓度随气体总量变化；
// 星球变暖后出现云层。纯 WGSL，只写片元阶段。

struct VertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) world_position: vec4<f32>,
    @location(1) world_normal: vec3<f32>,
};

struct AtmosphereParams {
    // 世界方向 → 星球本地方向。
    world_to_local: mat4x4<f32>,
    // xyz：指向太阳的单位向量；w：动画时间（秒，和星球的一样按 40π 秒回绕）。
    sun: vec4<f32>,
    // xyz：相机位置。
    camera: vec4<f32>,
    // rgb：散射色（线性）；a：浓度 0-1。
    haze: vec4<f32>,
    // x：云量 0-1；y：云层漂移角（弧度，按一圈回绕）；z：酸雾 0-1（毒素高时云带黄）。
    clouds: vec4<f32>,
};

@group(3) @binding(0) var<uniform> params: AtmosphereParams;

// 球壳半径 1.045、星球半径 1.0 时，星球边缘处球壳法线与视线夹角的余弦：sqrt(1 - (1 / 1.045)^2)。
const LIMB_NDV: f32 = 0.29;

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

fn fbm4(p: vec3<f32>) -> f32 {
    return noise(p) * 0.5 + noise(p * 2.07) * 0.25 + noise(p * 4.13) * 0.125 + noise(p * 8.31) * 0.0625;
}

@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    let n = normalize(in.world_normal);
    let v = normalize(params.camera.xyz - in.world_position.xyz);
    let sun = normalize(params.sun.xyz);
    let ndv = max(dot(n, v), 0.0);
    let rim = 1.0 - ndv;
    let ndl = dot(n, sun);
    let day = smoothstep(-0.35, 0.35, ndl);
    let density = params.haze.a;

    // 边缘辉光：在星球边缘（球壳上 ndv ≈ LIMB_NDV 处）最亮，向外淡出到球壳边缘，向内淡入盘面。
    let outer = smoothstep(0.0, LIMB_NDV, ndv);
    let glow = outer * pow(rim, 3.0) * (0.02 + 1.6 * day) * density * 1.3;
    // 晨昏线附近的前向散射。
    let forward = pow(max(dot(-v, sun), 0.0), 6.0) * outer * pow(rim, 2.0) * 1.4 * density;
    var color = params.haze.rgb * (glow + forward) * 1.6;
    var alpha = clamp(glow * 0.85 + forward * 0.5, 0.0, 0.95);

    // 云层。
    let cloud_amount = params.clouds.x;
    if (cloud_amount > 0.001) {
        let p = normalize((params.world_to_local * vec4<f32>(n, 0.0)).xyz);
        let a = params.clouds.y;
        let q = vec3<f32>(p.x * cos(a) - p.z * sin(a), p.y, p.x * sin(a) + p.z * cos(a));
        let band = vec3<f32>(q.x * 2.4, q.y * 5.5, q.z * 2.4);
        let c = fbm4(band + vec3<f32>(fbm4(q * 2.0) * 1.8, 0.0, 0.0)) * 0.5 + 0.5;
        let threshold = 0.62 - cloud_amount * 0.22;
        let cover = smoothstep(threshold, threshold + 0.16, c) * cloud_amount * smoothstep(0.02, 0.25, ndv);
        let lit = clamp(ndl * 0.85 + 0.15, 0.0, 1.0);
        let tint = mix(vec3<f32>(0.92, 0.94, 0.97), vec3<f32>(0.85, 0.80, 0.45), params.clouds.z);
        let cloud_col = tint * (0.04 + lit * 1.1);
        color = mix(color, cloud_col, cover);
        alpha = max(alpha, cover * 0.9);
    }

    return vec4<f32>(color, alpha);
}
