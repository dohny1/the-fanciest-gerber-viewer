//! Draws layers as triangles on the graphics card.

use eframe::egui::{self, Color32, Rect};
use eframe::egui_wgpu::{self, CallbackResources, ScreenDescriptor, wgpu};
use fab_diff::Transform;
use fab_geom::{Shapes, triangulate};
use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

/// Must match `NativeOptions::multisampling`.
pub const SAMPLES: u16 = 4;

/// Triangles of one layer. Uploaded on first use, freed with the last reference.
pub struct Mesh {
    /// Nanometres; vertices are relative to it, because the card only has 32-bit floats.
    origin: [f64; 2],
    /// Millimetres.
    verts: Vec<[f32; 2]>,
    index: Vec<u32>,
    buffers: OnceLock<Option<(wgpu::Buffer, wgpu::Buffer)>>,
}

impl Mesh {
    pub fn new(shapes: &Shapes) -> Arc<Mesh> {
        let (pts, index) = triangulate(shapes);
        let mut b = fab_geom::BBox::EMPTY;
        pts.iter().for_each(|q| b.add(*q));
        let origin = if b.is_empty() {
            [0.0; 2]
        } else {
            [0, 1].map(|i| (b.min[i] as f64 + b.max[i] as f64) / 2.0)
        };
        let verts = pts
            .iter()
            .map(|q| [(q.x as f64 - origin[0]) / 1e6, (q.y as f64 - origin[1]) / 1e6])
            .map(|q| [q[0] as f32, q[1] as f32])
            .collect();
        Arc::new(Mesh { origin, verts, index, buffers: OnceLock::new() })
    }

    fn upload(&self, device: &wgpu::Device, queue: &wgpu::Queue) {
        self.buffers.get_or_init(|| {
            if self.index.is_empty() {
                return None;
            }
            let make = |bytes: Vec<u8>, usage| {
                let b = device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("layer"),
                    size: bytes.len() as u64,
                    usage: usage | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
                queue.write_buffer(&b, 0, &bytes);
                b
            };
            let most = device.limits().max_buffer_size;
            if self.verts.len() as u64 * 8 > most || self.index.len() as u64 * 4 > most {
                return None;
            }
            let v = self.verts.iter().flatten().flat_map(|f| f.to_le_bytes()).collect();
            let i = self.index.iter().flat_map(|i| i.to_le_bytes()).collect();
            Some((make(v, wgpu::BufferUsages::VERTEX), make(i, wgpu::BufferUsages::INDEX)))
        });
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Fill {
    Solid,
    /// Stripes falling to the right.
    Removed,
    /// Stripes rising to the right.
    Added,
}

pub struct Draw {
    pub mesh: Arc<Mesh>,
    pub color: Color32,
    pub fill: Fill,
    pub place: Transform,
    /// Part of the screen to draw in.
    pub clip: Rect,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    /// Middle of the view in nanometres.
    pub centre: [f64; 2],
    /// Points per millimetre.
    pub zoom: f64,
    /// Seen from below.
    pub flip: bool,
}

pub struct Scene {
    pub rect: Rect,
    pub camera: Camera,
    pub draws: Vec<Draw>,
    /// Distinguishes several scenes in one frame.
    pub slot: u32,
}

const STRIDE: usize = 256;

struct Pipeline {
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    slots: HashMap<u32, (wgpu::Buffer, wgpu::BindGroup, usize)>,
}

const SHADER: &str = "
struct U { m: vec4<f32>, t: vec2<f32>, fill: f32, scale: f32, color: vec4<f32> };
@group(0) @binding(0) var<uniform> u: U;
@vertex fn vs(@location(0) q: vec2<f32>) -> @builtin(position) vec4<f32> {
    return vec4<f32>(u.m.x * q.x + u.m.y * q.y + u.t.x, u.m.z * q.x + u.m.w * q.y + u.t.y, 0.0, 1.0);
}
@fragment fn fs(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
    var a = 1.0;
    if (u.fill > 0.5) {
        let along = at.x + select(at.y, -at.y, u.fill < 1.5);
        let period = 7.0 * u.scale;
        let phase = along - floor(along / period) * period;
        a = select(0.45, 1.0, phase < period * 0.5);
    }
    return u.color * a;
}";

/// Creates the pipeline; call once at start.
pub fn install(state: &egui_wgpu::RenderState) {
    let d = &state.device;
    let module = d.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("layers"),
        source: wgpu::ShaderSource::Wgsl(SHADER.into()),
    });
    let layout = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("layers"),
        entries: &[wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: true,
                min_binding_size: None,
            },
            count: None,
        }],
    });
    let pipeline_layout = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("layers"),
        bind_group_layouts: &[Some(&layout)],
        immediate_size: 0,
    });
    let pipeline = d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("layers"),
        layout: Some(&pipeline_layout),
        vertex: wgpu::VertexState {
            module: &module,
            entry_point: Some("vs"),
            buffers: &[Some(wgpu::VertexBufferLayout {
                array_stride: 8,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &wgpu::vertex_attr_array![0 => Float32x2],
            })],
            compilation_options: Default::default(),
        },
        primitive: Default::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState { count: SAMPLES as u32, ..Default::default() },
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some("fs"),
            targets: &[Some(wgpu::ColorTargetState {
                format: state.target_format,
                blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: Default::default(),
        }),
        multiview_mask: None,
        cache: None,
    });
    let p = Pipeline { pipeline, layout, slots: HashMap::new() };
    state.renderer.write().callback_resources.insert(p);
}

