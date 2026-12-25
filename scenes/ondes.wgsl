// Ondes : des lignes de lumière qui se soulèvent, comme le relevé d'une étoile.
fn relief(x: f32, k: f32, large: f32) -> f32 {
    let t = u.temps * 0.16;
    let m = exp(-pow(x / (large * 0.46), 4.0) * 2.2);
    let a = bruit(vec2f(x * 3.3 + k * 1.7, k * 0.61 + t));
    let b = bruit(vec2f(x * 8.5 - k * 2.3, k * 1.37 - t * 1.4));
    let c = bruit(vec2f(x * 1.2 + k * 0.4, t * 0.6 + k * 0.15));
    return m * (0.42 * a * a + 0.12 * b * a) * (0.35 + 1.1 * c) + 0.004 * b;
}
@fragment fn fs(e: Point) -> @location(0) vec4f {
    let p = plan(e.uv);
    let large = u.taille.x / u.taille.y;
    let px = 2.0 / u.taille.y;
    var c = 0.0;
    // De l'avant vers l'arrière : une ligne cache celles qui sont derrière elle.
    for (var i = 0; i < 34; i++) {
        let k = f32(i);
        let bas = -0.80 + k * 0.043;
        if (p.y < bas - 0.03) { continue; }
        if (p.y > bas + 0.62) { continue; }
        let y = bas + relief(p.x, k, large);
        let y2 = bas + relief(p.x + px, k, large);
        let pente = (y2 - y) / px;
        let d = abs(p.y - y) / sqrt(1.0 + pente * pente);
        let loin = 1.0 - k / 46.0;
        let fil = smoothstep(1.35 * px, 0.35 * px, d);
        c += fil * (0.10 + 1.25 * smoothstep(0.0, 0.28, y - bas)) * loin + 0.035 * exp(-d * 46.0) * loin;
        if (p.y < y) { break; }
    }
    let bords = smoothstep(large * 0.98, large * 0.45, abs(p.x));
    return ecran(vec3f(0.96, 0.98, 1.0) * (c * bords + 0.0010), e.pos.xy);
}
