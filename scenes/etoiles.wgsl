// Ciel étoilé : la Voie lactée tourne lentement, avec parfois une étoile filante.
fn tourne(p: vec2f, a: f32) -> vec2f { return vec2f(p.x * cos(a) - p.y * sin(a), p.x * sin(a) + p.y * cos(a)); }
fn etoiles(p: vec2f, s: f32, seuil: f32) -> vec3f {
    let q = p * s;
    let i = floor(q);
    var c = vec3f(0.0);
    let px = s * 2.0 / u.taille.y;
    for (var a = -1; a < 2; a++) {
        for (var b = -1; b < 2; b++) {
            let id = i + vec2f(f32(a), f32(b));
            let h = hasard2(id);
            if (h.x < seuil) { continue; }
            let k = hasard2(id + 7.0);
            let d = length(q - id - 0.15 - 0.7 * k);
            let eclat = pow((h.x - seuil) / (1.0 - seuil), 9.0);
            let bat = 0.80 + 0.20 * sin(u.temps * (0.8 + 2.5 * k.x) + k.y * 40.0);
            let r = max(0.020 + 0.022 * eclat, 0.62 * px);
            let teinte = mix(vec3f(0.72, 0.84, 1.0), vec3f(1.0, 0.86, 0.70), smoothstep(0.55, 1.0, h.y));
            c += teinte * bat * (0.05 + 1.9 * eclat) * (exp(-d * d / (r * r)) + 0.0035 * eclat / (d * d + 0.008) * smoothstep(1.0, 0.15, d)) * min(1.0, 0.030 / r);
        }
    }
    return c;
}
@fragment fn fs(e: Point) -> @location(0) vec4f {
    let p0 = plan(e.uv);
    let centre = vec2f(0.55, -1.35);
    let p = tourne(p0 - centre, u.temps * 0.0042) + centre + (u.souris - 0.5) * vec2f(-0.018, 0.012);
    // La bande de la Voie lactée, avec ses nuages de poussière.
    let q = tourne(p - vec2f(0.05, 0.0), 0.62);
    let ride = nuage(q * vec2f(1.4, 2.6) + 3.0, 5) - 0.48;
    let large = q.y + 0.30 * ride;
    let bande = exp(-large * large * 5.5);
    let coeur = exp(-large * large * 26.0) * (0.45 + 0.55 * smoothstep(1.7, -0.5, abs(q.x - 0.2)));
    let gaz = nuage(q * 3.1 + 11.0, 6);
    let poussiere = smoothstep(0.40, 0.72, nuage(q * vec2f(2.1, 4.6) + vec2f(5.0, 1.0), 6) + 0.16 * exp(-large * large * 60.0));
    var c = mix(vec3f(0.0016, 0.0022, 0.0048), vec3f(0.0040, 0.0050, 0.0085), smoothstep(0.9, -1.0, p0.y));
    c += vec3f(0.024, 0.027, 0.044) * bande * (0.30 + 1.15 * gaz * gaz);
    c += vec3f(0.092, 0.072, 0.062) * coeur * gaz * 1.5;
    c *= 1.0 - 0.82 * poussiere * bande;
    c += etoiles(p, 7.0, 0.62) + etoiles(p + 3.7, 19.0, 0.55) * (0.35 + 0.60 * bande) + etoiles(p + 9.1, 44.0, 0.45) * (0.12 + 0.85 * bande * (1.0 - 0.7 * poussiere));
    // Une étoile filante de temps en temps.
    let tour = floor(u.temps / 9.0);
    let h = hasard2(vec2f(tour, 3.0));
    let v = fract(u.temps / 9.0) * 9.0 - 1.0 - 5.0 * h.x;
    if (v > 0.0 && v < 1.1) {
        let dir = normalize(vec2f(0.8 * sign(h.y - 0.5), -0.38 - 0.3 * h.x));
        let ou = vec2f((h.x - 0.5) * 2.2, 0.35 + 0.5 * h.y) + dir * v * 1.15;
        let r = p0 - ou;
        let long = dot(r, -dir);
        let cote = abs(dot(r, vec2f(-dir.y, dir.x)));
        let queue = smoothstep(0.0, 0.015, long) * exp(-long * 7.5);
        c += vec3f(0.85, 0.93, 1.0) * queue * exp(-cote * cote * u.taille.y * u.taille.y * 0.30) * sin(v / 1.1 * 3.14159) * 1.6;
    }
    // Montagnes en ombre.
    let crete = -0.80 + 0.36 * nuage(vec2f(p0.x * 1.1 + 2.0, 4.0), 6) - 0.06 * abs(p0.x);
    let bord = smoothstep(0.0, 3.0 / u.taille.y, crete - p0.y);
    c = mix(c, vec3f(0.0007, 0.0009, 0.0016), bord);
    return ecran(c, e.pos.xy);
}
