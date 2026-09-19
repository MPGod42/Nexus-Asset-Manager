use std::mem;

use ash::vk;

use crate::camera::{camera_matrices, OrbitCamera};
use crate::gpu::{cmd_image_barrier, Gpu, GpuBuffer, GpuImage, GpuMesh};
use crate::mesh::MeshData;
use crate::types::{LightingPreset, PushConsts, ShadingMode};

const BG: [f32; 4] = [15.0 / 255.0, 20.0 / 255.0, 32.0 / 255.0, 1.0];

pub struct VkViewport {
    gpu: Gpu,
    surface: vk::SurfaceKHR,
    swapchain: vk::SwapchainKHR,
    images: Vec<vk::Image>,
    views: Vec<vk::ImageView>,
    framebuffers: Vec<vk::Framebuffer>,
    depth: Option<GpuImage>,
    cmd: vk::CommandBuffer,
    image_available: vk::Semaphore,
    render_finished: vk::Semaphore,
    in_flight: vk::Fence,
    width: u32,
    height: u32,
    format: vk::Format,
    mesh: Option<GpuMesh>,
    shading: ShadingMode,
    lighting: LightingPreset,
    show_grid: bool,
    disposed: bool,
    lost: bool,
}

impl VkViewport {
    pub fn try_create(hwnd: isize, width: i32, height: i32) -> Option<Self> {
        crate::log::write(&format!(
            "VkViewport::try_create {width}x{height} hwnd={hwnd}"
        ));
        match Self::create(hwnd, width.max(8) as u32, height.max(8) as u32) {
            Ok(v) => {
                crate::log::write("VkViewport::try_create ok");
                Some(v)
            }
            Err(ex) => {
                crate::log::write(&format!("Vulkan viewport init failed: {ex}"));
                None
            }
        }
    }

    fn create(hwnd: isize, width: u32, height: u32) -> Result<Self, String> {
        let gpu = Gpu::new("viewport")?;
        let surface = gpu.create_win32_surface(hwnd)?;
        if !gpu.surface_supported(surface) {
            unsafe {
                gpu.surface_khr.destroy_surface(surface, None);
            }
            return Err("Queue cannot present to HWND".into());
        }
        let cmd = gpu.alloc_cmd()?;
        let (image_available, render_finished, in_flight) = unsafe {
            let sem_info = vk::SemaphoreCreateInfo::default();
            let fence_info = vk::FenceCreateInfo::default().flags(vk::FenceCreateFlags::SIGNALED);
            (
                gpu.device
                    .create_semaphore(&sem_info, None)
                    .map_err(|e| e.to_string())?,
                gpu.device
                    .create_semaphore(&sem_info, None)
                    .map_err(|e| e.to_string())?,
                gpu.device
                    .create_fence(&fence_info, None)
                    .map_err(|e| e.to_string())?,
            )
        };
        let mut vp = Self {
            gpu,
            surface,
            swapchain: vk::SwapchainKHR::null(),
            images: Vec::new(),
            views: Vec::new(),
            framebuffers: Vec::new(),
            depth: None,
            cmd,
            image_available,
            render_finished,
            in_flight,
            width: 0,
            height: 0,
            format: vk::Format::B8G8R8A8_UNORM,
            mesh: None,
            shading: ShadingMode::Shaded,
            lighting: LightingPreset::Studio,
            show_grid: true,
            disposed: false,
            lost: false,
        };
        vp.recreate_swapchain(width, height)?;
        Ok(vp)
    }

    pub fn is_valid(&self) -> bool {
        !self.disposed && !self.lost && self.swapchain != vk::SwapchainKHR::null()
    }

    pub fn is_lost(&self) -> bool {
        self.lost
    }

    pub fn matches_extent(&self, width: i32, height: i32) -> bool {
        self.width == width.max(8) as u32 && self.height == height.max(8) as u32
    }

    pub fn set_mesh(&mut self, mesh: Option<MeshData>) {
        self.set_mesh_ref(mesh.as_ref());
    }

    pub fn set_mesh_ref(&mut self, mesh: Option<&MeshData>) {
        if let Some(old) = self.mesh.take() {
            self.gpu.destroy_mesh(&old);
        }
        if let Some(mesh) = mesh {
            match self.gpu.upload_mesh(mesh) {
                Ok(gpu_mesh) => self.mesh = Some(gpu_mesh),
                Err(ex) => crate::log::write(&format!("mesh upload failed: {ex}")),
            }
        }
    }

