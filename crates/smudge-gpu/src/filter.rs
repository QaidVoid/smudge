//! Pictures that are blurred or change their colors before they are shown.
//!
//! vello has no filter, so a filtered part of a list is drawn into a texture of
//! its own, passes of this module filter that, and the frame draws the result as
//! an image. The passes count in whole numbers, in the same way as the CPU
//! renderer does.

use smudge_core::filter::{Boxes, Part, Scope, Scopes, Tint};
use smudge_core::geometry::PixelRect;
use vello::peniko::{ImageAlphaType, ImageData};
use vello::wgpu::{
    BindGroup, BindGroupDescriptor, BindGroupEntry, BindingResource, Buffer, BufferDescriptor,
    BufferUsages, CommandEncoderDescriptor, ComputePassDescriptor, ComputePipeline,
    ComputePipelineDescriptor, Device, Extent3d, PipelineCompilationOptions, Queue,
    ShaderModuleDescriptor, ShaderSource, TextureDescriptor, TextureDimension, TextureFormat,
    TextureUsages, TextureView, TextureViewDescriptor,
};

/// How many bytes of textures and buffers stay for the next frame.
const BUDGET: u64 = 64 * 1024 * 1024;

/// Sizes of textures go in steps of this many pixels, so that a picture that
/// grows does not need a new one in every frame.
const GRAIN: u32 = 64;

/// The size of the uniform in bytes.
const PLAN: usize = 144;

/// The filtered pictures of a frame.
#[derive(Default)]
pub(crate) struct Filters {
    pub(crate) scopes: Scopes,
    /// What the frame needs of each scope.
    pub(crate) parts: Vec<Part>,
    /// The textures of each scope, or `None` for one that is not filtered.
    slots: Vec<Option<Slot>>,
    passes: Option<Passes>,
}

/// The pipelines, by what they do.
struct Passes {
    shrink: ComputePipeline,
    rows: ComputePipeline,
    columns: ComputePipeline,
    near_rows: ComputePipeline,
    near_columns: ComputePipeline,
    grow: ComputePipeline,
}

/// What one filtered picture is made with.
struct Slot {
    /// The sizes of the two textures and the number of cells there is room for.
    sizes: [u32; 5],
    input: TextureView,
    image: ImageData,
    plan: Buffer,
    shrink: BindGroup,
    /// From the first buffer to the second one, and back.
    steps: [[BindGroup; 2]; 4],
    grow: BindGroup,
}

impl Slot {
    fn bytes(&self) -> u64 {
        let [width, height, wide, high, cells] = self.sizes.map(u64::from);
        4 * (width * height + wide * high + 2 * cells)
    }
}

impl Passes {
    fn new(device: &Device) -> Passes {
        let module = device.create_shader_module(ShaderModuleDescriptor {
            label: Some("smudge filters"),
            source: ShaderSource::Wgsl(include_str!("filter.wgsl").into()),
        });
        let pass = |name: &'static str| {
            device.create_compute_pipeline(&ComputePipelineDescriptor {
                label: Some(name),
                layout: None,
                module: &module,
                entry_point: Some(name),
                compilation_options: PipelineCompilationOptions::default(),
                cache: None,
            })
        };
        Passes {
            shrink: pass("shrink"),
            rows: pass("rows"),
            columns: pass("columns"),
            near_rows: pass("near_rows"),
            near_columns: pass("near_columns"),
            grow: pass("grow"),
        }
    }
}

impl Filters {
    /// Makes room for the picture of the scope `at` and returns the texture to
    /// draw its input into with the size to draw, which is at least that of the
    /// input. Returns `None` when a texture of the device cannot hold it.
    pub(crate) fn open(
        &mut self,
        at: usize,
        device: &Device,
        renderer: &mut vello::Renderer,
        max_side: u32,
    ) -> Option<(&TextureView, u32, u32)> {
        let Part { input, output } = self.parts[at];
        let round = |side: u32| side.next_multiple_of(GRAIN).min(max_side);
        if self.slots.len() <= at {
            self.slots.resize_with(at + 1, || None);
        }
        let sides = [input.width, input.height, output.width, output.height];
        if sides.iter().any(|side| *side > max_side) {
            drop_slot(&mut self.slots[at], renderer);
            return None;
        }
        let [width, height, wide, high] = sides.map(round);
        let step = step(&self.scopes.all[at]);
        let cells = width.div_ceil(step) * height.div_ceil(step);
        let sizes = [width, height, wide, high, cells];
        if (self.slots[at].as_ref()).is_none_or(|slot| slot.sizes != sizes) {
            drop_slot(&mut self.slots[at], renderer);
            let passes = self.passes.get_or_insert_with(|| Passes::new(device));
            self.slots[at] = Some(Slot::new(device, renderer, passes, sizes));
        }
        let slot = self.slots[at].as_ref()?;
        Some((&slot.input, width, height))
    }

