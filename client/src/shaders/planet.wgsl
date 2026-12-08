// 《创世菌株》锈铁荒漠 Rust-1 的地表着色器。
//
// 纯 WGSL：Bevy 不预处理 .wgsl，这里不 import 任何东西，只写片元阶段。
// 顶点阶段沿用 Bevy 默认的网格着色器：location 0 是世界坐标，location 1 是世界法线。
// 光照全部自己算；相机开了 HDR + 泛光，菌落在夜面的“生物霓虹”靠高于 1 的亮度出光晕。

struct VertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) world_position: vec4<f32>,
    @location(1) world_normal: vec3<f32>,
};

const MAX_BLOBS: i32 = 48;

struct PlanetParams {
    // 世界方向 → 星球本地方向（星球自转 + 地轴倾角的逆）。
    world_to_local: mat4x4<f32>,
    // xyz：指向太阳的单位向量；w：动画时间（秒），按 40π 秒回绕：
    // 动画的角频率要是 0.05 rad/s 的整数倍，回绕时才正好转满整数圈、画面不跳。
    sun: vec4<f32>,
    // xyz：相机位置；w：图层（0 地表 / 1 温度 / 2 生命 / 3 毒素）。
    camera: vec4<f32>,
    // 地表均温 °C、氧气 %、甲烷 %、毒素。
    climate: vec4<f32>,
    // 辐射、土壤肥力、本土菌生物量、宜居指数。
    surface: vec4<f32>,
    // 冰盖 0-1、海洋 0-1、云量 0-1、菌落光斑数。
    look: vec4<f32>,
    // 高亮光斑的本地方向 xyz；w：高亮强度。
    focus: vec4<f32>,
    // 菌落光斑：本地方向 xyz + 半径 w（弦长，约等于弧度）。
    blobs: array<vec4<f32>, 48>,
    // 光斑颜色 rgb + 活力 a（0 衰退 ~ 1 繁盛）。
    blob_colors: array<vec4<f32>, 48>,
};

@group(3) @binding(0) var<uniform> params: PlanetParams;

// ───────────── 噪声 ─────────────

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

// 三维梯度噪声，约在 [-0.8, 0.8]。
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

fn fbm3(p: vec3<f32>) -> f32 {
    return noise(p) * 0.5 + noise(p * 2.03) * 0.25 + noise(p * 4.11) * 0.125;
}

fn fbm5(p: vec3<f32>) -> f32 {
    var sum = 0.0;
    var amp = 0.5;
    var q = p;
    for (var i = 0; i < 5; i = i + 1) {
        sum = sum + amp * noise(q);
        q = q * 2.07 + vec3<f32>(1.7, 9.2, 4.1);
        amp = amp * 0.5;
    }
    return sum;
}

fn srgb(c: vec3<f32>) -> vec3<f32> {
    return pow(c, vec3<f32>(2.2));
}

fn luma(c: vec3<f32>) -> f32 {
    return dot(c, vec3<f32>(0.2126, 0.7152, 0.0722));
}

// 温度图层的色带：-80°C 深蓝 → 0°C 青 → 5~30°C 绿 → 50°C 红。
fn thermal(t: f32) -> vec3<f32> {
    let x = clamp((t + 80.0) / 130.0, 0.0, 1.0);
    let c0 = srgb(vec3<f32>(0.10, 0.12, 0.45));
    let c1 = srgb(vec3<f32>(0.15, 0.55, 0.95));
    let c2 = srgb(vec3<f32>(0.20, 0.90, 0.55));
    let c3 = srgb(vec3<f32>(0.98, 0.85, 0.25));
    let c4 = srgb(vec3<f32>(0.95, 0.25, 0.20));
    if (x < 0.55) {
        return mix(c0, c1, x / 0.55);
    }
    if (x < 0.70) {
        return mix(c1, c2, (x - 0.55) / 0.15);
    }
    if (x < 0.85) {
        return mix(c2, c3, (x - 0.70) / 0.15);
    }
    return mix(c3, c4, (x - 0.85) / 0.15);
}

