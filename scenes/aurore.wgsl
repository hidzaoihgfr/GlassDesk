// Aurore : des rideaux de lumière dansent au-dessus d'un lac gelé.
fn rideau(p: vec2f, t: f32) -> f32 {
    let q = p + vec2f(0.75 * bruit(p * 0.55 + t * 0.16) + 0.22 * bruit(p * 2.1 - t * 0.22), 0.0);
    let d = q.y + 0.95 * sin(q.x * 0.85 + t * 0.10) + 0.45 * sin(q.x * 1.9 - t * 0.13);
    let a = exp(-abs(d) * 4.2);
    let b = exp(-abs(d - 1.55 - 0.5 * sin(q.x * 0.6 + t * 0.07)) * 3.4) * 0.65;
    // Fins rayons verticaux.
    return (a + b) * (0.45 + 0.85 * bruit(vec2f(q.x * 9.0 + t * 0.35, t * 0.3)));
}
fn ciel(p: vec2f) -> vec3f {
    var c = mix(vec3f(0.0026, 0.0070, 0.0100), vec3f(0.0012, 0.0016, 0.0042), smoothstep(-0.2, 0.9, p.y));
    let q = p * 24.0;
    let i = floor(q);
    let h = hasard2(i);
    let e = length(q - i - 0.2 - 0.6 * hasard2(i + 5.0));
    c += vec3f(0.8, 0.9, 1.0) * step(0.80, h.x) * h.y * h.y * 0.55 * exp(-e * e * 260.0) * (0.7 + 0.3 * sin(u.temps * (1.0 + 2.0 * h.y) + h.x * 90.0));
    if (p.y > -0.20) {
        let dir = normalize(vec3f(p.x * 0.72, p.y + 0.30, 1.0));
        var s = vec3f(0.0);
        let grain = hasard(p * u.taille.y * 0.5);
        for (var k = 0; k < 26; k++) {
            let f = (f32(k) + grain) / 26.0;
            let z = (0.92 + f * 0.95) / dir.y;
            let r = rideau(vec2f(dir.x, dir.z) * z * 0.62, u.temps);
            // Vert en bas, puis bleu et violet en montant.
            let teinte = mix(vec3f(0.10, 1.0, 0.50), mix(vec3f(0.08, 0.55, 0.85), vec3f(0.52, 0.16, 0.80), smoothstep(0.35, 1.0, f)), smoothstep(0.05, 0.65, f));
            s += teinte * r * exp(-f * 2.6) * smoothstep(0.0, 0.06, f);
        }
        c += s * 0.034 * smoothstep(-0.20, 0.16, p.y) * exp(-max(p.y - 0.35, 0.0) * 0.5);
    }
    return c;
}
@fragment fn fs(e: Point) -> @location(0) vec4f {
    let p = plan(e.uv) + (vec2f(u.souris.x, 1.0 - u.souris.y) - 0.5) * vec2f(-0.03, -0.01);
    let rive = -0.46;
    let crete = rive + 0.02 + 0.62 * pow(nuage(vec2f(p.x * 1.15 + 8.0, 1.0), 6), 1.9);
    if (p.y > rive) {
        if (p.y < crete) {
            let neige = smoothstep(0.42, 0.75, nuage(p * vec2f(5.0, 11.0) + 2.0, 5)) * smoothstep(rive + 0.02, crete, p.y);
            return ecran(vec3f(0.0012, 0.0024, 0.0032) + vec3f(0.004, 0.012, 0.011) * neige, e.pos.xy);
        }
        return ecran(ciel(p), e.pos.xy);
    }
    // Le lac renvoie le ciel, un peu étiré par la glace.
    let y = rive - p.y;
    let ride = (nuage(vec2f(p.x * 5.0, 26.0 * y / (0.25 + y) + u.temps * 0.03), 3) - 0.44) * (0.03 + 0.16 * y);
    let m = vec2f(p.x + ride, rive + y * 1.15 + abs(ride) * 0.9);
    let haut = rive + 0.02 + 0.62 * pow(nuage(vec2f(m.x * 1.15 + 8.0, 1.0), 6), 1.9);
    var c = select(ciel(m), vec3f(0.0010, 0.0020, 0.0028), m.y < haut);
    c = c * (0.62 - 0.25 * y) + vec3f(0.0008, 0.0016, 0.0020);
    c += vec3f(0.006, 0.016, 0.014) * exp(-y * 60.0);
    return ecran(c, e.pos.xy);
}
