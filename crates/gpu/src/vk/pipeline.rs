//! Programs and pipelines.

use super::pieces::{How, in_front};
use super::layout::{compare, vk_format};
use super::{Garbage, Gpu, err};
use crate::{Blend, Format, FormatClass, PipelineDesc, Topology};
use ash::vk;
use std::ffi::c_void;
use std::sync::Arc;

pub struct Module {
    gpu: &'static Gpu,
    pub(crate) raw: vk::ShaderModule,
    /// A number of its words: the same in every run.
    number: u64,
}

impl Drop for Module {
    fn drop(&mut self) {
        // SAFETY: pipelines don't need their modules once made.
        unsafe { self.gpu.dev.destroy_shader_module(self.raw, None) };
    }
}

pub struct Pipeline {
    gpu: &'static Gpu,
    pub(crate) raw: vk::Pipeline,
    pub(crate) compute: bool,
    /// What it was joined from: the interface has that live as long.
    parts: Vec<Arc<Part>>,
    key: Option<Vec<u8>>,
}

impl Drop for Pipeline {
    fn drop(&mut self) {
        self.gpu.retire(Garbage::Pipeline(self.raw, std::mem::take(&mut self.parts)));
    }
}

/// A part of pipelines, made before what it is joined with is known (`Caps::parts`).
pub struct Part {
    gpu: &'static Gpu,
    raw: vk::Pipeline,
    key: Option<Vec<u8>>,
}
impl Part {
    /// What its pieces are kept by (`Keeper`): with it it is made again without its program (`Gpu::part_known`). None: they aren't kept.
    pub fn key(&self) -> Option<&[u8]> {
        self.key.as_deref()
    }
    /// For development: what the driver made of it (`GPU_STATISTICS=1`).
    pub fn statistics(&self) -> String {
        self.gpu.statistics(self.raw)
    }
}
impl Pipeline {
    /// As `Part::key`.
    pub fn key(&self) -> Option<&[u8]> {
        self.key.as_deref()
    }
    /// For development: what the driver made of it (`GPU_STATISTICS=1`).
    pub fn statistics(&self) -> String {
        self.gpu.statistics(self.raw)
    }
}

impl Drop for Part {
    fn drop(&mut self) {
        // SAFETY: pipelines joined from it hold it; none is ever recorded itself.
        unsafe { self.gpu.dev.destroy_pipeline(self.raw, None) };
    }
}

type Lib = vk::GraphicsPipelineLibraryFlagsEXT;

fn factor(f: u8) -> vk::BlendFactor {
    use vk::BlendFactor as F;
    match f {
        1 => F::ZERO,
        2 => F::ONE,
        3 => F::SRC_COLOR,
        4 => F::ONE_MINUS_SRC_COLOR,
        5 => F::SRC_ALPHA,
        6 => F::ONE_MINUS_SRC_ALPHA,
        7 => F::DST_ALPHA,
        8 => F::ONE_MINUS_DST_ALPHA,
        9 => F::DST_COLOR,
        10 => F::ONE_MINUS_DST_COLOR,
        11 => F::SRC_ALPHA_SATURATE,
        14 => F::CONSTANT_COLOR,
        15 => F::ONE_MINUS_CONSTANT_COLOR,
        16 => F::SRC1_COLOR,
        17 => F::ONE_MINUS_SRC1_COLOR,
        18 => F::SRC1_ALPHA,
        19 => F::ONE_MINUS_SRC1_ALPHA,
        _ => F::ONE,
    }
}

pub(crate) fn topology(t: Topology) -> vk::PrimitiveTopology {
    match t {
        Topology::Points => vk::PrimitiveTopology::POINT_LIST,
        Topology::Lines => vk::PrimitiveTopology::LINE_LIST,
        Topology::LineStrip => vk::PrimitiveTopology::LINE_STRIP,
        Topology::Triangles => vk::PrimitiveTopology::TRIANGLE_LIST,
        Topology::TriangleStrip => vk::PrimitiveTopology::TRIANGLE_STRIP,
        Topology::TriangleFan => vk::PrimitiveTopology::TRIANGLE_FAN,
    }
}

fn operation(o: u8) -> vk::BlendOp {
    match o {
        2 => vk::BlendOp::SUBTRACT,
        3 => vk::BlendOp::REVERSE_SUBTRACT,
        4 => vk::BlendOp::MIN,
        5 => vk::BlendOp::MAX,
        _ => vk::BlendOp::ADD,
    }
}