    pub fn set_shading(&mut self, mode: ShadingMode) {
        self.shading = mode;
    }

    pub fn set_lighting(&mut self, lighting: LightingPreset) {
        self.lighting = lighting;
    }

    pub fn set_show_grid(&mut self, show: bool) {
        self.show_grid = show;
    }

    pub fn resize(&mut self, width: i32, height: i32, force: bool) {
        if !self.is_valid() {
            return;
        }
        let width = width.max(8) as u32;
        let height = height.max(8) as u32;
        if !force && width == self.width && height == self.height {
            return;
        }
        if let Err(ex) = self.recreate_swapchain(width, height) {
            crate::log::write(&format!("Vulkan resize failed: {ex}"));
        }
    }

    pub fn render(&mut self, cam: OrbitCamera) {
        if !self.is_valid() || self.framebuffers.is_empty() {
            return;
        }
        match self.draw(cam, None) {
            Ok(()) => {}
            Err(ex) if ex.contains("OUT_OF_DATE") || ex.contains("SUBOPTIMAL") => {
                if let Err(re) = self.recreate_swapchain(self.width, self.height) {
                    crate::log::write(&format!("Vulkan swapchain recreate failed: {re}"));
                    if re.to_ascii_lowercase().contains("lost") {
                        self.lost = true;
                    }
                }
            }
            Err(ex) => {
                if ex.to_ascii_lowercase().contains("lost") {
                    self.lost = true;
                }
                crate::log::write(&format!("Vulkan present failed: {ex}"));
            }
        }
    }

