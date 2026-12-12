use std::{fs::File, io::Write, path::Path, sync::Arc};

use anyhow::{Context, Result};
use wgpu::*;
use winit::window::Window;

use crate::{Frame, lettering::Lettering};

pub struct Renderer {
    device: Device,
    queue: Queue,
    pipeline: RenderPipeline,
    uniform: Buffer,
    bindings: BindGroup,
    lettering: Lettering,
    surfaces: Option<RenderPipeline>,
    strands: Option<RenderPipeline>,
    exposure: Option<(Texture, BindGroup, Option<TextureView>)>,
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
            entries: &[
                BindGroupLayoutEntry {
                    binding: 0,
                    visibility: ShaderStages::VERTEX_FRAGMENT,
                    ty: BindingType::Buffer {
                        ty: BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: uniform.size().try_into().ok(),
                    },
                    count: None,
                },
                BindGroupLayoutEntry {
                    binding: 1,
                    visibility: ShaderStages::VERTEX_FRAGMENT,
                    ty: BindingType::Texture {
                        sample_type: TextureSampleType::Float { filterable: true },
                        view_dimension: TextureViewDimension::D2Array,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });
        let lettering = Lettering::new(&device);
        let bindings = device.create_bind_group(&BindGroupDescriptor {
            label: None,
            layout: &layout,
            entries: &[
                BindGroupEntry {
                    binding: 0,
                    resource: uniform.as_entire_binding(),
                },
                BindGroupEntry {
                    binding: 1,
                    resource: BindingResource::TextureView(
                        &lettering
                            .texture
                            .create_view(&TextureViewDescriptor::default()),
                    ),
                },
            ],
        });
        let source = format!("{}\n{}", include_str!("stage.wgsl"), program);
        let module = naga::front::wgsl::parse_str(&source)
            .map_err(|error| anyhow::anyhow!(error.emit_to_string(&source)))?;
        let draws_strands = module.entry_points.iter().any(|ep| ep.name == "strand");
        let draws_surfaces = module.entry_points.iter().any(|ep| ep.name == "skin");
        let light_layout = (draws_strands || draws_surfaces).then(|| {
            device.create_bind_group_layout(&BindGroupLayoutDescriptor {
                label: None,
                entries: &[
                    BindGroupLayoutEntry {
                        binding: 0,
                        visibility: ShaderStages::FRAGMENT,
                        ty: BindingType::Texture {
                            sample_type: TextureSampleType::Float { filterable: true },
                            view_dimension: if draws_surfaces {
                                TextureViewDimension::D2Array
                            } else {
                                TextureViewDimension::D2
                            },
                            multisampled: false,
                        },
                        count: None,
                    },
                    BindGroupLayoutEntry {
                        binding: 1,
                        visibility: ShaderStages::FRAGMENT,
                        ty: BindingType::Sampler(SamplerBindingType::Filtering),
                        count: None,
                    },
                ],
            })
        });
        let scope = device.push_error_scope(ErrorFilter::Validation);
        let shader = device.create_shader_module(ShaderModuleDescriptor {
            label: Some("AV world"),
            source: ShaderSource::Wgsl(source.into()),
        });
        let build = |vs, fs, topology, target| {
            let mut groups = vec![Some(&layout)];
            if vs == "vertex"
                && let Some(light) = &light_layout
            {
                groups.push(Some(light));
            }
            let pipeline_layout = device.create_pipeline_layout(&PipelineLayoutDescriptor {
                label: None,
                bind_group_layouts: &groups,
                immediate_size: 0,
            });
            device.create_render_pipeline(&RenderPipelineDescriptor {
                label: None,
                layout: Some(&pipeline_layout),
                vertex: VertexState {
                    module: &shader,
                    entry_point: Some(vs),
                    buffers: &[],
                    compilation_options: Default::default(),
                },
                fragment: Some(FragmentState {
                    module: &shader,
                    entry_point: Some(fs),
                    targets: &[Some(target)],
                    compilation_options: Default::default(),
                }),
                primitive: PrimitiveState {
                    topology,
                    ..Default::default()
                },
                multisample: Default::default(),
                depth_stencil: (draws_surfaces && vs != "vertex").then_some(DepthStencilState {
                    format: TextureFormat::Depth32Float,
                    depth_write_enabled: Some(vs == "skin"),
                    depth_compare: Some(CompareFunction::LessEqual),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let pipeline = build(
            "vertex",
            "fragment",
            PrimitiveTopology::TriangleList,
            format.into(),
        );
        let surfaces = draws_surfaces.then(|| {
            build(
                "skin",
                "shade",
                PrimitiveTopology::TriangleStrip,
                TextureFormat::Rgba16Float.into(),
            )
        });
        let strands = draws_strands.then(|| {
            let additive = BlendComponent {
                src_factor: BlendFactor::One,
                dst_factor: BlendFactor::One,
                operation: BlendOperation::Add,
            };
            build(
                "strand",
                "light",
                PrimitiveTopology::LineStrip,
                ColorTargetState {
                    format: TextureFormat::Rgba16Float,
                    blend: Some(BlendState {
                        color: additive,
                        alpha: additive,
                    }),
                    write_mask: ColorWrites::ALL,
                },
            )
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
            lettering,
            surfaces,
            strands,
            exposure: None,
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

    fn expose(&self, size: Extent3d) -> (Texture, BindGroup, Option<TextureView>) {
        let texture = self.device.create_texture(&TextureDescriptor {
            label: Some("filament radiance"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format: TextureFormat::Rgba16Float,
            usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let sampler = self.device.create_sampler(&SamplerDescriptor {
            mag_filter: FilterMode::Linear,
            min_filter: FilterMode::Linear,
            ..Default::default()
        });
        let group = self.device.create_bind_group(&BindGroupDescriptor {
            label: None,
            layout: &self.pipeline.get_bind_group_layout(1),
            entries: &[
                BindGroupEntry {
                    binding: 0,
                    resource: BindingResource::TextureView(
                        &texture.create_view(&Default::default()),
                    ),
                },
                BindGroupEntry {
                    binding: 1,
                    resource: BindingResource::Sampler(&sampler),
                },
            ],
        });
        let depth = self.surfaces.as_ref().map(|_| {
            self.device
                .create_texture(&TextureDescriptor {
                    label: Some("stage depth"),
                    size: Extent3d {
                        depth_or_array_layers: 1,
                        ..size
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: TextureDimension::D2,
                    format: TextureFormat::Depth32Float,
                    usage: TextureUsages::RENDER_ATTACHMENT,
                    view_formats: &[],
                })
                .create_view(&Default::default())
        });
        (texture, group, depth)
    }

    fn draw(&mut self, texture: &Texture, frame: &Frame) -> CommandEncoder {
        self.lettering.set(&self.queue, frame);
        self.queue
            .write_buffer(&self.uniform, 0, bytemuck::cast_slice(frame));
        let mut encoder = self.device.create_command_encoder(&Default::default());
        if self.strands.is_some() || self.surfaces.is_some() {
            let mut size = texture.size();
            if self.surfaces.is_some() {
                size.depth_or_array_layers = 2;
            }
            if self
                .exposure
                .as_ref()
                .is_none_or(|(t, ..)| t.size() != size)
            {
                self.exposure = Some(self.expose(size));
            }
            let (film, _, depth) = self.exposure.as_ref().unwrap();
            for deck in 0..size.depth_or_array_layers {
                let view = film.create_view(&TextureViewDescriptor {
                    dimension: Some(TextureViewDimension::D2),
                    base_array_layer: deck,
                    array_layer_count: Some(1),
                    ..Default::default()
                });
                let mut pass = begin(&mut encoder, &view, depth.as_ref());
                if self.surfaces.is_some() && frame[8 + 8 * deck as usize][0] <= 0. {
                    continue;
                }
                pass.set_bind_group(0, &self.bindings, &[]);
                if let Some(pipeline) = &self.surfaces {
                    pass.set_pipeline(pipeline);
                    pass.draw(0..130, deck * 2048..(deck + 1) * 2048);
                }
                if let Some(pipeline) = &self.strands {
                    pass.set_pipeline(pipeline);
                    pass.draw(0..513, deck * 1536..(deck + 1) * 1536);
                }
            }
        }
        let view = texture.create_view(&Default::default());
        let mut pass = begin(&mut encoder, &view, None);
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.bindings, &[]);
        if let Some((_, group, _)) = &self.exposure {
            pass.set_bind_group(1, group, &[]);
        }
        pass.draw(0..3, 0..1);
        drop(pass);
        encoder
    }

    pub fn present(&mut self, frame: &Frame) -> Result<bool> {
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
        let encoder = self.draw(&target.texture, frame);
        self.queue.submit([encoder.finish()]);
        self.queue.present(target);
        Ok(true)
    }

    pub fn save(&mut self, frame: &Frame, path: &Path) -> Result<()> {
        let data = self.png(frame)?;
        File::create_new(path)?.write_all(&data)?;
        Ok(())
    }

    pub fn png(&mut self, frame: &Frame) -> Result<Vec<u8>> {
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
        let mut bytes = Vec::new();
        let mut enc = png::Encoder::new(&mut bytes, width, height);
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
        Ok(bytes)
    }
}

fn begin<'a>(
    encoder: &'a mut CommandEncoder,
    view: &TextureView,
    depth: Option<&TextureView>,
) -> RenderPass<'a> {
    encoder.begin_render_pass(&RenderPassDescriptor {
        color_attachments: &[Some(RenderPassColorAttachment {
            view,
            resolve_target: None,
            depth_slice: None,
            ops: Operations {
                load: LoadOp::Clear(Color::TRANSPARENT),
                store: StoreOp::Store,
            },
        })],
        depth_stencil_attachment: depth.map(|view| RenderPassDepthStencilAttachment {
            view,
            depth_ops: Some(Operations {
                load: LoadOp::Clear(1.),
                store: StoreOp::Discard,
            }),
            stencil_ops: None,
        }),
        ..Default::default()
    })
}