fn blend(b: &Blend) -> vk::PipelineColorBlendAttachmentState {
    vk::PipelineColorBlendAttachmentState {
        blend_enable: b.enable as u32,
        src_color_blend_factor: factor(b.color[0]),
        dst_color_blend_factor: factor(b.color[1]),
        color_blend_op: operation(b.color[2]),
        src_alpha_blend_factor: factor(b.alpha[0]),
        dst_alpha_blend_factor: factor(b.alpha[1]),
        alpha_blend_op: operation(b.alpha[2]),
        color_write_mask: vk::ColorComponentFlags::from_raw(b.mask as u32 & 15),
    }
}

impl Gpu {
    pub fn module(&'static self, spirv: &[u32]) -> Result<Module, String> {
        // `GPU_COLD=1`: as on a first start. No cache, the driver's own included, knows these words (the third one says which
        // tool made them, nothing else).
        static COLD: std::sync::OnceLock<Option<u32>> = std::sync::OnceLock::new();
        let cold = COLD.get_or_init(|| std::env::var("GPU_COLD").is_ok_and(|v| v == "1").then(|| std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |d| d.as_secs() as u32)));
        let number = number(spirv.iter().map(|w| *w as u64));
        let mut marked = Vec::new();
        let spirv = match cold {
            Some(n) if spirv.len() > 5 => {
                marked.extend_from_slice(spirv);
                marked[2] = *n;
                &marked[..]
            }
            _ => spirv,
        };
        // SAFETY: the words come from this port's own translators, checked by the validator in development.
        let raw = err("program", unsafe { self.dev.create_shader_module(&vk::ShaderModuleCreateInfo::default().code(spirv), None) })?;
        Ok(Module { gpu: self, raw, number })
    }

    /// Stands for a program that isn't there, where a pipeline is made of kept pieces.
    pub fn no_module(&'static self) -> Module {
        Module { gpu: self, raw: vk::ShaderModule::null(), number: 0 }
    }

    /// `lanes`: how many have to run together (0: whatever the device likes).
    pub fn compute(&'static self, m: &Module, lanes: u32) -> Result<Pipeline, String> {
        self.make_compute(m, lanes, None)
    }
    /// The same from the pieces kept by this key. None: they aren't there (any more).
    pub fn compute_known(&'static self, key: &[u8], lanes: u32) -> Option<Pipeline> {
        self.make_compute(&self.no_module(), lanes, Some(key)).ok()
    }
    fn make_compute(&'static self, m: &Module, lanes: u32, known: Option<&[u8]>) -> Result<Pipeline, String> {
        let mut size = vk::PipelineShaderStageRequiredSubgroupSizeCreateInfo::default().required_subgroup_size(lanes);
        let mut stage = vk::PipelineShaderStageCreateInfo::default().stage(vk::ShaderStageFlags::COMPUTE).module(m.raw).name(c"main");
        if lanes != 0 && self.caps.lanes.0 != self.caps.lanes.1 && (self.caps.lanes.0..=self.caps.lanes.1).contains(&lanes) {
            stage = stage.push_next(&mut size);
        }
        let info = vk::ComputePipelineCreateInfo::default().stage(stage).layout(self.layout).flags(self.capture());
        let ours = number([m.number, 1, lanes as u64]);
        let make = |extra: *mut c_void, how: How| {
            let mut i = info;
            // SAFETY: plain object creation.
            let ask = || unsafe {
                i.p_next = in_front(extra, info.p_next);
                self.dev.create_compute_pipelines(if how == How::Cached { self.cache } else { vk::PipelineCache::null() }, &[i], None).map(|p| p[0]).map_err(|e| e.1)
            };
            self.asked(ours, how, ask).map_err(|e| format!("compute pipeline: {e}"))
        };
        let (raw, key) = self.kept_or_known(&raw const info as *const c_void, info.flags, known, &make)?;
        Ok(Pipeline { gpu: self, raw, compute: true, parts: vec![], key })
    }

    /// `ask` has the driver make the pipeline the port knows by `ours`. One it crashes in is left out, now and from the next start on (`guard`).
    fn asked(&self, ours: u64, how: How, ask: impl FnOnce() -> Result<vk::Pipeline, vk::Result>) -> Result<vk::Pipeline, String> {
        if how == How::Pieces {
            return ask().map_err(|e| e.to_string());
        }
        let _under_way = self.compiling.begin();
        let r = match self.guard.get() {
            Some(g) => g.run(ours, ask),
            None => ask().map_err(crate::guard::Broken::Refused),
        };
        r.map_err(|b| match b {
            crate::guard::Broken::Refused(e) => e.to_string(),
            crate::guard::Broken::Crashed => "the driver crashes in it".into(),
        })
    }
    /// From now on what the driver crashes in is noted in this folder, and left out at the next starts.
    pub fn guard_in(&self, folder: &std::path::Path) {
        let driver: String = format!("{} {}", self.caps.name, self.caps.driver).chars().map(|c| if c.is_ascii_alphanumeric() || c == '.' { c } else { '-' }).collect();
        _ = self.guard.set(crate::guard::Guard::new(Some(folder.join("driver")), &driver));
    }
    /// The program ends as it should: what is being compiled now is no sign of a crash.
    pub fn ended(&self) {
        self.guard.get().into_iter().for_each(|g| g.ended());
    }

    /// `known`: only from the pieces kept by this key.
    fn kept_or_known(&self, info: *const c_void, flags: vk::PipelineCreateFlags, known: Option<&[u8]>, make: &dyn Fn(*mut c_void, How) -> Result<vk::Pipeline, String>) -> Result<(vk::Pipeline, Option<Vec<u8>>), String> {
        match known {
            Some(k) => self.known(k, make).map(|p| (p, Some(k.to_vec()))).ok_or_else(|| "its pieces aren't there".into()),
            None => self.kept(info, flags, make),
        }
    }

    /// For development (GPU_STATISTICS=1): pipelines are made so that the driver can say what it made.
    fn capture(&self) -> vk::PipelineCreateFlags {
        if self.executables.is_some() { vk::PipelineCreateFlags::CAPTURE_STATISTICS_KHR } else { vk::PipelineCreateFlags::empty() }
    }
    /// What the driver says it made of each program of a pipeline (GPU_STATISTICS=1), a line each; else nothing.
    fn statistics(&self, raw: vk::Pipeline) -> String {
        let Some(x) = &self.executables else { return String::new() };
        let mut out = String::new();
        // SAFETY: queries about a pipeline made with the statistics asked for.
        unsafe {
            for (i, e) in x.get_pipeline_executable_properties(&vk::PipelineInfoKHR::default().pipeline(raw)).unwrap_or_default().iter().enumerate() {
                out += &format!("{} ({} lanes):", e.name_as_c_str().map_or("?".into(), |n| n.to_string_lossy()), e.subgroup_size);
                for s in x.get_pipeline_executable_statistics(&vk::PipelineExecutableInfoKHR::default().pipeline(raw).executable_index(i as u32)).unwrap_or_default() {
                    let v = match s.format {
                        vk::PipelineExecutableStatisticFormatKHR::BOOL32 => s.value.b32 as f64,
                        vk::PipelineExecutableStatisticFormatKHR::INT64 => s.value.i64 as f64,
                        vk::PipelineExecutableStatisticFormatKHR::UINT64 => s.value.u64 as f64,
                        _ => s.value.f64,
                    };
                    out += &format!(" {} {v}", s.name_as_c_str().map_or("?".into(), |n| n.to_string_lossy()));
                }
                out += "\n";
            }
        }
        out
    }

    /// A whole pipeline, made in one piece.
    pub fn graphics(&'static self, d: &PipelineDesc) -> Result<Pipeline, String> {
        let (raw, key) = self.make(d, None, None)?;
        Ok(Pipeline { gpu: self, raw, compute: false, parts: vec![], key })
    }
    /// The same from the pieces kept by this key (its programs: `no_module`). None: they aren't there (any more).
    pub fn graphics_known(&'static self, d: &PipelineDesc, key: &[u8]) -> Option<Pipeline> {
        let (raw, key) = self.make(d, None, Some(key)).ok()?;
        Some(Pipeline { gpu: self, raw, compute: false, parts: vec![], key })
    }

    fn part(&'static self, d: &PipelineDesc, which: Lib, known: Option<&[u8]>) -> Result<Part, String> {
        let (raw, key) = self.make(d, Some(which), known)?;
        Ok(Part { gpu: self, raw, key })
    }
    /// The topology, made ready for pipelines to be joined from parts (programs fetch their vertices themselves).
    pub fn part_input(&'static self, d: &PipelineDesc) -> Result<Part, String> {
        self.part(d, Lib::VERTEX_INPUT_INTERFACE, None)
    }
    /// The programs before the rasterizer, with the size of patches, wireframe and the clamping of depth.
    pub fn part_front(&'static self, d: &PipelineDesc) -> Result<Part, String> {
        self.part(d, Lib::PRE_RASTERIZATION_SHADERS, None)
    }
    /// The pixel program (or that there is none).
    pub fn part_pixel(&'static self, d: &PipelineDesc) -> Result<Part, String> {
        self.part(d, Lib::FRAGMENT_SHADER, None)
    }
    /// The part of the vertex program, or of the pixel program where the description has one, from the pieces kept by this key (its program:
    /// `no_module`). None: they aren't there (any more).
    pub fn part_known(&'static self, d: &PipelineDesc, key: &[u8]) -> Option<Part> {
        self.part(d, if d.pixel.is_some() { Lib::FRAGMENT_SHADER } else { Lib::PRE_RASTERIZATION_SHADERS }, Some(key)).ok()
    }
    /// The targets' formats, samples and blending.
    pub fn part_output(&'static self, d: &PipelineDesc) -> Result<Part, String> {
        self.part(d, Lib::FRAGMENT_OUTPUT_INTERFACE, None)
    }
    /// One pipeline of the four kinds of part, there at once. (Not kept in the cache for the next run: joining again costs
    /// microseconds, and with every pipeline joined the cache grew to gigabytes.)
    pub fn join(&'static self, parts: [Arc<Part>; 4]) -> Result<Pipeline, String> {
        let raw = parts.each_ref().map(|p| p.raw);
        let mut l = vk::PipelineLibraryCreateInfoKHR::default().libraries(&raw);
        let info = [vk::GraphicsPipelineCreateInfo::default().layout(self.layout).flags(self.capture()).push_next(&mut l)];
        // (Nothing is compiled here, but a driver can crash in it all the same: NVIDIA's 621.40 did on 2026-12-26 under Vulkan's deep check, a test run.)
        // SAFETY: plain object creation.
        let made = crate::guard::call(|| {
            crate::guard::may_break();
            unsafe { self.dev.create_graphics_pipelines(vk::PipelineCache::null(), &info, None) }
        });
        let p = made.ok_or("joined pipeline: the driver crashes in it")?.map_err(|e| format!("joined pipeline: {}", e.1))?;
        Ok(Pipeline { gpu: self, raw: p[0], compute: false, parts: parts.into(), key: None })
    }

    /// `part`: which part alone, None for a whole pipeline. What doesn't belong to a part is ignored by the interface's rules.
    /// `known`: only from the pieces kept by this key. With the key it is kept by.
    fn make(&self, d: &PipelineDesc, part: Option<Lib>, known: Option<&[u8]>) -> Result<(vk::Pipeline, Option<Vec<u8>>), String> {
        let has = |l: Lib| part.is_none_or(|p| p == l);
        // (The programs' specialization constants, where values are given: one word each, numbered from 0.)
        let entries = |n: usize| (0..n as u32).map(|i| vk::SpecializationMapEntry { constant_id: i, offset: 4 * i, size: 4 }).collect::<Vec<_>>();
        let bytes = |w: &[u32]| unsafe { std::slice::from_raw_parts(w.as_ptr() as *const u8, w.len() * 4) };
        let (ve, pe) = (entries(d.vertex_constants.len()), entries(d.pixel_constants.len()));
        let (vs, ps) = (vk::SpecializationInfo::default().map_entries(&ve).data(bytes(d.vertex_constants)), vk::SpecializationInfo::default().map_entries(&pe).data(bytes(d.pixel_constants)));
        let mut stages = Vec::new();
        for (m, s, of, c) in [
            (d.vertex, vk::ShaderStageFlags::VERTEX, Lib::PRE_RASTERIZATION_SHADERS, &vs),
            (d.pixel, vk::ShaderStageFlags::FRAGMENT, Lib::FRAGMENT_SHADER, &ps),
        ] {
            if let (Some(m), true) = (m, has(of)) {
                let mut x = vk::PipelineShaderStageCreateInfo::default().stage(s).module(m.raw).name(c"main");
                if c.map_entry_count != 0 {
                    x = x.specialization_info(c);
                }
                stages.push(x);
            }
        }
        let vi = vk::PipelineVertexInputStateCreateInfo::default();
        let ia = vk::PipelineInputAssemblyStateCreateInfo::default().topology(topology(d.topology));
        let vp = vk::PipelineViewportStateCreateInfo::default();
        let rs = vk::PipelineRasterizationStateCreateInfo::default()
            .polygon_mode(if d.wireframe && self.caps.wide_fill { vk::PolygonMode::LINE } else { vk::PolygonMode::FILL })
            .depth_clamp_enable(d.clamp_depth)
            .rasterizer_discard_enable(d.undrawn)
            .line_width(1.0);
        let ms = vk::PipelineMultisampleStateCreateInfo::default().rasterization_samples(vk::SampleCountFlags::from_raw(d.samples.max(1) as u32)).alpha_to_coverage_enable(d.alpha_to_coverage);
        let ds = vk::PipelineDepthStencilStateCreateInfo::default().max_depth_bounds(1.0);
        let n = d.colors.iter().rposition(|f| *f != Format::NONE).map_or(0, |i| i + 1);
        let formats: Vec<_> = d.colors[..n].iter().map(|&f| vk_format(f)).collect();
        let blends: Vec<_> = (0..n).map(|i| if d.colors[i] == Format::NONE { Default::default() } else { blend(&d.blend[i]) }).collect();
        let cb = vk::PipelineColorBlendStateCreateInfo::default().attachments(&blends);
        use vk::DynamicState as D;
        let mut dynamic = vec![
            D::VIEWPORT_WITH_COUNT,
            D::SCISSOR_WITH_COUNT,
            D::CULL_MODE,
            D::FRONT_FACE,
            D::PRIMITIVE_TOPOLOGY,
            D::DEPTH_TEST_ENABLE,
            D::DEPTH_WRITE_ENABLE,
            D::DEPTH_COMPARE_OP,
            D::STENCIL_TEST_ENABLE,
            D::STENCIL_OP,
            D::STENCIL_COMPARE_MASK,
            D::STENCIL_WRITE_MASK,
            D::STENCIL_REFERENCE,
            D::DEPTH_BIAS_ENABLE,
            D::DEPTH_BIAS,
            D::BLEND_CONSTANTS,
        ];
        // (These only where the device has them.)
        if self.caps.dynamic_clamp {
            dynamic.push(D::DEPTH_CLAMP_ENABLE_EXT);
        }
        if self.caps.depth_bounds {
            dynamic.extend([D::DEPTH_BOUNDS_TEST_ENABLE, D::DEPTH_BOUNDS]);
        }
        if self.caps.loops_told {
            dynamic.push(D::ATTACHMENT_FEEDBACK_LOOP_ENABLE_EXT);
        }
        let dy = vk::PipelineDynamicStateCreateInfo::default().dynamic_states(&dynamic);
        let depth = vk_format(d.depth);
        let stencil = if d.depth.class() == FormatClass::DepthStencil { depth } else { vk::Format::UNDEFINED };
        let mut ri = vk::PipelineRenderingCreateInfo::default().color_attachment_formats(&formats).depth_attachment_format(depth).stencil_attachment_format(stencil);
        let mut lib = vk::GraphicsPipelineLibraryCreateInfoEXT::default().flags(part.unwrap_or_default());
        let mut info = vk::GraphicsPipelineCreateInfo::default()
            .stages(&stages)
            .vertex_input_state(&vi)
            .input_assembly_state(&ia)
            .viewport_state(&vp)
            .rasterization_state(&rs)
            .multisample_state(&ms)
            .depth_stencil_state(&ds)
            .color_blend_state(&cb)
            .dynamic_state(&dy)
            .layout(self.layout)
            .push_next(&mut ri);
        // (Each triangle's word takes the place of the pipeline's own; of that and the pass's image the smaller block counts.)
        let mut rate = vk::PipelineFragmentShadingRateStateCreateInfoKHR::default().fragment_size(vk::Extent2D { width: 1, height: 1 }).combiner_ops([vk::FragmentShadingRateCombinerOpKHR::REPLACE, vk::FragmentShadingRateCombinerOpKHR::MIN]);
        let coarse = d.coarse && self.caps.coarse > 0;
        if coarse {
            info = info.push_next(&mut rate);
        }
        let flags = self.capture() | self.looped() | if coarse { vk::PipelineCreateFlags::RENDERING_FRAGMENT_SHADING_RATE_ATTACHMENT_KHR } else { vk::PipelineCreateFlags::empty() };
        info = info.flags(flags);
        if part.is_some() {
            // (Joined without link-time optimization only: nothing more is kept for it.)
            info = info.flags(vk::PipelineCreateFlags::LIBRARY_KHR | flags).push_next(&mut lib);
        }
        let ours = of_a_pipeline(d, part);
        let make = |extra: *mut c_void, how: How| {
            let mut i = info;
            // SAFETY: plain object creation.
            let ask = || unsafe {
                i.p_next = in_front(extra, info.p_next);
                self.dev.create_graphics_pipelines(if how == How::Cached { self.cache } else { vk::PipelineCache::null() }, &[i], None).map(|p| p[0]).map_err(|e| e.1)
            };
            self.asked(ours, how, ask).map_err(|e| format!("{}: {e}", if part.is_some() { "part of a pipeline" } else { "pipeline" }))
        };
        // (Parts without a program take no time, and there is nothing in them worth keeping, nor for a compiler to stumble over.)
        if stages.is_empty() { make(std::ptr::null_mut(), How::Pieces).map(|p| (p, None)) } else { self.kept_or_known(&raw const info as *const c_void, info.flags, known, &make) }
    }

    /// That a pipeline's draws may read what they draw to, where they can't be told one by one.
    pub(crate) fn looped(&self) -> vk::PipelineCreateFlags {
        if self.caps.loops && !self.caps.loops_told {
            vk::PipelineCreateFlags::COLOR_ATTACHMENT_FEEDBACK_LOOP_EXT | vk::PipelineCreateFlags::DEPTH_STENCIL_ATTACHMENT_FEEDBACK_LOOP_EXT
        } else {
            vk::PipelineCreateFlags::empty()
        }
    }
}