    /// Filters what was drawn into the texture of the scope `at`.
    pub(crate) fn finish(
        &mut self,
        at: usize,
        device: &Device,
        queue: &Queue,
        renderer: &mut vello::Renderer,
    ) {
        let (Some(Some(slot)), Some(passes)) = (self.slots.get(at), &self.passes) else {
            return;
        };
        let scope = &self.scopes.all[at];
        let part = self.parts[at];
        queue.write_buffer(&slot.plan, 0, &plan(scope, part));
        let step = step(scope);
        let (width, height) = (
            part.input.width.div_ceil(step),
            part.input.height.div_ceil(step),
        );
        let mut encoder = device.create_command_encoder(&CommandEncoderDescriptor {
            label: Some("smudge filters"),
        });
        {
            let mut pass = encoder.begin_compute_pass(&ComputePassDescriptor::default());
            let mut run = |pipeline: &ComputePipeline, group: &BindGroup, x: u32, y: u32| {
                pass.set_pipeline(pipeline);
                pass.set_bind_group(0, group, &[]);
                pass.dispatch_workgroups(x, y, 1);
            };
            let squares = (width.div_ceil(8), height.div_ceil(8));
            run(&passes.shrink, &slot.shrink, squares.0, squares.1);
            let [rows, columns, near_rows, near_columns] = &slot.steps;
            match scope.boxes {
                None => {}
                // One pass for each axis reads the pixels twice instead of six
                // times, which small blurs at full size need.
                Some(boxes) if boxes.step == 1 => {
                    run(&passes.near_rows, &near_rows[0], squares.0, squares.1);
                    run(&passes.near_columns, &near_columns[1], squares.0, squares.1);
                }
                Some(_) => {
                    let (across, down) = (height.div_ceil(64), width.div_ceil(64));
                    for turn in [0, 1, 0] {
                        run(&passes.rows, &rows[turn], across, 1);
                    }
                    for turn in [1, 0, 1] {
                        run(&passes.columns, &columns[turn], down, 1);
                    }
                }
            }
            let output = part.output;
            run(
                &passes.grow,
                &slot.grow,
                output.width.div_ceil(8),
                output.height.div_ceil(8),
            );
        }
        queue.submit([encoder.finish()]);
        renderer.mark_override_image_dirty(&slot.image);
    }

    /// Returns the filtered picture of the scope `at` and the pixels of it that
    /// are there, or `None` when it could not be filtered.
    pub(crate) fn picture(&self, at: usize) -> Option<(&ImageData, PixelRect)> {
        let slot = self.slots.get(at)?.as_ref()?;
        Some((&slot.image, self.parts[at].output))
    }

    /// Lets the textures go that the frame does not use, and all of them when
    /// they are too large to stay.
    pub(crate) fn settle(&mut self, renderer: &mut vello::Renderer) {
        let held: u64 = self.slots.iter().flatten().map(Slot::bytes).sum();
        let used = if held > BUDGET {
            0
        } else {
            self.scopes.all.len()
        };
        for slot in self.slots.iter_mut().skip(used) {
            drop_slot(slot, renderer);
        }
        self.slots.truncate(used);
    }

    /// Lets every texture go.
    pub(crate) fn release(&mut self, renderer: &mut vello::Renderer) {
        self.scopes = Scopes::default();
        self.settle(renderer);
    }
}

fn drop_slot(slot: &mut Option<Slot>, renderer: &mut vello::Renderer) {
    if let Some(slot) = slot.take() {
        renderer.override_image(&slot.image, None);
    }
}

