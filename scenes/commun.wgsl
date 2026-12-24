// Ce que toutes les scènes partagent. `souris` va de 0 à 1, comme `uv`, avec l'origine en haut à gauche.
struct Reglages { taille: vec2f, temps: f32, _a: f32, souris: vec2f, _b: vec2f };
@group(0) @binding(0) var<uniform> u: Reglages;
struct Point { @builtin(position) pos: vec4f, @location(0) uv: vec2f };

// Un seul grand triangle couvre l'écran.
@vertex fn vs(@builtin(vertex_index) i: u32) -> Point {
    let q = vec2f(f32((i << 1u) & 2u), f32(i & 2u));
    return Point(vec4f(q.x * 2.0 - 1.0, 1.0 - q.y * 2.0, 0.0, 1.0), q);
}

// Hasard toujours pareil au même endroit.
fn melange(v: vec2f) -> vec2u {
    var q = bitcast<vec2u>(vec2i(floor(v))) * 1664525u + 1013904223u;
    q.x += q.y * 1664525u;
    q.y += q.x * 1664525u;
    q ^= q >> vec2u(16u);
    q.x += q.y * 1664525u;
    q.y += q.x * 1664525u;
    q ^= q >> vec2u(16u);
    return q;
}
fn hasard2(p: vec2f) -> vec2f { return vec2f(melange(p) >> vec2u(8u)) / 16777215.0; }
fn hasard(p: vec2f) -> f32 { return hasard2(p).x; }

fn bruit(p: vec2f) -> f32 {
    let i = floor(p);
    let f = p - i;
    let w = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
    return mix(mix(hasard(i), hasard(i + vec2f(1.0, 0.0)), w.x), mix(hasard(i + vec2f(0.0, 1.0)), hasard(i + vec2f(1.0, 1.0)), w.x), w.y);
}
fn nuage(p0: vec2f, n: i32) -> f32 {
    var p = p0;
    var a = 0.5;
    var s = 0.0;
    for (var i = 0; i < n; i++) {
        s += a * bruit(p);
        p = mat2x2f(1.6, 1.2, -1.2, 1.6) * p + 17.3;
        a *= 0.5;
    }
    return s;
}
// De la lumière vers l'écran : les fortes lumières s'arrondissent, et un grain invisible évite les bandes dans le noir.
fn ecran(c: vec3f, pos: vec2f) -> vec4f {
    let doux = 1.0 - exp(-max(c, vec3f(0.0)));
    let g = (hasard(pos) + hasard(pos + 311.0) - 1.0) / 255.0;
    return vec4f(pow(doux, vec3f(1.0 / 2.2)) + g, 1.0);
}
fn plan(uv: vec2f) -> vec2f { return (uv * 2.0 - 1.0) * vec2f(u.taille.x / u.taille.y, -1.0); }