/// One number for many, the same in every run.
fn number(l: impl IntoIterator<Item = u64>) -> u64 {
    l.into_iter().fold(0xcbf2_9ce4_8422_2325, |h, w| (h ^ w).wrapping_mul(0x100_0000_01b3))
}
/// Of a pipeline, or a part of one: its programs and all of its state that part has to do with.
fn of_a_pipeline(d: &PipelineDesc, part: Option<Lib>) -> u64 {
    let has = |l: Lib| part.is_none_or(|p| p == l);
    let mut w = vec![2, part.map_or(0, |p| p.as_raw() as u64), d.samples as u64, d.alpha_to_coverage as u64];
    if d.coarse {
        w.push(1);
    }
    if has(Lib::PRE_RASTERIZATION_SHADERS) {
        w.extend([d.vertex.map_or(0, |m| m.number), d.wireframe as u64 | (d.clamp_depth as u64) << 1 | (d.undrawn as u64) << 2, topology(d.topology).as_raw() as u64]);
        w.extend(d.vertex_constants.iter().map(|x| *x as u64));
    }
    if has(Lib::FRAGMENT_SHADER) {
        w.push(d.pixel.map_or(0, |m| m.number));
        w.extend(d.pixel_constants.iter().map(|x| *x as u64));
    }
    if part.is_none() {
        w.push(d.depth.0 as u64);
        w.extend(d.colors.iter().map(|f| f.0 as u64));
        w.extend(format!("{:?}", d.blend).bytes().map(|b| b as u64));
    }
    number(w)
}

pub(crate) fn stencil_op(o: u8) -> vk::StencilOp {
    use vk::StencilOp as S;
    // Direct3D 11's order, less one.
    [S::KEEP, S::ZERO, S::REPLACE, S::INCREMENT_AND_CLAMP, S::DECREMENT_AND_CLAMP, S::INVERT, S::INCREMENT_AND_WRAP, S::DECREMENT_AND_WRAP][o as usize & 7]
}

pub(crate) fn compare_index(i: u8) -> vk::CompareOp {
    compare(crate::Compare::from_index(i as u32))
}