fn step(scope: &Scope) -> u32 {
    scope.boxes.map_or(1, |boxes| boxes.step)
}

/// Returns the bytes of the uniform.
fn plan(scope: &Scope, Part { input, output }: Part) -> [u8; PLAN] {
    let step = step(scope);
    let (half, edge, share) =
        (scope.boxes).map_or((0, 0, 0), |boxes| (boxes.half, boxes.edge, boxes.share()));
    let sizes = [
        input.width,
        input.height,
        input.width.div_ceil(step),
        input.height.div_ceil(step),
        output.x - input.x,
        output.y - input.y,
        output.width,
        output.height,
        step,
        half,
        edge,
        share,
    ];
    let weights = scope.boxes.and_then(Boxes::weights).unwrap_or_default();
    let one = Tint::ONE;
    let rows = (scope.tint).map_or([[one, 0, 0, 0], [0, one, 0, 0], [0, 0, one, 0]], |tint| {
        tint.rows
    });
    let words = (sizes.iter().map(|word| word.to_le_bytes()))
        .chain(rows.as_flattened().iter().map(|part| part.to_le_bytes()))
        .chain(weights.iter().map(|part| part.to_le_bytes()));
    let mut bytes = [0; PLAN];
    for (to, word) in bytes.as_chunks_mut::<4>().0.iter_mut().zip(words) {
        *to = word;
    }
    bytes
}

impl Slot {
    fn new(
        device: &Device,
        renderer: &mut vello::Renderer,
        passes: &Passes,
        sizes: [u32; 5],
    ) -> Slot {
        let [width, height, wide, high, cells] = sizes;
        let texture = |width: u32, height: u32| {
            device.create_texture(&TextureDescriptor {
                label: Some("smudge filter"),
                size: Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: TextureDimension::D2,
                format: TextureFormat::Rgba8Unorm,
                usage: TextureUsages::STORAGE_BINDING
                    | TextureUsages::TEXTURE_BINDING
                    | TextureUsages::COPY_SRC,
                view_formats: &[],
            })
        };
        let buffer = |size: u64, usage: BufferUsages| {
            device.create_buffer(&BufferDescriptor {
                label: Some("smudge filter"),
                size,
                usage,
                mapped_at_creation: false,
            })
        };
        let input = texture(width, height).create_view(&TextureViewDescriptor::default());
        let output = texture(wide, high);
        let shown = output.create_view(&TextureViewDescriptor::default());
        let plan = buffer(PLAN as u64, BufferUsages::UNIFORM | BufferUsages::COPY_DST);
        let buffers = [0; 2].map(|_| buffer(u64::from(cells) * 4, BufferUsages::STORAGE));
        let group = |pipeline: &ComputePipeline, bindings: &[(u32, BindingResource<'_>)]| {
            let entries: Vec<_> = std::iter::once((0, plan.as_entire_binding()))
                .chain(bindings.iter().cloned())
                .map(|(binding, resource)| BindGroupEntry { binding, resource })
                .collect();
            device.create_bind_group(&BindGroupDescriptor {
                label: Some("smudge filter"),
                layout: &pipeline.get_bind_group_layout(0),
                entries: &entries,
            })
        };
        let [first, second] = buffers.each_ref().map(Buffer::as_entire_binding);
        let both = |pipeline: &ComputePipeline| {
            [(&first, &second), (&second, &first)]
                .map(|(from, to)| group(pipeline, &[(2, from.clone()), (3, to.clone())]))
        };
        let mut image = renderer.register_texture(output);
        image.alpha_type = ImageAlphaType::AlphaPremultiplied;
        Slot {
            sizes,
            shrink: group(
                &passes.shrink,
                &[
                    (1, BindingResource::TextureView(&input)),
                    (3, first.clone()),
                ],
            ),
            steps: [
                &passes.rows,
                &passes.columns,
                &passes.near_rows,
                &passes.near_columns,
            ]
            .map(both),
            grow: group(
                &passes.grow,
                &[
                    (2, first.clone()),
                    (4, BindingResource::TextureView(&shown)),
                ],
            ),
            input,
            image,
            plan,
        }
    }
}
