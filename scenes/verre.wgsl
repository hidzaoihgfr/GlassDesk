// Verre liquide : des gouttes de verre se rejoignent et se séparent devant des rais de lumière.
fn rai(x: f32, large: f32) -> f32 { return exp(-x * x / (large * large)); }
fn lumiere(p: vec2f) -> f32 {
    let t = u.temps * 0.05;
    let q = p + vec2f(0.05 * sin(p.y * 2.0 + t * 3.0), 0.0);
    let x = q.x * 0.80 + q.y * 0.60;
    var s = 0.0012 + 0.0045 * bruit(p * 1.3 + t);
    for (var i = 0; i < 11; i++) {
        let k = f32(i);
        let h = hasard2(vec2f(k, 5.0));
        let ou = (fract(h.x + k * 0.382 + t * (0.04 + 0.05 * h.y)) - 0.5) * 5.0;
        let force = 0.35 + 0.65 * sin(t * (1.1 + h.y) + k * 2.0) * sin(t * (1.1 + h.y) + k * 2.0);
        s += 0.105 * force * force * rai(x - ou, 0.020 + 0.085 * h.y * h.y) + 0.0045 * force * rai(x - ou, 0.36);
    }
    return s;
}
fn union_douce(a: f32, b: f32, k: f32) -> f32 {
    let h = max(k - abs(a - b), 0.0) / k;
    return min(a, b) - h * h * h * k / 6.0;
}
// Distance au bord des gouttes : négative à l'intérieur.
fn bord(p: vec2f) -> f32 {
    let large = u.taille.x / u.taille.y;
    var d = length(p - plan(u.souris)) - 0.10;
    for (var i = 0; i < 8; i++) {
        let k = f32(i);
        let c = vec2f(sin(u.temps * (0.075 + 0.011 * k) + k * 2.4) * large * 0.80, cos(u.temps * (0.062 + 0.013 * k) + k * 1.9) * 0.70);
        d = union_douce(d, length(p - c) - (0.13 + 0.20 * fract(k * 0.618 + 0.3)), 0.42);
    }
    return d;
}
@fragment fn fs(e: Point) -> @location(0) vec4f {
    let p = plan(e.uv);
    let px = 2.0 / u.taille.y;
    let d = bord(p);
    let k = 0.004;
    let g = vec2f(bord(p + vec2f(k, 0.0)) - bord(p - vec2f(k, 0.0)), bord(p + vec2f(0.0, k)) - bord(p - vec2f(0.0, k))) / (2.0 * k);
    // Le bord est bombé comme une lentille, le milieu presque plat.
    let x = clamp(-d / 0.17, 0.0, 1.0);
    let pente = min((1.0 - x) / sqrt(max(1.0 - (1.0 - x) * (1.0 - x), 0.02)), 4.5);
    let n = normalize(vec3f(g * pente, 1.0));
    let l = normalize(vec3f(-0.55, 0.70, 0.60));
    // Les trois couleurs ne dévient pas tout à fait pareil : un fin liseré irisé.
    let v = g * (0.13 * pente + 0.10 * (1.0 - x));
    var verre = vec3f(lumiere(p - v * 0.90), lumiere(p - v), lumiere(p - v * 1.12)) * 1.45 + 0.0022;
    let rasant = pow(1.0 - n.z, 2.0);
    let face = dot(n.xy, l.xy);
    verre += rasant * (0.035 + 0.85 * pow(max(face, 0.0), 3.0) + 0.30 * pow(max(-face, 0.0), 3.0));
    verre += 1.3 * pow(max(dot(reflect(vec3f(0.0, 0.0, -1.0), n), l), 0.0), 60.0);
    // Fin trait de lumière tout au bord.
    verre += 0.16 * smoothstep(3.0 * px, 0.0, abs(d + 1.5 * px)) * (0.35 + max(face, 0.0));
    let ombre = 1.0 - 0.60 * smoothstep(0.16, -0.05, bord(p + vec2f(-0.02, 0.06)));
    return ecran(mix(vec3f(lumiere(p) * ombre), verre, smoothstep(px, -px, d)), e.pos.xy);
}