// 大气散射色：甲烷多偏橙（土卫六式烟霾），氧气多偏蓝。
fn haze_color(o2: f32, ch4: f32) -> vec3<f32> {
    let oxygen = clamp(o2 / (o2 + ch4 * 0.6 + 0.5), 0.0, 1.0);
    return mix(srgb(vec3<f32>(1.0, 0.55, 0.22)), srgb(vec3<f32>(0.38, 0.66, 1.0)), oxygen);
}

// 只算高度（给地形起伏的明暗用）：与片元里的地形公式一致。
fn height_at(p: vec3<f32>) -> f32 {
    let warp = vec3<f32>(
        fbm3(p * 1.6 + vec3<f32>(3.1, 0.0, 0.0)),
        fbm3(p * 1.6 + vec3<f32>(0.0, 7.4, 0.0)),
        fbm3(p * 1.6 + vec3<f32>(0.0, 0.0, 1.3)),
    );
    let height = fbm5(p * 2.2 + warp * 0.9);
    let canyon = pow(1.0 - abs(noise(p * 3.1 + warp * 1.5)), 12.0);
    let detail = noise(p * 19.0) * 0.6 + noise(p * 41.0) * 0.3;
    return height - canyon * 0.2 + detail * 0.035;
}

@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    let n = normalize(in.world_normal);
    let p = normalize((params.world_to_local * vec4<f32>(n, 0.0)).xyz);
    let time = params.sun.w;
    let sun = normalize(params.sun.xyz);
    let view = normalize(params.camera.xyz - in.world_position.xyz);
    let layer = i32(params.camera.w + 0.5);

    let temp = params.climate.x;
    let o2 = params.climate.y;
    let ch4 = params.climate.z;
    let toxin = params.climate.w;
    let soil = params.surface.y;
    let natives = params.surface.z;
    let hab = params.surface.w;
    let ice = params.look.x;
    let ocean = params.look.y;
    let blob_count = min(i32(params.look.w + 0.5), MAX_BLOBS);

    // ── 地形：域扭曲的分形高度 + 裂谷 ──
    let warp = vec3<f32>(
        fbm3(p * 1.6 + vec3<f32>(3.1, 0.0, 0.0)),
        fbm3(p * 1.6 + vec3<f32>(0.0, 7.4, 0.0)),
        fbm3(p * 1.6 + vec3<f32>(0.0, 0.0, 1.3)),
    );
    let height = fbm5(p * 2.2 + warp * 0.9);
    let canyon = pow(1.0 - abs(noise(p * 3.1 + warp * 1.5)), 12.0);
    let detail = noise(p * 19.0) * 0.6 + noise(p * 41.0) * 0.3;
    let h = height - canyon * 0.2 + detail * 0.035;

    // ── 锈红荒漠的底色 ──
    let low = srgb(vec3<f32>(0.32, 0.11, 0.06));
    let mid = srgb(vec3<f32>(0.70, 0.31, 0.14));
    let high = srgb(vec3<f32>(0.86, 0.63, 0.42));
    var albedo = mix(low, mid, smoothstep(-0.32, 0.02, h));
    albedo = mix(albedo, high, smoothstep(0.14, 0.42, h));
    let streak = noise(vec3<f32>(p.x * 2.5, p.y * 15.0, p.z * 2.5) + warp * 2.0);
    let grain = noise(p * 85.0) * 0.6 + noise(p * 170.0) * 0.4;
    albedo = albedo * (0.9 + 0.2 * streak) * (0.93 + 0.14 * grain);
    albedo = mix(albedo, srgb(vec3<f32>(0.20, 0.07, 0.05)), canyon * 0.6);

    let low_ground = smoothstep(0.12, -0.25, h);

    // 毒素：低地里的硫磺酸池。
    let tox_amount = clamp(toxin / 100.0, 0.0, 1.0);
    let tox_pool = smoothstep(0.05, 0.45, noise(p * 5.3 + vec3<f32>(11.0, 0.0, 3.0)) + 0.15);
    let tox_mask = tox_pool * low_ground;
    albedo = mix(albedo, srgb(vec3<f32>(0.72, 0.66, 0.20)), tox_mask * tox_amount * 0.65);

    // 土壤：肥沃的深色壤土。
    let soil_amount = clamp(soil / 100.0, 0.0, 1.0);
    let soil_mask = smoothstep(0.3, -0.1, h) * (0.55 + 0.45 * noise(p * 7.0 + vec3<f32>(5.0, 1.0, 0.0)));
    albedo = mix(albedo, srgb(vec3<f32>(0.19, 0.14, 0.08)), clamp(soil_mask * soil_amount * 1.1, 0.0, 0.85));

    // 本土菌：低地裂隙里的暗红菌毯。
    let native_amount = clamp(natives / 12.0, 0.0, 1.5);
    let crust = smoothstep(0.1, 0.45, noise(p * 12.0 + vec3<f32>(9.0, 2.0, 7.0))) * low_ground;
    albedo = mix(albedo, srgb(vec3<f32>(0.30, 0.05, 0.09)), clamp(crust * native_amount * 0.55, 0.0, 0.8));

    // 宜居之后的绿意。
    let life = smoothstep(35.0, 90.0, hab);
    let veg = smoothstep(0.25, -0.15, h) * (0.5 + 0.5 * noise(p * 9.0 + vec3<f32>(2.0, 4.0, 8.0)));
    albedo = mix(albedo, srgb(vec3<f32>(0.17, 0.38, 0.15)), clamp(veg * life, 0.0, 0.85));

    // 海洋：升温后低地积水。
    var water = 0.0;
    if (ocean > 0.001) {
        let sea_level = mix(-0.55, 0.0, ocean);
        water = smoothstep(sea_level + 0.012, sea_level - 0.012, h);
        let depth = smoothstep(sea_level, sea_level - 0.3, h);
        let water_col = mix(srgb(vec3<f32>(0.06, 0.28, 0.38)), srgb(vec3<f32>(0.02, 0.09, 0.20)), depth);
        albedo = mix(albedo, water_col, water);
    }

    // 冰盖：两极实心冰帽 + 中纬薄霜。
    let lat = abs(p.y);
    let ice_noise = noise(p * 6.0 + vec3<f32>(1.7, 0.0, 0.0)) * 0.14;
    // ice 是视觉冰盖（客户端按均温换算）：冰帽从 |y| = 1 - ice 开始，开局约 0.78，封冻时到赤道。
    let cap_edge = 1.0 - ice;
    let cap = smoothstep(cap_edge - 0.015, cap_edge + 0.015, lat + ice_noise + max(h, 0.0) * 0.3);
    let frost_edge = cap_edge - 0.25;
    let frost = smoothstep(frost_edge, frost_edge + 0.25, lat + ice_noise * 1.6 + max(h, 0.0) * 0.4) * 0.35 * step(0.001, ice);
    let ice_mask = max(cap, frost);
    albedo = mix(albedo, srgb(vec3<f32>(0.86, 0.92, 0.98)), ice_mask);

    // ── 菌落光斑 ──
    let edge_noise = noise(p * 15.0) * 0.6 + noise(p * 33.0) * 0.3;
    var bio = vec3<f32>(0.0);
    var bio_cover = 0.0;
    var bio_rim = vec3<f32>(0.0);
    for (var i = 0; i < blob_count; i = i + 1) {
        let b = params.blobs[i];
        if (b.w <= 0.0) {
            continue;
        }
        let d = length(p - b.xyz);
        let r = b.w * (1.0 + edge_noise * 0.45);
        if (d > r) {
            continue;
        }
        let c = params.blob_colors[i];
        let inside = 1.0 - smoothstep(r * 0.72, r, d);
        let filament = smoothstep(-0.1, 0.35, noise(p * 28.0 + vec3<f32>(f32(i) * 3.7, 0.0, 0.0)));
        let density = inside * (0.45 + 0.55 * filament);
        if (density > bio_cover) {
            bio = c.rgb * (0.55 + 0.45 * c.a);
            bio_cover = density;
        }
        let rim = smoothstep(r * 0.7, r * 0.9, d) * (1.0 - smoothstep(r * 0.9, r, d));
        let pulse = 0.75 + 0.25 * sin(time * (1.2 + c.a) + f32(i) * 1.7);
        bio_rim = bio_rim + c.rgb * rim * pulse * (0.4 + 0.6 * c.a);
    }

    // ── 光照 ──
    let ndl = dot(n, sun);
    // 地形起伏：沿太阳方向取一次高度差，朝阳的坡亮、背阴的坡暗。
    let sun_local = normalize((params.world_to_local * vec4<f32>(sun, 0.0)).xyz);
    let toward_sun = sun_local - p * dot(sun_local, p);
    var relief = 1.0;
    if (dot(toward_sun, toward_sun) > 1e-6) {
        let eps = 0.006;
        let h2 = height_at(normalize(p + normalize(toward_sun) * eps));
        relief = clamp(1.0 + (h2 - h) / eps * 0.12, 0.55, 1.5);
    }
    relief = mix(relief, 1.0, max(water, ice_mask * 0.6));
    let light = smoothstep(-0.12, 0.55, ndl) * relief;
    let night = 1.0 - smoothstep(-0.25, 0.15, ndl);
    let ambient = 0.03;

    var color = vec3<f32>(0.0);
    var emission = vec3<f32>(0.0);

    if (layer == 1) {
        // 温度：赤道比均温高、两极低。
        let local_t = temp + 12.0 - 42.0 * lat * lat;
        var c = thermal(local_t);
        let band = smoothstep(4.0, 6.0, local_t) * (1.0 - smoothstep(29.0, 31.0, local_t));
        // 每 10°C 一条等温线。
        let k = abs(fract(local_t / 10.0 + 0.5) - 0.5);
        let contour = 1.0 - smoothstep(0.012, 0.035, k);
        c = c * (0.7 + 0.6 * luma(albedo)) + vec3<f32>(band * 0.06);
        color = c * (0.55 + 0.45 * light) + vec3<f32>(contour * 0.12);
        emission = bio * bio_cover * 0.15;
    } else if (layer == 2) {
        // 生命：压暗地形，菌群与本土菌高亮。
        let grey = vec3<f32>(luma(albedo)) * 0.35;
        color = grey * (0.4 + 0.6 * light);
        color = mix(color, srgb(vec3<f32>(0.55, 0.08, 0.12)) * 0.6, clamp(crust * native_amount * 0.8, 0.0, 0.9));
        emission = bio * bio_cover * 1.6 + bio_rim * 1.4;
    } else if (layer == 3) {
        // 毒素：硫磺色热度。
        let grey = vec3<f32>(luma(albedo)) * 0.4;
        let field = clamp(tox_amount * (0.35 + 0.65 * (tox_pool * 0.6 + low_ground * 0.4)), 0.0, 1.0);
        color = mix(grey, srgb(vec3<f32>(0.85, 0.95, 0.20)), field * 0.9) * (0.45 + 0.55 * light);
        emission = srgb(vec3<f32>(0.6, 0.8, 0.1)) * field * field * 0.25;
    } else {
        // 地表：菌落在白天是彩色菌毯，在夜面发出生物霓虹。
        let mats = mix(albedo, bio * 0.8 + albedo * 0.2, bio_cover * 0.75);
        color = mats * (light * srgb(vec3<f32>(1.0, 0.96, 0.9)) + vec3<f32>(ambient));
        let spec_dir = normalize(sun + view);
        let spec = pow(max(dot(n, spec_dir), 0.0), 90.0) * water * light;
        color = color + vec3<f32>(spec * 1.6);
        emission = bio * bio_cover * (0.18 + night * 1.5) + bio_rim * (0.5 + night * 1.6);
    }

    // 高亮选中的菌落：脉动光环。
    if (params.focus.w > 0.0) {
        let fd = length(p - params.focus.xyz);
        let ring_r = 0.07 + 0.015 * sin(time * 4.0);
        let ring = 1.0 - smoothstep(0.0, 0.012, abs(fd - ring_r));
        emission = emission + srgb(vec3<f32>(0.6, 1.0, 0.95)) * ring * params.focus.w * 2.5;
    }

    // 边缘的大气散射。
    let rim = 1.0 - max(dot(n, view), 0.0);
    let haze = haze_color(o2, ch4) * pow(rim, 3.0) * (0.03 + 0.9 * smoothstep(-0.2, 0.4, ndl)) * 0.9;

    return vec4<f32>(color + emission + haze, 1.0);
}