impl Scene {
    fn uniform(&self, d: &Draw, pixels_per_point: f32) -> [f32; 12] {
        let c = &self.camera;
        // Turn and mirror as a matrix, then the camera on top.
        let (sin, cos) = [(0.0, 1.0), (1.0, 0.0), (0.0, -1.0), (-1.0, 0.0)][d.place.turns as usize % 4];
        let m = if d.place.mirror { -1.0 } else { 1.0 };
        let l = [cos * m, -sin, sin * m, cos];
        let sx = 2.0 * c.zoom / self.rect.width() as f64 * if c.flip { -1.0 } else { 1.0 };
        let sy = 2.0 * c.zoom / self.rect.height() as f64;
        let o = d.mesh.origin;
        let at = |a: f64, b: f64, i: usize| {
            (a * o[0] + b * o[1] + d.place.shift[i] as f64 - c.centre[i]) / 1e6
        };
        let q = d.color.to_array().map(|v| v as f32 / 255.0);
        [
            (sx * l[0]) as f32,
            (sx * l[1]) as f32,
            (sy * l[2]) as f32,
            (sy * l[3]) as f32,
            (sx * at(l[0], l[1], 0)) as f32,
            (sy * at(l[2], l[3], 1)) as f32,
            match d.fill {
                Fill::Solid => 0.0,
                Fill::Removed => 1.0,
                Fill::Added => 2.0,
            },
            pixels_per_point,
            q[0],
            q[1],
            q[2],
            q[3],
        ]
    }

    pub fn show(self, painter: &egui::Painter) {
        if self.rect.width() >= 1.0 && self.rect.height() >= 1.0 && !self.draws.is_empty() {
            painter.add(egui_wgpu::Callback::new_paint_callback(self.rect, self));
        }
    }
}

impl egui_wgpu::CallbackTrait for Scene {
    fn prepare(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        screen: &ScreenDescriptor,
        _: &mut wgpu::CommandEncoder,
        resources: &mut CallbackResources,
    ) -> Vec<wgpu::CommandBuffer> {
        let Some(p) = resources.get_mut::<Pipeline>() else { return Vec::new() };
        let need = self.draws.len();
        if p.slots.get(&self.slot).is_none_or(|s| s.2 < need) {
            let room = need.next_power_of_two().max(32);
            let buffer = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("layer settings"),
                size: (room * STRIDE) as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("layer settings"),
                layout: &p.layout,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                        buffer: &buffer,
                        offset: 0,
                        size: std::num::NonZeroU64::new(48),
                    }),
                }],
            });
            p.slots.insert(self.slot, (buffer, group, room));
        }
        let mut bytes = vec![0u8; need * STRIDE];
        for (d, out) in self.draws.iter().zip(bytes.chunks_mut(STRIDE)) {
            d.mesh.upload(device, queue);
            for (v, out) in self.uniform(d, screen.pixels_per_point).iter().zip(out.chunks_mut(4)) {
                out.copy_from_slice(&v.to_le_bytes());
            }
        }
        queue.write_buffer(&p.slots[&self.slot].0, 0, &bytes);
        Vec::new()
    }

    fn paint(
        &self,
        info: egui::PaintCallbackInfo,
        pass: &mut wgpu::RenderPass<'static>,
        resources: &CallbackResources,
    ) {
        let Some(p) = resources.get::<Pipeline>() else { return };
        let Some((_, group, _)) = p.slots.get(&self.slot) else { return };
        pass.set_pipeline(&p.pipeline);
        let k = info.pixels_per_point;
        for (i, d) in self.draws.iter().enumerate() {
            let Some(Some((v, ix))) = d.mesh.buffers.get() else { continue };
            let r = d.clip.intersect(info.clip_rect).intersect(self.rect);
            let px = |v: f32, max: u32| (v * k).round().clamp(0.0, max as f32) as u32;
            let [w, h] = info.screen_size_px;
            let (x0, x1) = (px(r.left(), w), px(r.right(), w));
            let (y0, y1) = (px(r.top(), h), px(r.bottom(), h));
            if x1 <= x0 || y1 <= y0 {
                continue;
            }
            pass.set_scissor_rect(x0, y0, x1 - x0, y1 - y0);
            pass.set_bind_group(0, group, &[(i * STRIDE) as u32]);
            pass.set_vertex_buffer(0, v.slice(..));
            pass.set_index_buffer(ix.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..d.mesh.index.len() as u32, 0, 0..1);
        }
    }
}