    fn draw(
        &mut self,
        cam: OrbitCamera,
        override_fb: Option<(vk::Framebuffer, u32, u32)>,
    ) -> Result<(), String> {
        unsafe {
            // Never block the window thread on the GPU. Skip this frame if the previous
            // submit is still in flight (large meshes, busy scan, etc.).
            match self.gpu.device.wait_for_fences(&[self.in_flight], true, 0) {
                Ok(()) => {}
                Err(vk::Result::TIMEOUT) => return Ok(()),
                Err(e) => return Err(e.to_string()),
            }
            self.gpu
                .device
                .reset_fences(&[self.in_flight])
                .map_err(|e| e.to_string())?;

            let (image_index, w, h, framebuffer) = if let Some((fb, w, h)) = override_fb {
                (0u32, w, h, fb)
            } else {
                let (idx, _) = self
                    .gpu
                    .swapchain_khr
                    .acquire_next_image(
                        self.swapchain,
                        u64::MAX,
                        self.image_available,
                        vk::Fence::null(),
                    )
                    .map_err(|e| e.to_string())?;
                (
                    idx,
                    self.width,
                    self.height,
                    self.framebuffers[idx as usize],
                )
            };

            self.gpu
                .device
                .reset_command_buffer(self.cmd, vk::CommandBufferResetFlags::empty())
                .map_err(|e| e.to_string())?;
            let begin = vk::CommandBufferBeginInfo::default()
                .flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT);
            self.gpu
                .device
                .begin_command_buffer(self.cmd, &begin)
                .map_err(|e| e.to_string())?;

            let clears = [
                vk::ClearValue {
                    color: vk::ClearColorValue { float32: BG },
                },
                vk::ClearValue {
                    depth_stencil: vk::ClearDepthStencilValue {
                        depth: 1.0,
                        stencil: 0,
                    },
                },
            ];
            let rp_info = vk::RenderPassBeginInfo::default()
                .render_pass(self.gpu.render_pass)
                .framebuffer(framebuffer)
                .render_area(vk::Rect2D {
                    offset: vk::Offset2D { x: 0, y: 0 },
                    extent: vk::Extent2D {
                        width: w,
                        height: h,
                    },
                })
                .clear_values(&clears);
            self.gpu
                .device
                .cmd_begin_render_pass(self.cmd, &rp_info, vk::SubpassContents::INLINE);

            let viewport = vk::Viewport {
                x: 0.0,
                y: 0.0,
                width: w as f32,
                height: h as f32,
                min_depth: 0.0,
                max_depth: 1.0,
            };
            let scissor = vk::Rect2D {
                offset: vk::Offset2D { x: 0, y: 0 },
                extent: vk::Extent2D {
                    width: w,
                    height: h,
                },
            };
            self.gpu.device.cmd_set_viewport(self.cmd, 0, &[viewport]);
            self.gpu.device.cmd_set_scissor(self.cmd, 0, &[scissor]);

            let radius = self.mesh.as_ref().map(|m| m.radius).unwrap_or(1.0);
            let aspect = if h > 0 { w as f32 / h as f32 } else { 1.0 };
            let (wvp, wv) = camera_matrices(cam, radius, aspect);
            self.gpu.write_ubo(&wvp.m, &wv.m)?;

            let pipe = if self.shading == ShadingMode::Wireframe {
                self.gpu.pipe_wire
            } else {
                self.gpu.pipe_tri
            };
            self.gpu
                .device
                .cmd_bind_pipeline(self.cmd, vk::PipelineBindPoint::GRAPHICS, pipe);

            if let Some(mesh) = &self.mesh {
                if mesh.index_count > 0 {
                    if let Some(ib) = &mesh.ib {
                        self.gpu.device.cmd_bind_vertex_buffers(
                            self.cmd,
                            0,
                            &[mesh.vb.buffer],
                            &[0],
                        );
                        self.gpu.device.cmd_bind_index_buffer(
                            self.cmd,
                            ib.buffer,
                            0,
                            vk::IndexType::UINT32,
                        );
                        for part in &mesh.parts {
                            if part.index_count <= 0 {
                                continue;
                            }
                            let set = self.set_for_part(mesh, part.texture_index);
                            self.gpu.device.cmd_bind_descriptor_sets(
                                self.cmd,
                                vk::PipelineBindPoint::GRAPHICS,
                                self.gpu.pipeline_layout,
                                0,
                                &[set],
                                &[],
                            );
                            let push = PushConsts {
                                mode: self.shading.shader_mode(),
                                lighting: self.lighting as i32,
                                _p1: 0,
                                _p2: 0,
                                base_color: [
                                    part.color_r,
                                    part.color_g,
                                    part.color_b,
                                    part.color_a,
                                ],
                            };
                            self.gpu.device.cmd_push_constants(
                                self.cmd,
                                self.gpu.pipeline_layout,
                                vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT,
                                0,
                                std::slice::from_raw_parts(
                                    &push as *const PushConsts as *const u8,
                                    mem::size_of::<PushConsts>(),
                                ),
                            );
                            self.gpu.device.cmd_draw_indexed(
                                self.cmd,
                                part.index_count as u32,
                                1,
                                part.index_start as u32,
                                0,
                                0,
                            );
                        }
                    }
                }
                if self.show_grid {
                    if let Some(lb) = &mesh.line_vb {
                        if mesh.line_count > 0 {
                            self.gpu.device.cmd_bind_pipeline(
                                self.cmd,
                                vk::PipelineBindPoint::GRAPHICS,
                                self.gpu.pipe_line,
                            );
                            self.gpu.device.cmd_bind_descriptor_sets(
                                self.cmd,
                                vk::PipelineBindPoint::GRAPHICS,
                                self.gpu.pipeline_layout,
                                0,
                                &[self.gpu.white_set],
                                &[],
                            );
                            let push = PushConsts {
                                mode: 1,
                                lighting: 0,
                                _p1: 0,
                                _p2: 0,
                                base_color: [1.0, 1.0, 1.0, 1.0],
                            };
                            self.gpu.device.cmd_push_constants(
                                self.cmd,
                                self.gpu.pipeline_layout,
                                vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT,
                                0,
                                std::slice::from_raw_parts(
                                    &push as *const PushConsts as *const u8,
                                    mem::size_of::<PushConsts>(),
                                ),
                            );
                            self.gpu.device.cmd_bind_vertex_buffers(
                                self.cmd,
                                0,
                                &[lb.buffer],
                                &[0],
                            );
                            self.gpu.device.cmd_draw(self.cmd, mesh.line_count, 1, 0, 0);
                        }
                    }
                }
            }

            self.gpu.device.cmd_end_render_pass(self.cmd);

            if override_fb.is_none() {
                cmd_image_barrier(
                    &self.gpu.device,
                    self.cmd,
                    self.images[image_index as usize],
                    vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
                    vk::ImageLayout::PRESENT_SRC_KHR,
                    vk::AccessFlags::COLOR_ATTACHMENT_WRITE,
                    vk::AccessFlags::empty(),
                    vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT,
                    vk::PipelineStageFlags::BOTTOM_OF_PIPE,
                    vk::ImageAspectFlags::COLOR,
                );
            }

            self.gpu
                .device
                .end_command_buffer(self.cmd)
                .map_err(|e| e.to_string())?;

            if override_fb.is_some() {
                let submit =
                    vk::SubmitInfo::default().command_buffers(std::slice::from_ref(&self.cmd));
                self.gpu
                    .device
                    .queue_submit(self.gpu.queue, &[submit], self.in_flight)
                    .map_err(|e| e.to_string())?;
                self.gpu
                    .device
                    .wait_for_fences(&[self.in_flight], true, u64::MAX)
                    .map_err(|e| e.to_string())?;
                return Ok(());
            }

            let wait_stages = [vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT];
            let submit = vk::SubmitInfo::default()
                .wait_semaphores(std::slice::from_ref(&self.image_available))
                .wait_dst_stage_mask(&wait_stages)
                .command_buffers(std::slice::from_ref(&self.cmd))
                .signal_semaphores(std::slice::from_ref(&self.render_finished));
            self.gpu
                .device
                .queue_submit(self.gpu.queue, &[submit], self.in_flight)
                .map_err(|e| e.to_string())?;

            let present = vk::PresentInfoKHR::default()
                .wait_semaphores(std::slice::from_ref(&self.render_finished))
                .swapchains(std::slice::from_ref(&self.swapchain))
                .image_indices(std::slice::from_ref(&image_index));
            self.gpu
                .swapchain_khr
                .queue_present(self.gpu.queue, &present)
                .map_err(|e| e.to_string())?;
            Ok(())
        }
    }

    fn set_for_part(&self, mesh: &GpuMesh, texture_index: i32) -> vk::DescriptorSet {
        if texture_index >= 0 {
            if let Some(Some(tex)) = mesh.textures.get(texture_index as usize) {
                return tex.set;
            }
        }
        self.gpu.white_set
    }

    fn recreate_swapchain(&mut self, width: u32, height: u32) -> Result<(), String> {
        unsafe {
            self.gpu
                .device
                .device_wait_idle()
                .map_err(|e| e.to_string())?;
            self.destroy_swapchain_objects();

            let caps = self
                .gpu
                .surface_khr
                .get_physical_device_surface_capabilities(self.gpu.physical, self.surface)
                .map_err(|e| e.to_string())?;
            let formats = self
                .gpu
                .surface_khr
                .get_physical_device_surface_formats(self.gpu.physical, self.surface)
                .map_err(|e| e.to_string())?;
            let present_modes = self
                .gpu
                .surface_khr
                .get_physical_device_surface_present_modes(self.gpu.physical, self.surface)
                .map_err(|e| e.to_string())?;

            let format = formats
                .iter()
                .find(|f| f.format == vk::Format::B8G8R8A8_UNORM)
                .or_else(|| formats.first())
                .copied()
                .ok_or_else(|| "No surface format".to_string())?;
            self.format = format.format;

            // FIFO is always supported and is the only mode that is reliable for a
            // DWM-composited overlay next to WebView2. MAILBOX/IMMEDIATE on that
            // path is a common source of VK_ERROR_DEVICE_LOST on Windows.
            let present_mode = vk::PresentModeKHR::FIFO;
            let _ = present_modes;

            let mut extent = caps.current_extent;
            // u32::MAX = we pick the size. 0×0 happens on a hidden Win32 HWND.
            // A leftover CreateWindow 8×8 is smaller than the real client after
            // the first SetWindowPos; prefer the size we were asked to create.
            if extent.width == u32::MAX || extent.width == 0 || extent.height == 0 {
                extent.width = width;
                extent.height = height;
            } else if width > extent.width || height > extent.height {
                extent.width = width;
                extent.height = height;
            }
            extent.width = extent
                .width
                .clamp(caps.min_image_extent.width, caps.max_image_extent.width)
                .max(1);
            extent.height = extent
                .height
                .clamp(caps.min_image_extent.height, caps.max_image_extent.height)
                .max(1);
            self.width = extent.width;
            self.height = extent.height;

            let mut image_count = caps.min_image_count.max(2);
            if caps.max_image_count > 0 {
                image_count = image_count.min(caps.max_image_count);
            }

            let info = vk::SwapchainCreateInfoKHR::default()
                .surface(self.surface)
                .min_image_count(image_count)
                .image_format(format.format)
                .image_color_space(format.color_space)
                .image_extent(extent)
                .image_array_layers(1)
                .image_usage(vk::ImageUsageFlags::COLOR_ATTACHMENT)
                .image_sharing_mode(vk::SharingMode::EXCLUSIVE)
                .pre_transform(caps.current_transform)
                .composite_alpha(vk::CompositeAlphaFlagsKHR::OPAQUE)
                .present_mode(present_mode)
                .clipped(true);
            self.swapchain = self
                .gpu
                .swapchain_khr
                .create_swapchain(&info, None)
                .map_err(|e| e.to_string())?;
            self.images = self
                .gpu
                .swapchain_khr
                .get_swapchain_images(self.swapchain)
                .map_err(|e| e.to_string())?;

            for &image in &self.images {
                let view_info = vk::ImageViewCreateInfo::default()
                    .image(image)
                    .view_type(vk::ImageViewType::TYPE_2D)
                    .format(self.format)
                    .subresource_range(vk::ImageSubresourceRange {
                        aspect_mask: vk::ImageAspectFlags::COLOR,
                        base_mip_level: 0,
                        level_count: 1,
                        base_array_layer: 0,
                        layer_count: 1,
                    });
                let view = self
                    .gpu
                    .device
                    .create_image_view(&view_info, None)
                    .map_err(|e| e.to_string())?;
                self.views.push(view);
            }

            let depth = self.gpu.create_image_raw(
                self.width,
                self.height,
                self.gpu.depth_format,
                vk::ImageUsageFlags::DEPTH_STENCIL_ATTACHMENT,
                depth_aspect(self.gpu.depth_format),
            )?;
            for &view in &self.views {
                let atts = [view, depth.view];
                let fb_info = vk::FramebufferCreateInfo::default()
                    .render_pass(self.gpu.render_pass)
                    .attachments(&atts)
                    .width(self.width)
                    .height(self.height)
                    .layers(1);
                let fb = self
                    .gpu
                    .device
                    .create_framebuffer(&fb_info, None)
                    .map_err(|e| e.to_string())?;
                self.framebuffers.push(fb);
            }
            self.depth = Some(depth);
            Ok(())
        }
    }

    fn destroy_swapchain_objects(&mut self) {
        unsafe {
            for fb in self.framebuffers.drain(..) {
                self.gpu.device.destroy_framebuffer(fb, None);
            }
            for view in self.views.drain(..) {
                self.gpu.device.destroy_image_view(view, None);
            }
            if let Some(depth) = self.depth.take() {
                self.gpu.destroy_image(&depth);
            }
            if self.swapchain != vk::SwapchainKHR::null() {
                self.gpu
                    .swapchain_khr
                    .destroy_swapchain(self.swapchain, None);
                self.swapchain = vk::SwapchainKHR::null();
            }
            self.images.clear();
        }
    }
}

