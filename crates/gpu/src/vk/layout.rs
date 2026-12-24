//! What decides, beside a program's own text and state, what a driver makes of it: how the tables lie that programs read by, and which of the interface's formats and comparisons ours are.
//!
//! What earlier runs kept of a driver's work holds as long as this file, `pipeline.rs` and `format.rs` are the same (`build.rs`): so an update that changes other things of the device layer
//! costs no player their finished programs, and nothing that matters to one stands elsewhere.

use super::err;
use crate::{Compare, Format, UNIFORMS};
use ash::vk;

/// Entries of the table of samplers.
pub(crate) const MAX_SAMPLERS: u32 = 2048;

/// The one table's bindings, with `n` images of each kind.
pub(crate) fn kinds(n: u32) -> [(vk::DescriptorType, u32); 5] {
    use vk::DescriptorType as T;
    [(T::SAMPLED_IMAGE, n), (T::STORAGE_IMAGE, n), (T::SAMPLER, MAX_SAMPLERS), (T::SAMPLED_IMAGE, n), (T::STORAGE_IMAGE, n)]
}
pub(crate) fn table(dev: &ash::Device, n: u32) -> Result<vk::DescriptorSetLayout, String> {
    let binds: Vec<_> = kinds(n).iter().enumerate().map(|(i, k)| vk::DescriptorSetLayoutBinding::default().binding(i as u32).descriptor_type(k.0).descriptor_count(k.1).stage_flags(vk::ShaderStageFlags::ALL)).collect();
    let f = vk::DescriptorBindingFlags::PARTIALLY_BOUND | vk::DescriptorBindingFlags::UPDATE_AFTER_BIND | vk::DescriptorBindingFlags::UPDATE_UNUSED_WHILE_PENDING;
    let flags = [f; 5];
    let mut bf = vk::DescriptorSetLayoutBindingFlagsCreateInfo::default().binding_flags(&flags);
    // SAFETY: plain object creation.
    err("table layout", unsafe { dev.create_descriptor_set_layout(&vk::DescriptorSetLayoutCreateInfo::default().bindings(&binds).flags(vk::DescriptorSetLayoutCreateFlags::UPDATE_AFTER_BIND_POOL).push_next(&mut bf), None) })
}
/// What a draw or run brings along: a uniform buffer at each binding, the first half for vertex and compute programs.
pub(crate) fn draws(dev: &ash::Device) -> Result<vk::DescriptorSetLayout, String> {
    let binds: Vec<_> = (0..UNIFORMS).map(|i| vk::DescriptorSetLayoutBinding::default().binding(i).descriptor_type(vk::DescriptorType::UNIFORM_BUFFER).descriptor_count(1).stage_flags(vk::ShaderStageFlags::ALL)).collect();
    // SAFETY: plain object creation.
    unsafe { Ok(err("uniform buffers", dev.create_descriptor_set_layout(&vk::DescriptorSetLayoutCreateInfo::default().bindings(&binds).flags(vk::DescriptorSetLayoutCreateFlags::PUSH_DESCRIPTOR_KHR), None))?) }
}
/// The layout all programs share: the table, what each draw brings, 128 bytes of words.
pub(crate) fn all(dev: &ash::Device, table: vk::DescriptorSetLayout, draws: vk::DescriptorSetLayout) -> Result<vk::PipelineLayout, String> {
    let (sets, words) = ([table, draws], [vk::PushConstantRange::default().stage_flags(vk::ShaderStageFlags::ALL).size(128)]);
    // SAFETY: plain object creation.
    err("pipeline layout", unsafe { dev.create_pipeline_layout(&vk::PipelineLayoutCreateInfo::default().set_layouts(&sets).push_constant_ranges(&words), None) })
}

/// Vulkan's format of each DXGI number.
#[rustfmt::skip]
pub(crate) fn vk_format(f: Format) -> vk::Format {
    use vk::Format as V;
    match f.0 {
        1 | 2 => V::R32G32B32A32_SFLOAT, 3 => V::R32G32B32A32_UINT, 4 => V::R32G32B32A32_SINT,
        5 | 6 => V::R32G32B32_SFLOAT, 7 => V::R32G32B32_UINT, 8 => V::R32G32B32_SINT,
        9 | 10 => V::R16G16B16A16_SFLOAT, 11 => V::R16G16B16A16_UNORM, 12 => V::R16G16B16A16_UINT, 13 => V::R16G16B16A16_SNORM, 14 => V::R16G16B16A16_SINT,
        15 | 16 => V::R32G32_SFLOAT, 17 => V::R32G32_UINT, 18 => V::R32G32_SINT,
        19..=22 | 44..=47 => V::D32_SFLOAT_S8_UINT,
        23 | 24 => V::A2B10G10R10_UNORM_PACK32, 25 => V::A2B10G10R10_UINT_PACK32, 26 => V::B10G11R11_UFLOAT_PACK32,
        27 | 28 => V::R8G8B8A8_UNORM, 29 => V::R8G8B8A8_SRGB, 30 => V::R8G8B8A8_UINT, 31 => V::R8G8B8A8_SNORM, 32 => V::R8G8B8A8_SINT,
        33 | 34 => V::R16G16_SFLOAT, 35 => V::R16G16_UNORM, 36 => V::R16G16_UINT, 37 => V::R16G16_SNORM, 38 => V::R16G16_SINT,
        39 | 41 => V::R32_SFLOAT, 40 => V::D32_SFLOAT, 42 => V::R32_UINT, 43 => V::R32_SINT,
        48 | 49 => V::R8G8_UNORM, 50 => V::R8G8_UINT, 51 => V::R8G8_SNORM, 52 => V::R8G8_SINT,
        53 | 56 => V::R16_UNORM, 54 => V::R16_SFLOAT, 55 => V::D16_UNORM, 57 => V::R16_UINT, 58 => V::R16_SNORM, 59 => V::R16_SINT,
        60 | 61 | 65 => V::R8_UNORM, 62 => V::R8_UINT, 63 => V::R8_SNORM, 64 => V::R8_SINT,
        67 => V::E5B9G9R9_UFLOAT_PACK32,
        70 | 71 => V::BC1_RGBA_UNORM_BLOCK, 72 => V::BC1_RGBA_SRGB_BLOCK, 73 | 74 => V::BC2_UNORM_BLOCK, 75 => V::BC2_SRGB_BLOCK,
        76 | 77 => V::BC3_UNORM_BLOCK, 78 => V::BC3_SRGB_BLOCK, 79 | 80 => V::BC4_UNORM_BLOCK, 81 => V::BC4_SNORM_BLOCK,
        82 | 83 => V::BC5_UNORM_BLOCK, 84 => V::BC5_SNORM_BLOCK, 85 => V::R5G6B5_UNORM_PACK16, 86 => V::A1R5G5B5_UNORM_PACK16,
        87 | 88 | 90 | 92 => V::B8G8R8A8_UNORM, 91 | 93 => V::B8G8R8A8_SRGB,
        94 | 95 => V::BC6H_UFLOAT_BLOCK, 96 => V::BC6H_SFLOAT_BLOCK, 97 | 98 => V::BC7_UNORM_BLOCK, 99 => V::BC7_SRGB_BLOCK,
        _ => V::UNDEFINED,
    }
}

pub(crate) fn compare(c: Compare) -> vk::CompareOp {
    vk::CompareOp::from_raw(c as i32)
}
