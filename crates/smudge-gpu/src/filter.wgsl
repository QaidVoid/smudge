struct Plan {
    // The size of the input in pixels, and in cells of `step` pixels.
    input: vec2<u32>,
    cells: vec2<u32>,
    // The place of the output in the input, and its size.
    place: vec2<u32>,
    output: vec2<u32>,
    step: u32,
    half: u32,
    edge: u32,
    share: u32,
    tint: array<vec4<i32>, 3>,
    weights: array<vec4<u32>, 3>,
}

@group(0) @binding(0) var<uniform> plan: Plan;
@group(0) @binding(1) var drawn: texture_2d<f32>;
@group(0) @binding(2) var<storage, read> source: array<u32>;
@group(0) @binding(3) var<storage, read_write> cells: array<u32>;
@group(0) @binding(4) var shown: texture_storage_2d<rgba8unorm, write>;

fn open(color: u32) -> vec4<u32> {
    return vec4(color & 255u, (color >> 8u) & 255u, (color >> 16u) & 255u, color >> 24u);
}

fn pack(color: vec4<u32>) -> u32 {
    return color.x | (color.y << 8u) | (color.z << 16u) | (color.w << 24u);
}

@compute @workgroup_size(8, 8)
fn shrink(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x >= plan.cells.x || id.y >= plan.cells.y {
        return;
    }
    let count = plan.step * plan.step;
    var sum = vec4(count / 2u);
    for (var y = 0u; y < plan.step; y++) {
        for (var x = 0u; x < plan.step; x++) {
            let at = min(id.xy * plan.step + vec2(x, y), plan.input - 1u);
            let color = vec4<u32>(round(textureLoad(drawn, at, 0) * 255.0));
            sum += vec4((color.rgb * color.a + 127u) / 255u, color.a);
        }
    }
    cells[id.y * plan.cells.x + id.x] = pack(sum / count);
}

fn average(sum: vec4<u32>, sides: vec4<u32>) -> vec4<u32> {
    return ((sum * 64u + sides * plan.edge) * plan.share + (1u << 23u)) >> vec4(24u);
}

// Blurs one line of cells once.
fn along(line: u32, across: bool) {
    let count = select(plan.cells.y, plan.cells.x, across);
    let lines = select(plan.cells.x, plan.cells.y, across);
    if line >= lines {
        return;
    }
    let start = select(line, line * plan.cells.x, across);
    let next = select(plan.cells.x, 1u, across);
    let last = i32(count) - 1;
    let half = i32(plan.half);
    var sum = vec4(0u);
    for (var at = -half; at <= half; at++) {
        sum += open(source[start + u32(clamp(at, 0, last)) * next]);
    }
    for (var at = 0; at <= last; at++) {
        let before = open(source[start + u32(max(at - half - 1, 0)) * next]);
        let first = open(source[start + u32(max(at - half, 0)) * next]);
        let after = open(source[start + u32(min(at + half + 1, last)) * next]);
        cells[start + u32(at) * next] = pack(average(sum, before + after));
        sum += after - first;
    }
}

@compute @workgroup_size(64)
fn rows(@builtin(global_invocation_id) id: vec3<u32>) {
    along(id.x, true);
}

@compute @workgroup_size(64)
fn columns(@builtin(global_invocation_id) id: vec3<u32>) {
    along(id.x, false);
}

// Blurs along one axis at once, by the weights of the pixels around each one.
fn near(id: vec2<u32>, across: bool) {
    if id.x >= plan.cells.x || id.y >= plan.cells.y {
        return;
    }
    let own = i32(select(id.y, id.x, across));
    let last = i32(select(plan.cells.y, plan.cells.x, across)) - 1;
    let start = select(id.x, id.y * plan.cells.x, across);
    let next = select(plan.cells.x, 1u, across);
    var sum = open(source[start + u32(own) * next]) * plan.weights[0].x + (1u << 15u);
    let reach = 3 * (i32(plan.half) + 1);
    for (var by = 1; by <= reach; by++) {
        let before = open(source[start + u32(max(own - by, 0)) * next]);
        let after = open(source[start + u32(min(own + by, last)) * next]);
        sum += (before + after) * plan.weights[by / 4][by % 4];
    }
    cells[id.y * plan.cells.x + id.x] = pack(sum >> vec4(16u));
}

@compute @workgroup_size(8, 8)
fn near_rows(@builtin(global_invocation_id) id: vec3<u32>) {
    near(id.xy, true);
}

@compute @workgroup_size(8, 8)
fn near_columns(@builtin(global_invocation_id) id: vec3<u32>) {
    near(id.xy, false);
}

@compute @workgroup_size(8, 8)
fn grow(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x >= plan.output.x || id.y >= plan.output.y {
        return;
    }
    let double = 2u * plan.step;
    let place = (id.xy + plan.place) * 2u + 1u + plan.step;
    let edge = plan.cells - 1u;
    let second = min(place / double, edge);
    let first = min(max(place / double, vec2(1u)) - 1u, edge);
    let part = place % double;
    let rest = double - part;
    let above = open(source[first.y * plan.cells.x + first.x]) * rest.x
        + open(source[first.y * plan.cells.x + second.x]) * part.x;
    let below = open(source[second.y * plan.cells.x + first.x]) * rest.x
        + open(source[second.y * plan.cells.x + second.x]) * part.x;
    let count = double * double;
    let color = vec4<i32>((above * rest.y + below * part.y + count / 2u) / count);
    var tinted = vec4(0, 0, 0, color.a);
    for (var at = 0; at < 3; at++) {
        let tint = plan.tint[at] * color;
        let sum = tint.x + tint.y + tint.z + tint.w;
        tinted[at] = clamp((sum + 2048) >> 12u, 0, color.a);
    }
    textureStore(shown, id.xy, vec4<f32>(tinted) / 255.0);
}
