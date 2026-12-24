// Soie noire : un tissu sombre qui ondule, avec des reflets d'argent.
fn pli(p0: vec2f) -> f32 {
    let t = u.temps * 0.075;
    var p = p0 * 1.15 + vec2f(t * 0.6, 0.0) + (u.souris - 0.5) * 0.10;
    for (var i = 1; i < 6; i++) {
        let k = f32(i);
        p += vec2f(0.62 / k * sin(k * 1.35 * p.y + t * 1.9 + 0.9 * k), 0.55 / k * cos(k * 1.20 * p.x - t * 1.5 + 1.7 * k));
    }
    return 0.5 + 0.5 * sin(p.x * 1.4 + p.y * 1.9);
}
@fragment fn fs(e: Point) -> @location(0) vec4f {
    let p = plan(e.uv);
    let k = 0.006;
    let h = pli(p);
    let g = vec2f(pli(p + vec2f(k, 0.0)) - h, pli(p + vec2f(0.0, k)) - h) / k;
    let n = normalize(vec3f(-g * 0.42, 1.0));
    let l = normalize(vec3f(-0.45, 0.65, 0.60));
    let r = max(dot(reflect(vec3f(0.0, 0.0, -1.0), n), l), 0.0);
    let clair = max(dot(n, l), 0.0);
    var c = 0.004 + 0.030 * clair * clair + 0.16 * pow(r, 7.0) + 0.42 * pow(r, 34.0);
    c *= 0.35 + 0.65 * h;
    let loin = 1.0 - 0.35 * dot(e.uv - 0.5, e.uv - 0.5) * 2.0;
    return ecran(vec3f(0.97, 0.985, 1.03) * c * loin, e.pos.xy);
}
