struct Sortie {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

// Transition : `t` = image d'avant, `t2` = image d'après, `regle` = image de règle.
struct Fondu {
    // x : avancement 0-1 ; y : 1 = règle ; z : largeur du dégradé `vague` (niveaux 0-255).
    p: vec4<f32>,
};
@group(0) @binding(0) var<uniform> f: Fondu;
@group(0) @binding(1) var avant: texture_2d<f32>;
@group(0) @binding(2) var apres: texture_2d<f32>;
@group(0) @binding(3) var regle: texture_2d<f32>;
@group(0) @binding(4) var s2: sampler;

@vertex
fn vs_plein(@builtin(vertex_index) i: u32) -> Sortie {
    let coin = vec2<f32>(f32(i & 1u), f32((i >> 1u) & 1u));
    var o: Sortie;
    o.pos = vec4<f32>(coin.x * 2.0 - 1.0, 1.0 - coin.y * 2.0, 0.0, 1.0);
    o.uv = coin;
    return o;
}

@fragment
fn fs_fondu(i: Sortie) -> @location(0) vec4<f32> {
    let a = textureSample(avant, s2, i.uv);
    let b = textureSample(apres, s2, i.uv);
    var k = f.p.x;
    if f.p.y > 0.5 {
        // Formule du shader intégré à l'exécutable (Rev.3137) : seuil linéaire de
        // -vague à 255 + vague, opacité = saturate((seuil + vague - règle) / (2 vague)).
        // La nouvelle image paraît d'abord là où la règle est noire.
        let g = textureSample(regle, s2, i.uv).r * 255.0;
        let v = f.p.z;
        let seuil = -v + f.p.x * (255.0 + 2.0 * v);
        if v > 0.0 {
            k = clamp((seuil + v - g) / (2.0 * v), 0.0, 1.0);
        } else {
            k = select(0.0, 1.0, seuil >= g);
        }
    }
    return mix(a, b, k);
}
