use std::{fs::File, io::BufWriter, path::Path, sync::Arc};

use anyhow::{Context, Result};
use wgpu::*;
use winit::window::Window;

use crate::Frame;

pub struct Renderer {
    device: Device,
    queue: Queue,
    pipeline: RenderPipeline,
    uniform: Buffer,
    bindings: BindGroup,
    surface: Option<Surface<'static>>,
    format: TextureFormat,
}

impl Renderer {
    pub fn new(window: Option<Arc<Window>>, program: &str) -> Result<Self> {
        let instance = Instance::default();
        let surface = window
            .map(|window| instance.create_surface(window))
            .transpose()?;
        let adapter = pollster::block_on(instance.request_adapter(&RequestAdapterOptions {
            compatible_surface: surface.as_ref(),
            power_preference: PowerPreference::HighPerformance,
            ..Default::default()
        }))?;
        eprintln!("AV adapter: {}", adapter.get_info().name);
        let (device, queue) =
            pollster::block_on(adapter.request_device(&DeviceDescriptor::default()))?;
        let format = match &surface {
            Some(s) => s
                .get_capabilities(&adapter)
                .formats
                .into_iter()
                .find(TextureFormat::is_srgb)
                .context("display needs an sRGB surface")?,
            None => TextureFormat::Rgba8UnormSrgb,
        };
        let uniform = device.create_buffer(&BufferDescriptor {
            label: Some("musical score"),
            size: std::mem::size_of::<Frame>() as u64,
            usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let layout = device.create_bind_group_layout(&BindGroupLayoutDescriptor {
            label: None,
            entries: &[BindGroupLayoutEntry {
                binding: 0,
                visibility: ShaderStages::FRAGMENT,
                ty: BindingType::Buffer {
                    ty: BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: uniform.size().try_into().ok(),
                },
                count: None,
            }],
        });
        let bindings = device.create_bind_group(&BindGroupDescriptor {
            label: None,
            layout: &layout,
            entries: &[BindGroupEntry {
                binding: 0,
                resource: uniform.as_entire_binding(),
            }],
        });
        let pipeline_layout = device.create_pipeline_layout(&PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let scope = device.push_error_scope(ErrorFilter::Validation);
        let source = format!("{}\n{}", include_str!("stage.wgsl"), program);
        let shader = device.create_shader_module(ShaderModuleDescriptor {
            label: Some("AV world"),
            source: ShaderSource::Wgsl(source.into()),
        });
        let pipeline = device.create_render_pipeline(&RenderPipelineDescriptor {
            label: None,
            layout: Some(&pipeline_layout),
            vertex: VertexState {
                module: &shader,
                entry_point: Some("vertex"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(FragmentState {
                module: &shader,
                entry_point: Some("fragment"),
                targets: &[Some(format.into())],
                compilation_options: Default::default(),
            }),
            primitive: Default::default(),
            multisample: Default::default(),
            depth_stencil: None,
            multiview_mask: None,
            cache: None,
        });
        if let Some(error) = pollster::block_on(scope.pop()) {
            anyhow::bail!("{error}");
        }
        Ok(Self {
            device,
            queue,
            pipeline,
            uniform,
            bindings,
            surface,
            format,
        })
    }

    pub fn resize(&self, width: u32, height: u32) {
        if width == 0 || height == 0 {
            return;
        }
        if let Some(surface) = &self.surface {
            surface.configure(
                &self.device,
                &SurfaceConfiguration {
                    usage: TextureUsages::RENDER_ATTACHMENT,
                    format: self.format,
                    color_space: SurfaceColorSpace::Auto,
                    width,
                    height,
                    present_mode: PresentMode::AutoVsync,
                    desired_maximum_frame_latency: 2,
                    alpha_mode: CompositeAlphaMode::Auto,
                    view_formats: vec![],
                },
            );
        }
    }

    fn draw(&self, texture: &Texture, frame: &Frame) -> CommandEncoder {
        self.queue
            .write_buffer(&self.uniform, 0, bytemuck::cast_slice(frame));
        let mut encoder = self.device.create_command_encoder(&Default::default());
        {
            let view = texture.create_view(&Default::default());
            let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
                color_attachments: &[Some(RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    depth_slice: None,
                    ops: Operations {
                        load: LoadOp::Clear(Color::BLACK),
                        store: StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &self.bindings, &[]);
            pass.draw(0..3, 0..1);
        }
        encoder
    }

    pub fn present(&self, frame: &Frame) -> Result<bool> {
        let surface = self.surface.as_ref().context("projector closed")?;
        let target = match surface.get_current_texture() {
            CurrentSurfaceTexture::Success(t) | CurrentSurfaceTexture::Suboptimal(t) => t,
            CurrentSurfaceTexture::Timeout | CurrentSurfaceTexture::Occluded => return Ok(false),
            CurrentSurfaceTexture::Validation => {
                anyhow::bail!("failed to acquire projector surface")
            }
            _ => {
                self.resize(frame[0][0] as u32, frame[0][1] as u32);
                return Ok(false);
            }
        };
        self.queue
            .submit([self.draw(&target.texture, frame).finish()]);
        self.queue.present(target);
        Ok(true)
    }

    pub fn save(&self, frame: &Frame, path: &Path) -> Result<()> {
        let [width, height, ..] = frame[0].map(|v| v as u32);
        let size = Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        };
        let texture = self.device.create_texture(&TextureDescriptor {
            label: None,
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format: self.format,
            usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let stride = (4 * width).next_multiple_of(COPY_BYTES_PER_ROW_ALIGNMENT);
        let buffer = self.device.create_buffer(&BufferDescriptor {
            label: None,
            size: u64::from(stride) * u64::from(height),
            usage: BufferUsages::COPY_DST | BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = self.draw(&texture, frame);
        encoder.copy_texture_to_buffer(
            texture.as_image_copy(),
            TexelCopyBufferInfo {
                buffer: &buffer,
                layout: TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(stride),
                    rows_per_image: None,
                },
            },
            size,
        );
        self.queue.submit([encoder.finish()]);
        let (tx, rx) = std::sync::mpsc::channel();
        buffer.slice(..).map_async(MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        self.device.poll(PollType::wait_indefinitely())?;
        rx.recv()??;
        let data = buffer.slice(..).get_mapped_range()?;
        let mut enc = png::Encoder::new(BufWriter::new(File::create_new(path)?), width, height);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        enc.set_compression(png::Compression::Fast);
        let mut writer = enc.write_header()?;
        if stride == 4 * width {
            writer.write_image_data(&data)?;
        } else {
            let rows: Vec<u8> = data
                .chunks(stride as usize)
                .flat_map(|row| row[..width as usize * 4].iter().copied())
                .collect();
            writer.write_image_data(&rows)?;
        }
        writer.finish()?;
        Ok(())
    }
}
