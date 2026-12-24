// Route de nuit : les phares laissent des traînées de lumière, comme sur une photo en pose longue.
const HORIZON: f32 = 0.10;
fn virage(z: f32) -> f32 { return 3.4 * (1.0 - cos(z * 0.115)) + 0.35 * sin(z * 0.23); }
// Une rangée de feux, à cette hauteur au-dessus de la route.
fn feux(p: vec2f, haut: f32, voie: f32, sens: f32, epais: f32) -> f32 {
    let y = HORIZON - p.y;
    if (y * (1.0 - haut) <= 0.0004) { return 0.0; }
    let z = (1.0 - haut) / y;
    if (z > 90.0) { return 0.0; }
    let ecart = p.x * z * 0.78 - virage(z) - voie;
    let large = sqrt(epais * epais + pow(z * 1.7 / u.taille.y, 2.0));
    // Des voitures passent : la lumière avance le long de la traînée.
    let v = bruit(vec2f(z * 0.16 + sens * u.temps * 0.55 + voie * 13.0, voie * 7.0));
    let w = bruit(vec2f(z * 0.55 + sens * u.temps * 1.6 + voie * 5.0, voie * 3.0));
    let vie = 0.10 + 1.25 * v * v + 0.55 * w * w * v;
    let fil = exp(-ecart * ecart / (large * large)) * epais / large;
    let halo = 0.055 * exp(-abs(ecart) / (0.16 + z * 0.012));
    return (fil * 2.3 + halo) * vie * exp(-z * 0.028) * smoothstep(0.0, 0.05, y);
}
@fragment fn fs(e: Point) -> @location(0) vec4f {
    var p = plan(e.uv);
    p += (vec2f(u.souris.x, 1.0 - u.souris.y) - 0.5) * vec2f(-0.03, -0.015);
    let blanc = vec3f(1.0, 0.93, 0.80);
    let rouge = vec3f(1.0, 0.075, 0.045);
    var c = vec3f(0.0);
    // Le ciel, un peu éclairé par la ville au loin.
    let ville = exp(-pow((p.x - 0.62) * 0.85, 2.0)) * exp(-abs(p.y - HORIZON) * 5.5);
    c += vec3f(0.0035, 0.0045, 0.0075) + vec3f(0.060, 0.038, 0.024) * ville;
    // Collines.
    let crete = HORIZON + 0.035 + 0.13 * nuage(vec2f(p.x * 1.25 + 4.0, 2.0), 5) - 0.05;
    let crete2 = HORIZON + 0.015 + 0.07 * nuage(vec2f(p.x * 2.6 + 9.0, 7.0), 5) - 0.03;
    if (p.y < crete) { c = vec3f(0.0030, 0.0034, 0.0050) + vec3f(0.010, 0.007, 0.005) * ville; }
    if (p.y < crete2) { c = vec3f(0.0014, 0.0016, 0.0024); }
    // Lumières de la ville.
    for (var i = 0; i < 26; i++) {
        let h = hasard2(vec2f(f32(i), 41.0));
        let ou = vec2f(0.62 + (h.x - 0.5) * 1.5, HORIZON + 0.010 + 0.035 * h.y * h.y);
        let d = length(p - ou);
        let feu = 0.6 + 0.4 * sin(u.temps * (0.5 + h.y) + f32(i));
        c += mix(vec3f(1.0, 0.62, 0.30), vec3f(0.85, 0.92, 1.0), step(0.6, h.y)) * (0.0000085 * feu / (d * d + 0.0000045));
    }
    if (p.y < HORIZON) {
        // Goudron mouillé, qui renvoie la lumière.
        let z = 1.0 / (HORIZON - p.y);
        let x = p.x * z * 0.78 - virage(z);
        let grain = nuage(vec2f(x * 2.5, z * 6.0), 3);
        c = vec3f(0.0022, 0.0025, 0.0034) * (0.6 + grain);
        let sur = smoothstep(4.6, 3.9, abs(x + 0.1));
        let r = vec2f(p.x + (grain - 0.4) * 0.012, p.y);
        var m = vec3f(0.0);
        m += blanc * (feux(r, -0.30, -1.35, 1.0, 0.16) + feux(r, -0.30, -2.75, 1.0, 0.16));
        m += rouge * (feux(r, -0.34, 1.15, -1.0, 0.17) + feux(r, -0.34, 2.60, -1.0, 0.17));
        c += m * 0.13 * sur * (0.35 + grain);
        // Bandes blanches.
        for (var i = 0; i < 2; i++) {
            let b = select(-4.05, 3.95, i == 1);
            c += 0.020 * exp(-pow((x - b) / (0.035 + z * 0.002), 2.0)) * exp(-z * 0.06);
        }
    }
    var b = 0.0;
    var r = 0.0;
    for (var i = 0; i < 2; i++) {
        let k = f32(i);
        b += feux(p, 0.42, -1.05 - 1.40 * k, 1.0, 0.030) + feux(p, 0.42, -1.70 - 1.40 * k, 1.0, 0.030) + 0.6 * feux(p, 0.50, -1.38 - 1.40 * k, 1.0, 0.016);
        r += feux(p, 0.46, 0.85 + 1.45 * k, -1.0, 0.032) + feux(p, 0.46, 1.48 + 1.45 * k, -1.0, 0.032) + 0.7 * feux(p, 0.62, 1.16 + 1.45 * k, -1.0, 0.014);
    }
    c += blanc * b + rouge * r + vec3f(1.0, 0.5, 0.3) * r * r * 0.10;
    return ecran(c * 1.15, e.pos.xy);
}
