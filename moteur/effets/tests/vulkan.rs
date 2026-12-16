//! Sans appareil Vulkan sous la main : on vérifie que le WGSL se traduit en SPIR-V 1.0
//! (Vulkan 1.0, Android) et en GLSL ES 3.00 (repli GLES de wgpu), avec les capacités
//! minimales de naga.

use naga::valid::{Capabilities, ValidationFlags, Validator};

fn module() -> (naga::Module, naga::valid::ModuleInfo) {
    let src = stella_effets::gpu::SOURCE;
    let m = naga::front::wgsl::parse_str(src).unwrap_or_else(|e| panic!("{}", e.emit_to_string(src)));
    let i = Validator::new(ValidationFlags::all(), Capabilities::empty()).validate(&m).unwrap();
    (m, i)
}

const ENTREES: [(naga::ShaderStage, &str); 2] = [(naga::ShaderStage::Vertex, "vs_effet"), (naga::ShaderStage::Fragment, "fs_effet")];

#[test]
fn spirv_vulkan_1_0() {
    let (m, i) = module();
    for (etage, point) in ENTREES {
        let options = naga::back::spv::Options { lang_version: (1, 0), ..Default::default() };
        let p = naga::back::spv::PipelineOptions { shader_stage: etage, entry_point: point.into() };
        let mots = naga::back::spv::write_vec(&m, &i, &options, Some(&p)).unwrap();
        assert_eq!(mots[0], 0x0723_0203, "nombre magique SPIR-V");
        assert!(mots.len() > 100);
    }
}

#[test]
fn glsl_es_300() {
    let (m, i) = module();
    for (etage, point) in ENTREES {
        let options = naga::back::glsl::Options { version: naga::back::glsl::Version::Embedded { version: 300, is_webgl: false }, ..Default::default() };
        let p = naga::back::glsl::PipelineOptions { shader_stage: etage, entry_point: point.into(), multiview: None };
        let mut texte = String::new();
        let mut w = naga::back::glsl::Writer::new(&mut texte, &m, &i, &options, &p, naga::proc::BoundsCheckPolicies::default()).unwrap();
        w.write().unwrap();
        assert!(texte.starts_with("#version 300 es"));
    }
}
