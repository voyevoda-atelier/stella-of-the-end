// Effets [lyshader] d'Artemis, réécrits en WGSL d'après le comportement des shaders
// Direct3D 11 du jeu (`system/shader/pc/dx11/*.hlsl`, profil que l'original utilisait).
//
// Conventions de l'original (établies dans l'exécutable) : textures en alpha NON
// prémultiplié, échantillonneur linéaire, bords collés ; le shader rend une couleur non
// prémultipliée, écrite dans une cible 8 bits (donc bornée à 0-1).
// Conventions du moteur réécrit : textures intermédiaires prémultipliées, mélange
// « un, un moins alpha source ». Ce shader fait le pont : il dé-prémultiplie l'entrée si
// on le lui dit (ctrl.z, ctrl.w), applique la formule de l'original sur des couleurs non
// prémultipliées, borne à 0-1 comme la cible de l'original, puis rend en prémultiplié.
// Le masque de couche est ignoré, comme dans les fichiers dx11 (`mask_a = 1.0`).

struct Effet {
    // Mêmes champs et même sens que `Dessin` de rendu/src/couches.wgsl.
    m0: vec4<f32>,
    m1: vec4<f32>,
    rect: vec4<f32>,
    uv: vec4<f32>,
    // x : numéro d'effet (catalogue.rs) ; y : alpha de la couche (0-1) ;
    // z : 1 = texture principale prémultipliée ; w : 1 = texture utilisateur prémultipliée.
    ctrl: vec4<f32>,
    // Constantes propres à l'effet, dans l'ordre du cbuffer de l'original (catalogue.rs).
    p: array<vec4<f32>, 4>,
};

@group(0) @binding(0) var<uniform> u: Effet;
@group(1) @binding(0) var t_fore: texture_2d<f32>;
@group(1) @binding(1) var s: sampler;
@group(2) @binding(0) var t_user: texture_2d<f32>;
@group(2) @binding(1) var s_user: sampler;

const GRIS = vec3<f32>(0.298912, 0.586611, 0.114478);

