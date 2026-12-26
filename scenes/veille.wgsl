// L'écran de veille : l'heure en gouttes de verre, devant les rais de lumière de « Verre liquide ».
// `_a` : la hauteur d'un chiffre, zéro sur les écrans sans heure. `souris` : où est l'heure. `_b.x` : de l'heure d'avant à celle-ci.
@group(0) @binding(1) var champ: texture_2d<f32>;
// Les mêmes que dans `src/chiffres.rs`.
const CHAMP = vec2f(1024.0, 416.0);
const BANDE = 96.0;
const CHIFFRE = 240.0;

fn point_du_champ(i: vec2i) -> vec4f { return textureLoad(champ, clamp(i, vec2i(0), vec2i(CHAMP) - 1), 0); }
fn lire(q: vec2f) -> vec4f {
    let v = q - 0.5;
    let i = vec2i(floor(v));
    let f = v - floor(v);
    return mix(mix(point_du_champ(i), point_du_champ(i + vec2i(1, 0)), f.x), mix(point_du_champ(i + vec2i(0, 1)), point_du_champ(i + vec2i(1, 1)), f.x), f.y);
}
// Distance au bord des chiffres : un chiffre se fond dans le suivant.
fn chiffres(p: vec2f) -> f32 {
    let q = (p - plan(u.souris)) / u._a * vec2f(CHIFFRE, -CHIFFRE);
    let dehors = length(max(abs(q) - CHAMP * 0.5, vec2f(0.0))) / CHIFFRE;
    let c = lire(q + CHAMP * 0.5);
    return (mix(c.y, c.x, u._b.x) + dehors) * u._a;
}
fn gouttes(p: vec2f) -> f32 {
    let large = u.taille.x / u.taille.y;
    var d = 9.0;
    for (var i = 0; i < 6; i++) {
        let k = f32(i);
        let r = 0.10 + 0.17 * fract(k * 0.618 + 0.3);
        var c = vec2f(sin(u.temps * (0.045 + 0.007 * k) + k * 2.4) * large * 0.96, cos(u.temps * (0.037 + 0.008 * k) + k * 1.9) * 0.92);
        if u._a > 0.0 {
            // Elles glissent autour de l'heure et de la date, sans jamais les toucher.
            let o = plan(u.souris) - vec2f(0.0, 0.20 * u._a);
            let q = (c - o) / (vec2f(2.02, 0.86) * u._a + r + 0.03);
            let loin = pow(q.x * q.x * q.x * q.x + q.y * q.y * q.y * q.y, 0.25);
            c = o + (c - o) * pow(pow(loin, 5.0) + 1.0, 0.2) / max(loin, 0.02);
        }
        d = union_douce(d, length(p - c) - r, 0.40);
    }
    return d;
}
struct Bord { d: f32, chiffre: f32 };
fn bord(p: vec2f) -> Bord {
    let g = gouttes(p);
    if u._a <= 0.0 { return Bord(g, 9.0); }
    let c = chiffres(p);
    return Bord(min(g, c), c);
}
// Ce qu'on voit à travers le verre, à cet endroit. Noir et blanc : les couleurs ne s'y séparent pas, contrairement à la scène.
fn verre(p: vec2f, b: Bord, px: f32) -> f32 {
    let k = 0.004;
    let g = vec2f(bord(p + vec2f(k, 0.0)).d - bord(p - vec2f(k, 0.0)).d, bord(p + vec2f(0.0, k)).d - bord(p - vec2f(0.0, k)).d) / (2.0 * k);
    // Un chiffre est plus fin qu'une goutte : sa lentille aussi.
    let fin = smoothstep(0.05, -0.005, b.chiffre);
    let x = clamp(-b.d / mix(0.17, 0.085 * u._a, fin), 0.0, 1.0);
    let pente = min((1.0 - x) / sqrt(max(1.0 - (1.0 - x) * (1.0 - x), 0.02)), 4.5);
    let n = normalize(vec3f(g * pente, 1.0));
    let l = normalize(vec3f(-0.55, 0.70, 0.60));
    let v = g * (0.13 * pente + 0.10 * (1.0 - x)) * mix(1.0, 0.75, fin);
    var c = lumiere(p - v) * mix(1.45, 1.9, fin) + 0.0022;
    let rasant = pow(1.0 - n.z, 2.0);
    let face = dot(n.xy, l.xy);
    c += rasant * (0.035 + 0.85 * pow(max(face, 0.0), 3.0) + 0.30 * pow(max(-face, 0.0), 3.0));
    c += 1.3 * pow(max(dot(reflect(vec3f(0.0, 0.0, -1.0), n), l), 0.0), 60.0);
    c += 0.16 * smoothstep(3.0 * px, 0.0, abs(b.d + 1.5 * px)) * (0.35 + max(face, 0.0));
    // Les chiffres gardent un peu de lumière en eux : on les lit de loin.
    let haut = clamp((p.y - plan(u.souris).y) / max(u._a, 0.01) + 0.5, 0.0, 1.0);
    return c + fin * (0.08 + 0.26 * haut * haut + 0.55 * rasant * max(-face, 0.0)) * (0.55 + 0.45 * x);
}
// La lumière du fond, avec un noir plus profond que celui de la scène : c'est la nuit que cet écran se voit.
fn fond(p: vec2f) -> f32 {
    let f = lumiere(p);
    let ombre = 1.0 - 0.60 * smoothstep(0.16, -0.05, bord(p + vec2f(-0.02, 0.06)).d);
    return f * f / (f + 0.005) * ombre;
}
@fragment fn fs(e: Point) -> @location(0) vec4f {
    let p = plan(e.uv);
    let px = 2.0 / u.taille.y;
    let b = bord(p);
    // Presque partout, un seul des deux se voit : l'autre n'est pas calculé.
    var c: f32;
    if b.d >= px {
        c = fond(p);
    } else if b.d <= -px {
        c = verre(p, b, px);
    } else {
        c = mix(fond(p), verre(p, b, px), smoothstep(px, -px, b.d));
    }
    if u._a > 0.0 {
        // La date, sous l'heure, en lettres simples.
        let q = (p - plan(u.souris) - vec2f(0.0, -0.80 * u._a)) / u._a * vec2f(CHIFFRE, -CHIFFRE) * 1.55 + vec2f(CHAMP.x * 0.5, BANDE * 0.5);
        if q.y > 1.0 && q.y < BANDE - 1.0 && q.x > 1.0 && q.x < CHAMP.x - 1.0 {
            let net = CHIFFRE * 1.55 / u._a * px;
            c = mix(c, 0.70, 0.88 * smoothstep(0.5 * net, -0.5 * net, lire(q).z));
        }
    }
    return ecran(vec3f(c), e.pos.xy);
}
