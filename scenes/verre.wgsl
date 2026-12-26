// Verre liquide : des gouttes de verre se rejoignent et se séparent devant des rais de lumière.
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