struct Sortie {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_effet(@builtin(vertex_index) i: u32) -> Sortie {
    let coin = vec2<f32>(f32(i & 1u), f32((i >> 1u) & 1u));
    let p = u.rect.xy + coin * u.rect.zw;
    let ecran = vec2<f32>(u.m0.x * p.x + u.m0.z * p.y + u.m1.x, u.m0.y * p.x + u.m0.w * p.y + u.m1.y);
    var o: Sortie;
    o.pos = vec4<f32>(ecran, 0.0, 1.0);
    o.uv = mix(u.uv.xy, u.uv.zw, coin);
    return o;
}

fn k(i: u32) -> f32 {
    return u.p[i / 4u][i % 4u];
}

fn droite(c: vec4<f32>, premul: f32) -> vec4<f32> {
    if premul > 0.5 {
        if c.a > 0.0 {
            return vec4<f32>(c.rgb / c.a, c.a);
        }
        return vec4<f32>(0.0);
    }
    return c;
}

// textureSampleLevel : permis hors flot de contrôle uniforme, et la texture n'a pas de mipmap
// (Sample de Direct3D lit alors le niveau 0, comme ici).
fn fore(uv: vec2<f32>) -> vec4<f32> {
    return droite(textureSampleLevel(t_fore, s, uv, 0.0), u.ctrl.z);
}

fn user(uv: vec2<f32>) -> vec4<f32> {
    return droite(textureSampleLevel(t_user, s_user, uv, 0.0), u.ctrl.w);
}

// Moyenne pondérée par la couverture combinée (mul, compbr…) ; 0 quand rien n'est couvert
// (l'original divise alors 0 par 0 ; Direct3D écrit un NaN comme 0 dans une cible 8 bits).
fn melange_user(f: vec4<f32>, us: vec4<f32>, c: vec3<f32>) -> vec3<f32> {
    let fa = f.a * (1.0 - us.a) + us.a;
    if fa > 0.0 {
        return (f.rgb * f.a * (1.0 - us.a) + c * us.a) / fa;
    }
    return vec3<f32>(0.0);
}

fn flou(uv: vec2<f32>, pas: vec2<f32>) -> vec4<f32> {
    var f = fore(uv) * k(0u);
    for (var i = 1u; i < 8u; i++) {
        let d = pas * f32(i);
        f += fore(uv + d) * k(i);
        f += fore(uv - d) * k(i);
    }
    return f;
}

fn calculer(uv: vec2<f32>) -> vec4<f32> {
    let alpha = u.ctrl.y;
    let n = u32(u.ctrl.x + 0.5);
    var f = vec4<f32>(0.0);
    switch n {
        // reset
        case 0u: {
            f = fore(uv);
            f.a *= alpha;
        }
        // gray
        case 1u: {
            f = fore(uv);
            f = vec4<f32>(vec3<f32>(dot(f.rgb, GRIS)), f.a * alpha);
        }
        // nega
        case 2u: {
            f = fore(uv);
            f = vec4<f32>(1.0 - f.rgb, f.a * alpha);
        }
        // blend : l'alpha devient la luminance moyenne (l'alpha de l'image est perdu)
        case 3u: {
            f = fore(uv);
            f.a = alpha * ((f.r + f.g + f.b) / 3.0);
        }
        // blend2 : `float f = float3(…)` de l'original garde la seule composante rouge
        case 4u: {
            f = fore(uv);
            let r = f.r;
            f.a = alpha * select(1.0, 1.0 - r, r > 0.78);
        }
        // cadd
        case 5u: {
            f = fore(uv);
            f = vec4<f32>(f.rgb + vec3<f32>(k(0u), k(1u), k(2u)), f.a * alpha);
        }
        // cmul
        case 6u: {
            f = fore(uv);
            f = vec4<f32>(f.rgb * vec3<f32>(k(0u), k(1u), k(2u)), f.a * alpha);
        }
        // rgb : constante négative = composante mise à 0, sinon ajoutée
        case 7u: {
            f = fore(uv);
            let c = vec3<f32>(k(0u), k(1u), k(2u));
            f = vec4<f32>(select(f.rgb + c, vec3<f32>(0.0), c < vec3<f32>(0.0)), f.a * alpha);
        }
        // sepia
        case 8u: {
            f = fore(uv);
            let g = dot(f.rgb, GRIS);
            f = vec4<f32>(g * vec3<f32>(k(0u), k(1u), k(2u)), f.a * alpha);
        }
        // sepia2 : rouge ajouté, vert et bleu multipliés
        case 9u: {
            f = fore(uv);
            let g = dot(f.rgb, GRIS);
            f = vec4<f32>(g + k(0u), g * k(1u), g * k(2u), f.a * alpha);
        }
        // blur_h : poids k(0..7), pas k(8) (= 1 / largeur de l'écran)
        case 10u: {
            f = flou(uv, vec2<f32>(k(8u), 0.0));
            f.a *= alpha;
        }
        // blur_v : pas k(8) (= 1 / hauteur)
        case 11u: {
            f = flou(uv, vec2<f32>(0.0, k(8u)));
            f.a *= alpha;
        }
        // mosaic : size, ratio
        case 12u: {
            let t = vec2<f32>(k(0u) * k(1u), k(0u));
            f = fore(floor(uv * t) / t);
            f.a *= alpha;
        }
        // raster : angle, inter, size
        case 13u: {
            var v = uv;
            v.x += sin(radians(v.y * k(1u) - k(0u))) * k(2u);
            f = fore(v);
            f.a *= alpha;
        }
        // radial : ax, ay, size, fade ; flou rayonnant, sur les quatre composantes
        case 14u: {
            let cent = vec2<f32>(k(0u), k(1u));
            let poss = uv - cent;
            let factor = k(2u) / 8.0 * length(poss);
            let ave = 1.0 / 8.0;
            var fadd = vec4<f32>(0.0);
            for (var i = 1u; i < 8u; i++) {
                fadd += fore(poss * (1.0 - factor * f32(i)) + cent) * ave;
            }
            f = fore(uv) * (ave + (1.0 - ave) * (1.0 - k(3u))) + fadd * k(3u);
            f.a *= alpha;
        }
        // uzumaki (seulement dans pc/dx11) : width, height, size, radius
        case 15u: {
            let ecran = vec2<f32>(k(0u), k(1u));
            let centre = ecran / 2.0;
            let pos = uv * ecran - centre;
            let len = length(pos);
            var v = uv;
            if len < k(3u) {
                let uzu = clamp(1.0 - len / k(3u), 0.0, 1.0) * k(2u);
                let x = pos.x * cos(uzu) - pos.y * sin(uzu);
                let y = pos.x * sin(uzu) + pos.y * cos(uzu);
                v = (vec2<f32>(x, y) + centre) / ecran;
            }
            f = fore(v);
            f.a *= alpha;
        }
        // add : textureUser ajoutée, pondérée par son alpha et param
        case 16u: {
            f = fore(uv);
            let us = user(uv);
            f = vec4<f32>(f.rgb + us.a * us.rgb * k(0u), f.a * alpha);
        }
        // screen
        case 17u: {
            f = fore(uv);
            let us = user(uv);
            f = vec4<f32>(1.0 - (1.0 - f.rgb) * (1.0 - us.rgb * us.a), f.a * alpha);
        }
        // mul
        case 18u: {
            f = fore(uv);
            let us = user(uv);
            f = vec4<f32>(f.rgb * (melange_user(f, us, us.rgb) + (1.0 - k(0u))), f.a * alpha);
        }
        // compbr, compbrc (même calcul : le maximum par composante)
        case 19u, 20u: {
            f = fore(uv);
            let us = user(uv);
            f = vec4<f32>(melange_user(f, us, max(f.rgb, us.rgb)) * k(0u), f.a * alpha);
        }
        // compdk, compdkc (minimum par composante)
        case 21u, 22u: {
            f = fore(uv);
            let us = user(uv);
            f = vec4<f32>(melange_user(f, us, min(f.rgb, us.rgb)) * k(0u), f.a * alpha);
        }
        default: {
            f = fore(uv);
            f.a *= alpha;
        }
    }
    return f;
}

@fragment
fn fs_effet(i: Sortie) -> @location(0) vec4<f32> {
    let f = calculer(i.uv);
    // Cible 8 bits de l'original : couleur et alpha bornés avant le mélange.
    let a = clamp(f.a, 0.0, 1.0);
    return vec4<f32>(clamp(f.rgb, vec3<f32>(0.0), vec3<f32>(1.0)) * a, a);
}