fn depth_aspect(format: vk::Format) -> vk::ImageAspectFlags {
    match format {
        vk::Format::D24_UNORM_S8_UINT | vk::Format::D32_SFLOAT_S8_UINT => {
            vk::ImageAspectFlags::DEPTH | vk::ImageAspectFlags::STENCIL
        }
        _ => vk::ImageAspectFlags::DEPTH,
    }
}

impl Drop for VkViewport {
    fn drop(&mut self) {
        if self.disposed {
            return;
        }
        self.disposed = true;
        unsafe {
            // wait_idle on a lost device can hang the calling thread forever.
            if !self.lost {
                let _ = self.gpu.device.device_wait_idle();
            }
            if let Some(mesh) = self.mesh.take() {
                self.gpu.destroy_mesh(&mesh);
            }
            self.destroy_swapchain_objects();
            self.gpu
                .device
                .destroy_semaphore(self.image_available, None);
            self.gpu
                .device
                .destroy_semaphore(self.render_finished, None);
            self.gpu.device.destroy_fence(self.in_flight, None);
            if self.surface != vk::SurfaceKHR::null() {
                self.gpu.surface_khr.destroy_surface(self.surface, None);
            }
        }
    }
}

struct OffscreenTarget {
    width: u32,
    height: u32,
    color: GpuImage,
    depth: GpuImage,
    fb: vk::Framebuffer,
    staging: GpuBuffer,
}

