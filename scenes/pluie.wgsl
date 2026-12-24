// Pluie sur la vitre : la ville est floue derrière, et chaque goutte la montre à l'envers.
fn ville(p: vec2f, flou: f32) -> vec3f {
    let large = u.taille.x / u.taille.y;
    var c = mix(vec3f(0.010, 0.012, 0.020), vec3f(0.0020, 0.0026, 0.0052), smoothstep(-1.0, 0.7, p.y));
    c += vec3f(0.018, 0.010, 0.005) * exp(-pow((p.y + 0.35) * 1.7, 2.0));
    for (var i = 0; i < 30; i++) {
        let k = f32(i);
        let h = hasard2(vec2f(k, 61.0));
        let g = hasard2(vec2f(k, 62.0));
        // Rangées de lumières, serrées vers le bas comme dans une rue.
        let ou = vec2f((h.x * 2.0 - 1.0) * (large + 0.25), -0.95 + 1.55 * h.y * h.y + 0.10 * sin(k));
        let r = (0.075 + 0.105 * g.x) * flou;
        let d = length(p - ou);
        let disque = smoothstep(r, r * 0.84, d) * (0.60 + 0.40 * smoothstep(r * 0.30, r * 0.95, d));
        var teinte = vec3f(1.0, 0.64, 0.32);
        if (g.y > 0.46) { teinte = vec3f(0.70, 0.85, 1.0); }
        if (g.y > 0.80) { teinte = vec3f(1.0, 0.13, 0.09); }
        let vie = 0.72 + 0.28 * sin(u.temps * (0.22 + 0.5 * g.x) + g.y * 40.0);
        c += teinte * disque * vie * (0.055 + 0.190 * h.x * g.x) / (0.25 + 0.75 * flou * flou);
    }
    return c;
}
// Goutte qui coule : xy = place dans la goutte, de -1 à 1 ; z = goutte ; w = trace laissée derrière.
fn coulee(p: vec2f, s: f32, graine: f32) -> vec4f {
    let q = p * s;
    let col = floor(q.x);
    let r = hasard2(vec2f(col, graine));
    let y = q.y / 2.8 + u.temps * (0.020 + 0.020 * r.x) + r.y * 9.0;
    let h = hasard2(vec2f(col, floor(y) + graine * 31.0));
    let c = vec2f(fract(q.x) - 0.5, (fract(y) - 0.5) * 2.8);
    let v = fract(u.temps * (0.035 + 0.030 * h.y) + h.x);
    let vie = smoothstep(0.0, 0.12, v) * smoothstep(1.0, 0.94, v) * step(0.30, h.y);
    // Elle glisse par à-coups.
    let pas = v * 4.0;
    let chute = (floor(pas) + smoothstep(0.35, 1.0, fract(pas))) / 4.0;
    let ou = vec2f((h.x - 0.5) * 0.42, 0.95 - 1.85 * chute);
    let axe = ou.x + 0.035 * sin(c.y * 5.0 + h.y * 20.0) - 0.035 * sin(ou.y * 5.0 + h.y * 20.0);
    let taille = (0.105 + 0.085 * h.y) * vie + 0.0001;
    var d = (c - ou) / taille;
    // Plus étroite en haut.
    d.y *= select(0.95, 0.70, d.y > 0.0);
    d.x *= 1.0 + 0.28 * max(d.y, 0.0);
    let goutte = smoothstep(1.0, 0.88, length(d));
    let derriere = smoothstep(0.0, 0.10, c.y - ou.y) * smoothstep(1.35, 0.95, c.y) * exp(-(c.y - ou.y) * 1.3) * vie;
    let trace = smoothstep(taille * 0.75, taille * 0.45, abs(c.x - axe)) * derriere;
    let rang = c.y * 8.0;
    let g = vec2f((c.x - axe) * 13.0, (fract(rang) - 0.5) * 2.4);
    let perle = smoothstep(0.75, 0.60, length(g)) * step(0.45, hasard(vec2f(floor(rang), col + graine * 7.0))) * step(0.02, derriere) * (1.0 - goutte);
    return vec4f(mix(g / 0.75, d, goutte), max(goutte, perle), trace);
}
// Gouttes immobiles, qui sèchent et reviennent.
fn posees(p: vec2f, s: f32, graine: f32) -> vec3f {
    let q = p * s + graine * 3.3;
    let i = floor(q);
    let h = hasard2(i + graine * 90.0);
    let v = fract(u.temps * (0.010 + 0.012 * h.x) + h.y);
    let r = (0.07 + 0.25 * h.x * h.x) * smoothstep(0.0, 0.04, v) * smoothstep(1.0, 0.6, v) * step(0.25, h.y) + 0.0001;
    let d = (q - i - 0.35 - 0.3 * hasard2(i + 33.0)) / r;
    return vec3f(d, smoothstep(1.0, 0.82, length(d)));
}
@fragment fn fs(e: Point) -> @location(0) vec4f {
    let p = plan(e.uv);
    let fuite = (vec2f(u.souris.x, 1.0 - u.souris.y) - 0.5) * vec2f(-0.05, -0.02);
    let a = coulee(p, 2.9, 1.0);
    let b = coulee(p + 0.37, 5.3, 2.0);
    let trace = max(a.w, b.w * 0.8);
    var g = a.xyz;
    if (b.z > g.z) { g = b.xyz; }
    let f = posees(p, 8.5, 1.0);
    let m = posees(p, 17.0, 2.0);
    if (g.z < 0.02 && trace < 0.10) {
        g = f;
        if (m.z > g.z) { g = m; }
    }
    // Vitre embuée ; la trace d'une goutte la rend plus claire.
    var c = ville(p + fuite, 1.75) * (0.80 + 0.45 * trace) + 0.0020;
    if (g.z > 0.001) {
        let l = length(g.xy);
        var goutte = ville(vec2f(p.x * 0.9 - g.x * 0.62, -0.30 - g.y * 0.55) + fuite, 0.62) * 1.25;
        goutte *= 1.0 - 0.80 * smoothstep(0.55, 1.0, l);
        let eclat = smoothstep(0.42, 0.10, length(g.xy - vec2f(-0.38, 0.45)));
        goutte += vec3f(0.85, 0.93, 1.0) * (0.20 * eclat + 0.05 * smoothstep(0.55, 0.95, l) * max(dot(g.xy, vec2f(0.55, -0.80)), 0.0));
        c = mix(c, goutte, g.z);
    }
    let q = e.uv - 0.5;
    return ecran(c * (1.0 - 0.9 * dot(q, q)), e.pos.xy);
}
