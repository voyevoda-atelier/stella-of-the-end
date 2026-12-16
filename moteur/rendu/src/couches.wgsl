// Couches d'Artemis : image × couleur, sortie en alpha prémultiplié
// (mélange « un, un moins alpha source »).

struct Dessin {
    // Repère de la couche (pixels) → écran (coordonnées normalisées) : colonnes a,b / c,d / e,f.
    m0: vec4<f32>,
    m1: vec4<f32>,
    // x, y, largeur, hauteur du rectangle dessiné, dans le repère de la couche.
    rect: vec4<f32>,
    // Rectangle de l'image à lire (uv) : x0, y0, x1, y1.
    uv: vec4<f32>,
    // Multiplicateur de couleur (rgb) et alpha.
    couleur: vec4<f32>,
    // x : 1 = aplat (pas de texture) ; y : niveaux de gris ; z : négatif ;
    // w : 1 = texture déjà en alpha prémultiplié (présentation) ; 2 = groupe rendu à part.
    mode: vec4<f32>,
};

@group(0) @binding(0) var<uniform> d: Dessin;
@group(1) @binding(0) var t: texture_2d<f32>;
@group(1) @binding(1) var s: sampler;

struct Sortie {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> Sortie {
    let coin = vec2<f32>(f32(i & 1u), f32((i >> 1u) & 1u));
    let p = d.rect.xy + coin * d.rect.zw;
    let ecran = vec2<f32>(d.m0.x * p.x + d.m0.z * p.y + d.m1.x, d.m0.y * p.x + d.m0.w * p.y + d.m1.y);
    var o: Sortie;
    o.pos = vec4<f32>(ecran, 0.0, 1.0);
    o.uv = mix(d.uv.xy, d.uv.zw, coin);
    return o;
}

@fragment
fn fs_main(i: Sortie) -> @location(0) vec4<f32> {
    if d.mode.w > 1.5 {
        // Surface d'un groupe `intermediate_render="2"` : posée comme une image en alpha droit,
        // alors que ses couleurs portent déjà l'alpha (mélange matériel de l'original, relevé
        // dans l'exécutable) ; son alpha vaut a² + A. Le groupe "1" passe par mode.w = 1.
        let p = textureSample(t, s, i.uv);
        return vec4<f32>(p.rgb * p.a * d.couleur.rgb * d.couleur.a, p.a * d.couleur.a);
    }
    if d.mode.w > 0.5 {
        let p = textureSample(t, s, i.uv);
        return vec4<f32>(p.rgb * d.couleur.rgb * d.couleur.a, p.a * d.couleur.a);
    }
    // Ordre de l'original : négatif, puis gris, puis multiplicateur de couleur.
    var c = vec4<f32>(1.0);
    if d.mode.x < 0.5 {
        c = textureSample(t, s, i.uv);
    }
    var rgb = c.rgb;
    if d.mode.z > 0.5 {
        rgb = vec3<f32>(1.0) - rgb;
    }
    if d.mode.y > 0.5 {
        rgb = vec3<f32>(dot(rgb, vec3<f32>(0.298912, 0.586611, 0.114478)));
    }
    rgb = rgb * d.couleur.rgb;
    c.a = c.a * d.couleur.a;
    return vec4<f32>(rgb * c.a, c.a);
}