/// Offscreen renderer used for 3D thumbnails and the Explorer preview (no HWND).
pub struct OffscreenRenderer {
    gpu: Gpu,
    mesh: Option<GpuMesh>,
    shading: ShadingMode,
    lighting: LightingPreset,
    show_grid: bool,
    target: Option<OffscreenTarget>,
    cmd: vk::CommandBuffer,
    in_flight: vk::Fence,
}

impl OffscreenRenderer {
    pub fn new() -> Result<Self, String> {
        let gpu = Gpu::new("offscreen")?;
        let cmd = gpu.alloc_cmd()?;
        let in_flight = unsafe {
            let fence_info = vk::FenceCreateInfo::default().flags(vk::FenceCreateFlags::SIGNALED);
            gpu.device
                .create_fence(&fence_info, None)
                .map_err(|e| e.to_string())?
        };
        Ok(Self {
            gpu,
            mesh: None,
            shading: ShadingMode::Shaded,
            lighting: LightingPreset::Studio,
            show_grid: false,
            target: None,
            cmd,
            in_flight,
        })
    }

    pub fn set_mesh(&mut self, mesh: MeshData) -> Result<(), String> {
        self.set_mesh_ref(Some(&mesh))
    }

    pub fn set_mesh_ref(&mut self, mesh: Option<&MeshData>) -> Result<(), String> {
        if let Some(old) = self.mesh.take() {
            self.gpu.destroy_mesh(&old);
        }
        if let Some(mesh) = mesh {
            if mesh.has_geometry() {
                self.mesh = Some(self.gpu.upload_mesh(mesh)?);
            }
        }
        Ok(())
    }

    pub fn set_shading(&mut self, mode: ShadingMode) {
        self.shading = mode;
    }

    pub fn set_lighting(&mut self, lighting: LightingPreset) {
        self.lighting = lighting;
    }

    pub fn set_show_grid(&mut self, show: bool) {
        self.show_grid = show;
    }

    pub fn render_rgba(
        &mut self,
        width: u32,
        height: u32,
        cam: OrbitCamera,
    ) -> Result<Vec<u8>, String> {
        let bgra = self.render_bgra(width, height, cam)?;
        let mut rgba = Vec::with_capacity(bgra.len());
        for px in bgra.chunks_exact(4) {
            rgba.push(px[2]);
            rgba.push(px[1]);
            rgba.push(px[0]);
            rgba.push(px[3]);
        }
        Ok(rgba)
    }

    /// Native 32-bit pixels (B8G8R8A8) for GDI `StretchDIBits`.
    pub fn render_bgra(
        &mut self,
        width: u32,
        height: u32,
        cam: OrbitCamera,
    ) -> Result<Vec<u8>, String> {
        let mut pixels = Vec::new();
        self.render_bgra_into(width, height, cam, &mut pixels)?;
        Ok(pixels)
    }

    /// Render into `out`, reusing its allocation when the size matches.
    pub fn render_bgra_into(
        &mut self,
        width: u32,
        height: u32,
        cam: OrbitCamera,
        out: &mut Vec<u8>,
    ) -> Result<(), String> {
        let width = width.max(8);
        let height = height.max(8);
        unsafe {
            self.gpu
                .device
                .wait_for_fences(&[self.in_flight], true, u64::MAX)
                .map_err(|e| e.to_string())?;
        }
        self.ensure_target(width, height)?;
        let (fb, color_image, staging_buffer, staging_memory, staging_size) = {
            let t = self
                .target
                .as_ref()
                .ok_or_else(|| "offscreen target".to_string())?;
            (
                t.fb,
                t.color.image,
                t.staging.buffer,
                t.staging.memory,
                t.staging.size,
            )
        };
        let cmd = self.cmd;
        unsafe {
            self.gpu
                .device
                .reset_fences(&[self.in_flight])
                .map_err(|e| e.to_string())?;
            self.gpu
                .device
                .reset_command_buffer(cmd, vk::CommandBufferResetFlags::empty())
                .map_err(|e| e.to_string())?;
        }
        unsafe {
            let begin = vk::CommandBufferBeginInfo::default()
                .flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT);
            self.gpu
                .device
                .begin_command_buffer(cmd, &begin)
                .map_err(|e| e.to_string())?;
            let clears = [
                vk::ClearValue {
                    color: vk::ClearColorValue { float32: BG },
                },
                vk::ClearValue {
                    depth_stencil: vk::ClearDepthStencilValue {
                        depth: 1.0,
                        stencil: 0,
                    },
                },
            ];
            let rp_info = vk::RenderPassBeginInfo::default()
                .render_pass(self.gpu.render_pass)
                .framebuffer(fb)
                .render_area(vk::Rect2D {
                    offset: vk::Offset2D { x: 0, y: 0 },
                    extent: vk::Extent2D { width, height },
                })
                .clear_values(&clears);
            self.gpu
                .device
                .cmd_begin_render_pass(cmd, &rp_info, vk::SubpassContents::INLINE);
            let viewport = vk::Viewport {
                x: 0.0,
                y: 0.0,
                width: width as f32,
                height: height as f32,
                min_depth: 0.0,
                max_depth: 1.0,
            };
            let scissor = vk::Rect2D {
                offset: vk::Offset2D { x: 0, y: 0 },
                extent: vk::Extent2D { width, height },
            };
            self.gpu.device.cmd_set_viewport(cmd, 0, &[viewport]);
            self.gpu.device.cmd_set_scissor(cmd, 0, &[scissor]);

            let radius = self.mesh.as_ref().map(|m| m.radius).unwrap_or(1.0);
            let aspect = width as f32 / height as f32;
            let (wvp, wv) = camera_matrices(cam, radius, aspect);
            self.gpu.write_ubo(&wvp.m, &wv.m)?;

            let pipe = if self.shading == ShadingMode::Wireframe {
                self.gpu.pipe_wire
            } else {
                self.gpu.pipe_tri
            };
            self.gpu
                .device
                .cmd_bind_pipeline(cmd, vk::PipelineBindPoint::GRAPHICS, pipe);

            if let Some(mesh) = &self.mesh {
                if let Some(ib) = &mesh.ib {
                    if mesh.index_count > 0 {
                        self.gpu
                            .device
                            .cmd_bind_vertex_buffers(cmd, 0, &[mesh.vb.buffer], &[0]);
                        self.gpu.device.cmd_bind_index_buffer(
                            cmd,
                            ib.buffer,
                            0,
                            vk::IndexType::UINT32,
                        );
                        for part in &mesh.parts {
                            if part.index_count <= 0 {
                                continue;
                            }
                            let set = if part.texture_index >= 0 {
                                mesh.textures
                                    .get(part.texture_index as usize)
                                    .and_then(|t| t.as_ref())
                                    .map(|t| t.set)
                                    .unwrap_or(self.gpu.white_set)
                            } else {
                                self.gpu.white_set
                            };
                            self.gpu.device.cmd_bind_descriptor_sets(
                                cmd,
                                vk::PipelineBindPoint::GRAPHICS,
                                self.gpu.pipeline_layout,
                                0,
                                &[set],
                                &[],
                            );
                            let push = PushConsts {
                                mode: self.shading.shader_mode(),
                                lighting: self.lighting as i32,
                                _p1: 0,
                                _p2: 0,
                                base_color: [
                                    part.color_r,
                                    part.color_g,
                                    part.color_b,
                                    part.color_a,
                                ],
                            };
                            self.gpu.device.cmd_push_constants(
                                cmd,
                                self.gpu.pipeline_layout,
                                vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT,
                                0,
                                std::slice::from_raw_parts(
                                    &push as *const PushConsts as *const u8,
                                    mem::size_of::<PushConsts>(),
                                ),
                            );
                            self.gpu.device.cmd_draw_indexed(
                                cmd,
                                part.index_count as u32,
                                1,
                                part.index_start as u32,
                                0,
                                0,
                            );
                        }
                    }
                }
                if self.show_grid {
                    if let Some(lb) = &mesh.line_vb {
                        if mesh.line_count > 0 {
                            self.gpu.device.cmd_bind_pipeline(
                                cmd,
                                vk::PipelineBindPoint::GRAPHICS,
                                self.gpu.pipe_line,
                            );
                            self.gpu.device.cmd_bind_descriptor_sets(
                                cmd,
                                vk::PipelineBindPoint::GRAPHICS,
                                self.gpu.pipeline_layout,
                                0,
                                &[self.gpu.white_set],
                                &[],
                            );
                            let push = PushConsts {
                                mode: 1,
                                lighting: 0,
                                _p1: 0,
                                _p2: 0,
                                base_color: [1.0, 1.0, 1.0, 1.0],
                            };
                            self.gpu.device.cmd_push_constants(
                                cmd,
                                self.gpu.pipeline_layout,
                                vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT,
                                0,
                                std::slice::from_raw_parts(
                                    &push as *const PushConsts as *const u8,
                                    mem::size_of::<PushConsts>(),
                                ),
                            );
                            self.gpu
                                .device
                                .cmd_bind_vertex_buffers(cmd, 0, &[lb.buffer], &[0]);
                            self.gpu.device.cmd_draw(cmd, mesh.line_count, 1, 0, 0);
                        }
                    }
                }
            }

            self.gpu.device.cmd_end_render_pass(cmd);
            cmd_image_barrier(
                &self.gpu.device,
                cmd,
                color_image,
                vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
                vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                vk::AccessFlags::COLOR_ATTACHMENT_WRITE,
                vk::AccessFlags::TRANSFER_READ,
                vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT,
                vk::PipelineStageFlags::TRANSFER,
                vk::ImageAspectFlags::COLOR,
            );

            let region = vk::BufferImageCopy::default()
                .image_subresource(vk::ImageSubresourceLayers {
                    aspect_mask: vk::ImageAspectFlags::COLOR,
                    mip_level: 0,
                    base_array_layer: 0,
                    layer_count: 1,
                })
                .image_extent(vk::Extent3D {
                    width,
                    height,
                    depth: 1,
                });
            self.gpu.device.cmd_copy_image_to_buffer(
                cmd,
                color_image,
                vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                staging_buffer,
                &[region],
            );
            self.gpu
                .device
                .end_command_buffer(cmd)
                .map_err(|e| e.to_string())?;
            let submit = vk::SubmitInfo::default().command_buffers(std::slice::from_ref(&cmd));
            self.gpu
                .device
                .queue_submit(self.gpu.queue, &[submit], self.in_flight)
                .map_err(|e| e.to_string())?;
            self.gpu
                .device
                .wait_for_fences(&[self.in_flight], true, u64::MAX)
                .map_err(|e| e.to_string())?;

            let ptr = self
                .gpu
                .device
                .map_memory(staging_memory, 0, staging_size, vk::MemoryMapFlags::empty())
                .map_err(|e| e.to_string())?;
            let bytes = (width * height * 4) as usize;
            if out.len() != bytes {
                out.resize(bytes, 0);
            }
            std::ptr::copy_nonoverlapping(ptr as *const u8, out.as_mut_ptr(), bytes);
            self.gpu.device.unmap_memory(staging_memory);
        }
        Ok(())
    }

    fn ensure_target(&mut self, width: u32, height: u32) -> Result<(), String> {
        if let Some(t) = &self.target {
            if t.width == width && t.height == height {
                return Ok(());
            }
        }
        self.destroy_target();
        let color = self.gpu.create_image_raw(
            width,
            height,
            self.gpu.color_format,
            vk::ImageUsageFlags::COLOR_ATTACHMENT | vk::ImageUsageFlags::TRANSFER_SRC,
            vk::ImageAspectFlags::COLOR,
        )?;
        let depth = self.gpu.create_image_raw(
            width,
            height,
            self.gpu.depth_format,
            vk::ImageUsageFlags::DEPTH_STENCIL_ATTACHMENT,
            depth_aspect(self.gpu.depth_format),
        )?;
        let atts = [color.view, depth.view];
        let fb_info = vk::FramebufferCreateInfo::default()
            .render_pass(self.gpu.render_pass)
            .attachments(&atts)
            .width(width)
            .height(height)
            .layers(1);
        let fb = unsafe {
            self.gpu
                .device
                .create_framebuffer(&fb_info, None)
                .map_err(|e| e.to_string())?
        };
        let row_pitch = (width * 4) as vk::DeviceSize;
        let staging = self.gpu.create_buffer(
            row_pitch * height as u64,
            vk::BufferUsageFlags::TRANSFER_DST,
            vk::MemoryPropertyFlags::HOST_VISIBLE | vk::MemoryPropertyFlags::HOST_COHERENT,
        )?;
        self.target = Some(OffscreenTarget {
            width,
            height,
            color,
            depth,
            fb,
            staging,
        });
        Ok(())
    }

    fn destroy_target(&mut self) {
        if let Some(target) = self.target.take() {
            unsafe {
                self.gpu.device.destroy_framebuffer(target.fb, None);
            }
            self.gpu.destroy_image(&target.color);
            self.gpu.destroy_image(&target.depth);
            self.gpu.destroy_buffer(&target.staging);
        }
    }
}

impl Drop for OffscreenRenderer {
    fn drop(&mut self) {
        unsafe {
            let _ = self.gpu.device.device_wait_idle();
            self.gpu.device.destroy_fence(self.in_flight, None);
        }
        self.destroy_target();
        if let Some(mesh) = self.mesh.take() {
            self.gpu.destroy_mesh(&mesh);
        }
    }
}
