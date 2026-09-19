use std::borrow::Cow;
use std::ffi::CString;
use std::mem;

use ash::{khr, vk, Device, Entry, Instance};

use crate::log;
use crate::mesh::{MeshData, MeshPart, MeshTexture};
use crate::types::{MatricesUbo, PushConsts, Vertex};

const WHITE_BGRA: [u8; 4] = [255, 255, 255, 255];

pub struct GpuBuffer {
    pub buffer: vk::Buffer,
    pub memory: vk::DeviceMemory,
    pub size: vk::DeviceSize,
}

pub struct GpuImage {
    pub image: vk::Image,
    pub memory: vk::DeviceMemory,
    pub view: vk::ImageView,
}

pub struct GpuTexture {
    pub image: GpuImage,
    pub set: vk::DescriptorSet,
}

pub struct GpuMesh {
    pub vb: GpuBuffer,
    pub ib: Option<GpuBuffer>,
    pub line_vb: Option<GpuBuffer>,
    pub index_count: u32,
    pub line_count: u32,
    pub parts: Vec<MeshPart>,
    pub textures: Vec<Option<GpuTexture>>,
    pub radius: f32,
}

pub struct Gpu {
    pub _entry: Entry,
    pub instance: Instance,
    pub surface_khr: khr::surface::Instance,
    pub win32_khr: khr::win32_surface::Instance,
    pub device: Device,
    pub swapchain_khr: khr::swapchain::Device,
    pub physical: vk::PhysicalDevice,
    pub queue: vk::Queue,
    pub queue_family: u32,
    pub memory_props: vk::PhysicalDeviceMemoryProperties,
    pub command_pool: vk::CommandPool,
    pub descriptor_pool: vk::DescriptorPool,
    pub set_layout: vk::DescriptorSetLayout,
    pub pipeline_layout: vk::PipelineLayout,
    pub render_pass: vk::RenderPass,
    pub pipe_tri: vk::Pipeline,
    pub pipe_wire: vk::Pipeline,
    pub pipe_line: vk::Pipeline,
    pub sampler: vk::Sampler,
    pub white_image: GpuImage,
    pub white_set: vk::DescriptorSet,
    pub ubo: GpuBuffer,
    pub depth_format: vk::Format,
    pub color_format: vk::Format,
}

impl Gpu {
    pub fn new(label: &str) -> Result<Self, String> {
        crate::log::write(&format!("Gpu::new starting ({label})"));
        unsafe {
            let entry = Entry::load().map_err(|e| format!("vulkan-1.dll: {e}"))?;
            let app_name = CString::new("nexus-vk").unwrap();
            let engine_name = CString::new("nexus-vk").unwrap();
            let app_info = vk::ApplicationInfo::default()
                .application_name(&app_name)
                .application_version(vk::make_api_version(0, 1, 0, 0))
                .engine_name(&engine_name)
                .engine_version(vk::make_api_version(0, 1, 0, 0))
                .api_version(vk::API_VERSION_1_1);

            let ext_names = [
                khr::surface::NAME.as_ptr(),
                khr::win32_surface::NAME.as_ptr(),
            ];
            let create_info = vk::InstanceCreateInfo::default()
                .application_info(&app_info)
                .enabled_extension_names(&ext_names);
            let instance = entry
                .create_instance(&create_info, None)
                .map_err(|e| format!("vkCreateInstance: {e}"))?;

            let surface_khr = khr::surface::Instance::new(&entry, &instance);
            let win32_khr = khr::win32_surface::Instance::new(&entry, &instance);

            let physical_devices = instance
                .enumerate_physical_devices()
                .map_err(|e| format!("enumerate devices: {e}"))?;
            if physical_devices.is_empty() {
                return Err("No Vulkan devices".into());
            }

            let mut best: Option<(vk::PhysicalDevice, u32, vk::PhysicalDeviceType)> = None;
            for pdev in physical_devices {
                let props = instance.get_physical_device_properties(pdev);
                let qprops = instance.get_physical_device_queue_family_properties(pdev);
                let Some(qidx) = qprops
                    .iter()
                    .position(|q| q.queue_flags.contains(vk::QueueFlags::GRAPHICS))
                else {
                    continue;
                };
                let ty = props.device_type;
                let better = match best {
                    None => true,
                    Some((_, _, prev)) => score(ty) > score(prev),
                };
                if better {
                    best = Some((pdev, qidx as u32, ty));
                }
            }
            let (physical, queue_family, _) =
                best.ok_or_else(|| "No graphics queue".to_string())?;

            let queue_prio = [1.0f32];
            let queue_info = vk::DeviceQueueCreateInfo::default()
                .queue_family_index(queue_family)
                .queue_priorities(&queue_prio);
            let dev_ext = [khr::swapchain::NAME.as_ptr()];
            let available = instance.get_physical_device_features(physical);
            let mut features = vk::PhysicalDeviceFeatures::default();
            let wire_ok = available.fill_mode_non_solid == vk::TRUE;
            if wire_ok {
                features.fill_mode_non_solid = vk::TRUE;
            }
            let device_info = vk::DeviceCreateInfo::default()
                .queue_create_infos(std::slice::from_ref(&queue_info))
                .enabled_extension_names(&dev_ext)
                .enabled_features(&features);
            let device = instance
                .create_device(physical, &device_info, None)
                .map_err(|e| format!("vkCreateDevice: {e}"))?;
            let queue = device.get_device_queue(queue_family, 0);
            let swapchain_khr = khr::swapchain::Device::new(&instance, &device);
            let memory_props = instance.get_physical_device_memory_properties(physical);

            let pool_info = vk::CommandPoolCreateInfo::default()
                .queue_family_index(queue_family)
                .flags(vk::CommandPoolCreateFlags::RESET_COMMAND_BUFFER);
            let command_pool = device
                .create_command_pool(&pool_info, None)
                .map_err(|e| e.to_string())?;

            let color_format = vk::Format::B8G8R8A8_UNORM;
            let depth_format = pick_depth_format(&instance, physical)?;

            let sampler_info = vk::SamplerCreateInfo::default()
                .mag_filter(vk::Filter::LINEAR)
                .min_filter(vk::Filter::LINEAR)
                .mipmap_mode(vk::SamplerMipmapMode::LINEAR)
                .address_mode_u(vk::SamplerAddressMode::REPEAT)
                .address_mode_v(vk::SamplerAddressMode::REPEAT)
                .address_mode_w(vk::SamplerAddressMode::REPEAT)
                .max_lod(1.0);
            let sampler = device
                .create_sampler(&sampler_info, None)
                .map_err(|e| e.to_string())?;

            let bindings = [
                vk::DescriptorSetLayoutBinding::default()
                    .binding(0)
                    .descriptor_type(vk::DescriptorType::UNIFORM_BUFFER)
                    .descriptor_count(1)
                    .stage_flags(vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT),
                vk::DescriptorSetLayoutBinding::default()
                    .binding(1)
                    .descriptor_type(vk::DescriptorType::SAMPLED_IMAGE)
                    .descriptor_count(1)
                    .stage_flags(vk::ShaderStageFlags::FRAGMENT),
                vk::DescriptorSetLayoutBinding::default()
                    .binding(2)
                    .descriptor_type(vk::DescriptorType::SAMPLER)
                    .descriptor_count(1)
                    .stage_flags(vk::ShaderStageFlags::FRAGMENT),
            ];
            let set_layout_info = vk::DescriptorSetLayoutCreateInfo::default().bindings(&bindings);
            let set_layout = device
                .create_descriptor_set_layout(&set_layout_info, None)
                .map_err(|e| e.to_string())?;

            let push_range = vk::PushConstantRange::default()
                .stage_flags(vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT)
                .offset(0)
                .size(mem::size_of::<PushConsts>() as u32);
            let layout_info = vk::PipelineLayoutCreateInfo::default()
                .set_layouts(std::slice::from_ref(&set_layout))
                .push_constant_ranges(std::slice::from_ref(&push_range));
            let pipeline_layout = device
                .create_pipeline_layout(&layout_info, None)
                .map_err(|e| e.to_string())?;

            let pool_sizes = [
                vk::DescriptorPoolSize {
                    ty: vk::DescriptorType::UNIFORM_BUFFER,
                    descriptor_count: 512,
                },
                vk::DescriptorPoolSize {
                    ty: vk::DescriptorType::SAMPLED_IMAGE,
                    descriptor_count: 512,
                },
                vk::DescriptorPoolSize {
                    ty: vk::DescriptorType::SAMPLER,
                    descriptor_count: 512,
                },
            ];
            let dpool_info = vk::DescriptorPoolCreateInfo::default()
                .flags(vk::DescriptorPoolCreateFlags::FREE_DESCRIPTOR_SET)
                .max_sets(512)
                .pool_sizes(&pool_sizes);
            let descriptor_pool = device
                .create_descriptor_pool(&dpool_info, None)
                .map_err(|e| e.to_string())?;

            let render_pass = create_render_pass(&device, color_format, depth_format)?;
            let (pipe_tri, pipe_wire, pipe_line) =
                create_pipelines(&device, pipeline_layout, render_pass, wire_ok)?;

            let mut gpu = Self {
                _entry: entry,
                instance,
                surface_khr,
                win32_khr,
                device,
                swapchain_khr,
                physical,
                queue,
                queue_family,
                memory_props,
                command_pool,
                descriptor_pool,
                set_layout,
                pipeline_layout,
                render_pass,
                pipe_tri,
                pipe_wire,
                pipe_line,
                sampler,
                white_image: GpuImage {
                    image: vk::Image::null(),
                    memory: vk::DeviceMemory::null(),
                    view: vk::ImageView::null(),
                },
                white_set: vk::DescriptorSet::null(),
                ubo: GpuBuffer {
                    buffer: vk::Buffer::null(),
                    memory: vk::DeviceMemory::null(),
                    size: 0,
                },
                depth_format,
                color_format,
            };

            gpu.ubo = gpu.create_buffer(
                256,
                vk::BufferUsageFlags::UNIFORM_BUFFER,
                vk::MemoryPropertyFlags::HOST_VISIBLE | vk::MemoryPropertyFlags::HOST_COHERENT,
            )?;
            gpu.white_image = gpu.create_texture_bgra(1, 1, 4, &WHITE_BGRA)?;
            gpu.white_set = gpu.alloc_set(gpu.white_image.view)?;
            crate::log::write(&format!("Gpu::new ok ({label})"));
            Ok(gpu)
        }
    }

    pub fn create_win32_surface(&self, hwnd: isize) -> Result<vk::SurfaceKHR, String> {
        #[cfg(windows)]
        unsafe {
            use windows::Win32::Foundation::HWND;
            use windows::Win32::UI::WindowsAndMessaging::{GetWindowLongPtrW, GWLP_HINSTANCE};
            let win = HWND(hwnd as *mut _);
            let mut hinstance = GetWindowLongPtrW(win, GWLP_HINSTANCE);
            if hinstance == 0 {
                use windows::Win32::System::LibraryLoader::GetModuleHandleW;
                hinstance = GetModuleHandleW(None).map_err(|e| e.message())?.0 as isize;
            }
            let info = vk::Win32SurfaceCreateInfoKHR::default()
                .hinstance(hinstance)
                .hwnd(hwnd);
            self.win32_khr
                .create_win32_surface(&info, None)
                .map_err(|e| format!("vkCreateWin32SurfaceKHR: {e}"))
        }
        #[cfg(not(windows))]
        {
            let _ = hwnd;
            Err("Win32 surfaces only".into())
        }
    }

    pub fn surface_supported(&self, surface: vk::SurfaceKHR) -> bool {
        unsafe {
            self.surface_khr
                .get_physical_device_surface_support(self.physical, self.queue_family, surface)
                .unwrap_or(false)
        }
    }

    pub fn find_memory(
        &self,
        type_filter: u32,
        flags: vk::MemoryPropertyFlags,
    ) -> Result<u32, String> {
        for i in 0..self.memory_props.memory_type_count {
            if type_filter & (1 << i) != 0
                && self.memory_props.memory_types[i as usize]
                    .property_flags
                    .contains(flags)
            {
                return Ok(i);
            }
        }
        Err("No compatible Vulkan memory type".into())
    }

    pub fn create_buffer(
        &self,
        size: vk::DeviceSize,
        usage: vk::BufferUsageFlags,
        mem_flags: vk::MemoryPropertyFlags,
    ) -> Result<GpuBuffer, String> {
        unsafe {
            let info = vk::BufferCreateInfo::default()
                .size(size.max(4))
                .usage(usage)
                .sharing_mode(vk::SharingMode::EXCLUSIVE);
            let buffer = self
                .device
                .create_buffer(&info, None)
                .map_err(|e| e.to_string())?;
            let req = self.device.get_buffer_memory_requirements(buffer);
            let ty = self.find_memory(req.memory_type_bits, mem_flags)?;
            let alloc = vk::MemoryAllocateInfo::default()
                .allocation_size(req.size)
                .memory_type_index(ty);
            let memory = self
                .device
                .allocate_memory(&alloc, None)
                .map_err(|e| e.to_string())?;
            self.device
                .bind_buffer_memory(buffer, memory, 0)
                .map_err(|e| e.to_string())?;
            Ok(GpuBuffer {
                buffer,
                memory,
                size: req.size,
            })
        }
    }

    pub fn write_buffer<T: Copy>(&self, buf: &GpuBuffer, data: &[T]) -> Result<(), String> {
        let bytes = mem::size_of_val(data);
        if bytes == 0 {
            return Ok(());
        }
        unsafe {
            let ptr = self
                .device
                .map_memory(buf.memory, 0, buf.size, vk::MemoryMapFlags::empty())
                .map_err(|e| e.to_string())?;
            std::ptr::copy_nonoverlapping(data.as_ptr() as *const u8, ptr as *mut u8, bytes);
            self.device.unmap_memory(buf.memory);
        }
        Ok(())
    }

    pub fn destroy_buffer(&self, buf: &GpuBuffer) {
        unsafe {
            if buf.buffer != vk::Buffer::null() {
                self.device.destroy_buffer(buf.buffer, None);
            }
            if buf.memory != vk::DeviceMemory::null() {
                self.device.free_memory(buf.memory, None);
            }
        }
    }

    pub fn destroy_image(&self, img: &GpuImage) {
        unsafe {
            if img.view != vk::ImageView::null() {
                self.device.destroy_image_view(img.view, None);
            }
            if img.image != vk::Image::null() {
                self.device.destroy_image(img.image, None);
            }
            if img.memory != vk::DeviceMemory::null() {
                self.device.free_memory(img.memory, None);
            }
        }
    }

    pub fn create_image_raw(
        &self,
        width: u32,
        height: u32,
        format: vk::Format,
        usage: vk::ImageUsageFlags,
        aspect: vk::ImageAspectFlags,
    ) -> Result<GpuImage, String> {
        unsafe {
            let info = vk::ImageCreateInfo::default()
                .image_type(vk::ImageType::TYPE_2D)
                .format(format)
                .extent(vk::Extent3D {
                    width: width.max(1),
                    height: height.max(1),
                    depth: 1,
                })
                .mip_levels(1)
                .array_layers(1)
                .samples(vk::SampleCountFlags::TYPE_1)
                .tiling(vk::ImageTiling::OPTIMAL)
                .usage(usage)
                .sharing_mode(vk::SharingMode::EXCLUSIVE)
                .initial_layout(vk::ImageLayout::UNDEFINED);
            let image = self
                .device
                .create_image(&info, None)
                .map_err(|e| e.to_string())?;
            let req = self.device.get_image_memory_requirements(image);
            let ty = self
                .find_memory(req.memory_type_bits, vk::MemoryPropertyFlags::DEVICE_LOCAL)
                .or_else(|_| {
                    self.find_memory(
                        req.memory_type_bits,
                        vk::MemoryPropertyFlags::HOST_VISIBLE
                            | vk::MemoryPropertyFlags::HOST_COHERENT,
                    )
                })?;
            let alloc = vk::MemoryAllocateInfo::default()
                .allocation_size(req.size)
                .memory_type_index(ty);
            let memory = self
                .device
                .allocate_memory(&alloc, None)
                .map_err(|e| e.to_string())?;
            self.device
                .bind_image_memory(image, memory, 0)
                .map_err(|e| e.to_string())?;
            let view_info = vk::ImageViewCreateInfo::default()
                .image(image)
                .view_type(vk::ImageViewType::TYPE_2D)
                .format(format)
                .subresource_range(vk::ImageSubresourceRange {
                    aspect_mask: aspect,
                    base_mip_level: 0,
                    level_count: 1,
                    base_array_layer: 0,
                    layer_count: 1,
                });
            let view = self
                .device
                .create_image_view(&view_info, None)
                .map_err(|e| e.to_string())?;
            Ok(GpuImage {
                image,
                memory,
                view,
            })
        }
    }

    pub fn create_texture_bgra(
        &self,
        width: u32,
        height: u32,
        stride: u32,
        pixels: &[u8],
    ) -> Result<GpuImage, String> {
        let uploaded = self.upload_sampled_images(&[(width, height, stride, pixels)])?;
        uploaded
            .into_iter()
            .next()
            .flatten()
            .ok_or_else(|| "texture upload failed".into())
    }

    /// One queue submit for every albedo, instead of wait-idle per image.
    fn upload_sampled_images(
        &self,
        srcs: &[(u32, u32, u32, &[u8])],
    ) -> Result<Vec<Option<GpuImage>>, String> {
        struct Pending {
            img: GpuImage,
            staging: GpuBuffer,
            width: u32,
            height: u32,
        }
        let mut pending: Vec<(usize, Pending)> = Vec::new();
        let mut out: Vec<Option<GpuImage>> = (0..srcs.len()).map(|_| None).collect();
        for (i, &(width, height, stride, pixels)) in srcs.iter().enumerate() {
            if pixels.is_empty() || width < 1 || height < 1 {
                continue;
            }
            let width = width.max(1);
            let height = height.max(1);
            let packed = tight_rgba(width, height, stride, pixels);
            let img = match self.create_image_raw(
                width,
                height,
                vk::Format::R8G8B8A8_UNORM,
                vk::ImageUsageFlags::TRANSFER_DST | vk::ImageUsageFlags::SAMPLED,
                vk::ImageAspectFlags::COLOR,
            ) {
                Ok(img) => img,
                Err(ex) => {
                    log::write(&format!("texture alloc failed: {ex}"));
                    continue;
                }
            };
            let staging = match self.create_buffer(
                packed.len() as u64,
                vk::BufferUsageFlags::TRANSFER_SRC,
                vk::MemoryPropertyFlags::HOST_VISIBLE | vk::MemoryPropertyFlags::HOST_COHERENT,
            ) {
                Ok(buf) => buf,
                Err(ex) => {
                    log::write(&format!("texture staging failed: {ex}"));
                    self.destroy_image(&img);
                    continue;
                }
            };
            if let Err(ex) = self.write_buffer(&staging, packed.as_ref()) {
                log::write(&format!("texture write failed: {ex}"));
                self.destroy_buffer(&staging);
                self.destroy_image(&img);
                continue;
            }
            pending.push((
                i,
                Pending {
                    img,
                    staging,
                    width,
                    height,
                },
            ));
        }
        if !pending.is_empty() {
            self.with_cmd(|dev, cmd| unsafe {
                for (_, p) in &pending {
                    cmd_image_barrier(
                        dev,
                        cmd,
                        p.img.image,
                        vk::ImageLayout::UNDEFINED,
                        vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                        vk::AccessFlags::empty(),
                        vk::AccessFlags::TRANSFER_WRITE,
                        vk::PipelineStageFlags::TOP_OF_PIPE,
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
                            width: p.width,
                            height: p.height,
                            depth: 1,
                        });
                    dev.cmd_copy_buffer_to_image(
                        cmd,
                        p.staging.buffer,
                        p.img.image,
                        vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                        &[region],
                    );
                    cmd_image_barrier(
                        dev,
                        cmd,
                        p.img.image,
                        vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                        vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
                        vk::AccessFlags::TRANSFER_WRITE,
                        vk::AccessFlags::SHADER_READ,
                        vk::PipelineStageFlags::TRANSFER,
                        vk::PipelineStageFlags::FRAGMENT_SHADER,
                        vk::ImageAspectFlags::COLOR,
                    );
                }
            })?;
        }
        for (i, p) in pending {
            self.destroy_buffer(&p.staging);
            out[i] = Some(p.img);
        }
        Ok(out)
    }

    pub fn alloc_set(&self, view: vk::ImageView) -> Result<vk::DescriptorSet, String> {
        unsafe {
            let alloc = vk::DescriptorSetAllocateInfo::default()
                .descriptor_pool(self.descriptor_pool)
                .set_layouts(std::slice::from_ref(&self.set_layout));
            let sets = self
                .device
                .allocate_descriptor_sets(&alloc)
                .map_err(|e| e.to_string())?;
            let set = sets[0];
            let buf_info = vk::DescriptorBufferInfo {
                buffer: self.ubo.buffer,
                offset: 0,
                range: mem::size_of::<MatricesUbo>() as u64,
            };
            let img_info = vk::DescriptorImageInfo {
                sampler: vk::Sampler::null(),
                image_view: view,
                image_layout: vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
            };
            let samp_info = vk::DescriptorImageInfo {
                sampler: self.sampler,
                image_view: vk::ImageView::null(),
                image_layout: vk::ImageLayout::UNDEFINED,
            };
            let writes = [
                vk::WriteDescriptorSet::default()
                    .dst_set(set)
                    .dst_binding(0)
                    .descriptor_type(vk::DescriptorType::UNIFORM_BUFFER)
                    .buffer_info(std::slice::from_ref(&buf_info)),
                vk::WriteDescriptorSet::default()
                    .dst_set(set)
                    .dst_binding(1)
                    .descriptor_type(vk::DescriptorType::SAMPLED_IMAGE)
                    .image_info(std::slice::from_ref(&img_info)),
                vk::WriteDescriptorSet::default()
                    .dst_set(set)
                    .dst_binding(2)
                    .descriptor_type(vk::DescriptorType::SAMPLER)
                    .image_info(std::slice::from_ref(&samp_info)),
            ];
            self.device.update_descriptor_sets(&writes, &[]);
            Ok(set)
        }
    }

    pub fn upload_mesh(&self, mesh: &MeshData) -> Result<GpuMesh, String> {
        if !mesh.has_geometry() {
            return Err("No mesh data".into());
        }
        let packed_tmp;
        let verts: &[Vertex] =
            if mesh.gpu_vertices.len() == mesh.vertex_count() && !mesh.gpu_vertices.is_empty() {
                &mesh.gpu_vertices
            } else {
                packed_tmp = pack_vertices(mesh);
                &packed_tmp
            };
        let vb = self.create_buffer(
            (verts.len() * mem::size_of::<Vertex>()) as u64,
            vk::BufferUsageFlags::VERTEX_BUFFER,
            vk::MemoryPropertyFlags::HOST_VISIBLE | vk::MemoryPropertyFlags::HOST_COHERENT,
        )?;
        self.write_buffer(&vb, verts)?;

        let idx_tmp: Vec<u32>;
        let idx: &[u32] = if !mesh.gpu_indices.is_empty() {
            &mesh.gpu_indices
        } else if !mesh.indices.is_empty() {
            idx_tmp = mesh.indices.iter().map(|i| *i as u32).collect();
            &idx_tmp
        } else {
            idx_tmp = (0..verts.len() as u32).collect();
            &idx_tmp
        };
        let index_count = idx.len() as u32;
        let ib = if index_count > 0 {
            let buf = self.create_buffer(
                (idx.len() * 4) as u64,
                vk::BufferUsageFlags::INDEX_BUFFER,
                vk::MemoryPropertyFlags::HOST_VISIBLE | vk::MemoryPropertyFlags::HOST_COHERENT,
            )?;
            self.write_buffer(&buf, idx)?;
            Some(buf)
        } else {
            None
        };

        let lines = build_helper_lines(mesh);
        let mut line_vb = None;
        let mut line_count = 0u32;
        if !lines.is_empty() {
            let buf = self.create_buffer(
                (lines.len() * mem::size_of::<Vertex>()) as u64,
                vk::BufferUsageFlags::VERTEX_BUFFER,
                vk::MemoryPropertyFlags::HOST_VISIBLE | vk::MemoryPropertyFlags::HOST_COHERENT,
            )?;
            self.write_buffer(&buf, &lines)?;
            line_count = lines.len() as u32;
            line_vb = Some(buf);
        }

        let textures = self.upload_mesh_textures(&mesh.textures);

        let parts = if mesh.parts.is_empty() {
            vec![MeshPart::new(0, index_count as i32)]
        } else {
            mesh.parts.clone()
        };

        Ok(GpuMesh {
            vb,
            ib,
            line_vb,
            index_count,
            line_count,
            parts,
            textures,
            radius: if mesh.radius > 1e-6 { mesh.radius } else { 1.0 },
        })
    }

    fn upload_mesh_textures(&self, srcs: &[MeshTexture]) -> Vec<Option<GpuTexture>> {
        if srcs.is_empty() {
            return Vec::new();
        }
        let refs: Vec<(u32, u32, u32, &[u8])> = srcs
            .iter()
            .map(|src| {
                (
                    src.width.max(0) as u32,
                    src.height.max(0) as u32,
                    src.stride.max(0) as u32,
                    src.rgba.as_slice(),
                )
            })
            .collect();
        let images = match self.upload_sampled_images(&refs) {
            Ok(v) => v,
            Err(ex) => {
                log::write(&format!("texture batch upload failed: {ex}"));
                return (0..srcs.len()).map(|_| None).collect();
            }
        };
        let mut textures = Vec::with_capacity(images.len());
        for image in images {
            let Some(image) = image else {
                textures.push(None);
                continue;
            };
            match self.alloc_set(image.view) {
                Ok(set) => textures.push(Some(GpuTexture { image, set })),
                Err(ex) => {
                    log::write(&format!("descriptor alloc failed: {ex}"));
                    self.destroy_image(&image);
                    textures.push(None);
                }
            }
        }
        textures
    }

    pub fn destroy_mesh(&self, mesh: &GpuMesh) {
        self.destroy_buffer(&mesh.vb);
        if let Some(ib) = &mesh.ib {
            self.destroy_buffer(ib);
        }
        if let Some(lb) = &mesh.line_vb {
            self.destroy_buffer(lb);
        }
        let mut sets = Vec::new();
        for tex in &mesh.textures {
            if let Some(tex) = tex {
                sets.push(tex.set);
                self.destroy_image(&tex.image);
            }
        }
        if !sets.is_empty() {
            unsafe {
                let _ = self
                    .device
                    .free_descriptor_sets(self.descriptor_pool, &sets);
            }
        }
    }

    pub fn write_ubo(&self, wvp: &[f32; 16], wv: &[f32; 16]) -> Result<(), String> {
        let data = MatricesUbo { wvp: *wvp, wv: *wv };
        self.write_buffer(&self.ubo, &[data])
    }

    pub fn with_cmd<F>(&self, f: F) -> Result<(), String>
    where
        F: FnOnce(&Device, vk::CommandBuffer),
    {
        unsafe {
            let alloc = vk::CommandBufferAllocateInfo::default()
                .command_pool(self.command_pool)
                .level(vk::CommandBufferLevel::PRIMARY)
                .command_buffer_count(1);
            let bufs = self
                .device
                .allocate_command_buffers(&alloc)
                .map_err(|e| e.to_string())?;
            let cmd = bufs[0];
            let begin = vk::CommandBufferBeginInfo::default()
                .flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT);
            self.device
                .begin_command_buffer(cmd, &begin)
                .map_err(|e| e.to_string())?;
            f(&self.device, cmd);
            self.device
                .end_command_buffer(cmd)
                .map_err(|e| e.to_string())?;
            let submit = vk::SubmitInfo::default().command_buffers(&bufs);
            self.device
                .queue_submit(self.queue, &[submit], vk::Fence::null())
                .map_err(|e| e.to_string())?;
            self.device
                .queue_wait_idle(self.queue)
                .map_err(|e| e.to_string())?;
            self.device.free_command_buffers(self.command_pool, &bufs);
            Ok(())
        }
    }

    pub fn alloc_cmd(&self) -> Result<vk::CommandBuffer, String> {
        unsafe {
            let alloc = vk::CommandBufferAllocateInfo::default()
                .command_pool(self.command_pool)
                .level(vk::CommandBufferLevel::PRIMARY)
                .command_buffer_count(1);
            let bufs = self
                .device
                .allocate_command_buffers(&alloc)
                .map_err(|e| e.to_string())?;
            Ok(bufs[0])
        }
    }
}

impl Drop for Gpu {
    fn drop(&mut self) {
        crate::log::write("Gpu dropped");
        unsafe {
            let _ = self.device.device_wait_idle();
            self.destroy_buffer(&self.ubo);
            self.destroy_image(&self.white_image);
            self.device.destroy_pipeline(self.pipe_tri, None);
            self.device.destroy_pipeline(self.pipe_wire, None);
            self.device.destroy_pipeline(self.pipe_line, None);
            self.device
                .destroy_pipeline_layout(self.pipeline_layout, None);
            self.device.destroy_render_pass(self.render_pass, None);
            self.device
                .destroy_descriptor_pool(self.descriptor_pool, None);
            self.device
                .destroy_descriptor_set_layout(self.set_layout, None);
            self.device.destroy_sampler(self.sampler, None);
            self.device.destroy_command_pool(self.command_pool, None);
            self.device.destroy_device(None);
            self.instance.destroy_instance(None);
        }
    }
}

fn score(ty: vk::PhysicalDeviceType) -> i32 {
    match ty {
        vk::PhysicalDeviceType::DISCRETE_GPU => 3,
        vk::PhysicalDeviceType::INTEGRATED_GPU => 2,
        vk::PhysicalDeviceType::VIRTUAL_GPU => 1,
        _ => 0,
    }
}

fn pick_depth_format(
    instance: &Instance,
    physical: vk::PhysicalDevice,
) -> Result<vk::Format, String> {
    for format in [
        vk::Format::D32_SFLOAT,
        vk::Format::D24_UNORM_S8_UINT,
        vk::Format::D16_UNORM,
    ] {
        let props = unsafe { instance.get_physical_device_format_properties(physical, format) };
        if props
            .optimal_tiling_features
            .contains(vk::FormatFeatureFlags::DEPTH_STENCIL_ATTACHMENT)
        {
            return Ok(format);
        }
    }
    Err("No depth format".into())
}

fn create_render_pass(
    device: &Device,
    color: vk::Format,
    depth: vk::Format,
) -> Result<vk::RenderPass, String> {
    let attachments = [
        vk::AttachmentDescription::default()
            .format(color)
            .samples(vk::SampleCountFlags::TYPE_1)
            .load_op(vk::AttachmentLoadOp::CLEAR)
            .store_op(vk::AttachmentStoreOp::STORE)
            .stencil_load_op(vk::AttachmentLoadOp::DONT_CARE)
            .stencil_store_op(vk::AttachmentStoreOp::DONT_CARE)
            .initial_layout(vk::ImageLayout::UNDEFINED)
            .final_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL),
        vk::AttachmentDescription::default()
            .format(depth)
            .samples(vk::SampleCountFlags::TYPE_1)
            .load_op(vk::AttachmentLoadOp::CLEAR)
            .store_op(vk::AttachmentStoreOp::DONT_CARE)
            .stencil_load_op(vk::AttachmentLoadOp::DONT_CARE)
            .stencil_store_op(vk::AttachmentStoreOp::DONT_CARE)
            .initial_layout(vk::ImageLayout::UNDEFINED)
            .final_layout(vk::ImageLayout::DEPTH_STENCIL_ATTACHMENT_OPTIMAL),
    ];
    let color_ref = vk::AttachmentReference {
        attachment: 0,
        layout: vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
    };
    let depth_ref = vk::AttachmentReference {
        attachment: 1,
        layout: vk::ImageLayout::DEPTH_STENCIL_ATTACHMENT_OPTIMAL,
    };
    let subpass = vk::SubpassDescription::default()
        .pipeline_bind_point(vk::PipelineBindPoint::GRAPHICS)
        .color_attachments(std::slice::from_ref(&color_ref))
        .depth_stencil_attachment(&depth_ref);
    let dep = vk::SubpassDependency::default()
        .src_subpass(vk::SUBPASS_EXTERNAL)
        .dst_subpass(0)
        .src_stage_mask(
            vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT
                | vk::PipelineStageFlags::EARLY_FRAGMENT_TESTS,
        )
        .dst_stage_mask(
            vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT
                | vk::PipelineStageFlags::EARLY_FRAGMENT_TESTS,
        )
        .dst_access_mask(
            vk::AccessFlags::COLOR_ATTACHMENT_WRITE
                | vk::AccessFlags::DEPTH_STENCIL_ATTACHMENT_WRITE,
        );
    let info = vk::RenderPassCreateInfo::default()
        .attachments(&attachments)
        .subpasses(std::slice::from_ref(&subpass))
        .dependencies(std::slice::from_ref(&dep));
    unsafe { device.create_render_pass(&info, None) }.map_err(|e| e.to_string())
}

fn create_pipelines(
    device: &Device,
    layout: vk::PipelineLayout,
    render_pass: vk::RenderPass,
    wire_ok: bool,
) -> Result<(vk::Pipeline, vk::Pipeline, vk::Pipeline), String> {
    let spv = load_spv();
    let shader_info = vk::ShaderModuleCreateInfo::default().code(&spv);
    let module = unsafe { device.create_shader_module(&shader_info, None) }
        .map_err(|e| format!("shader module: {e}"))?;
    let vs_name = CString::new("vs_main").unwrap();
    let fs_name = CString::new("fs_main").unwrap();
    let stages = [
        vk::PipelineShaderStageCreateInfo::default()
            .stage(vk::ShaderStageFlags::VERTEX)
            .module(module)
            .name(&vs_name),
        vk::PipelineShaderStageCreateInfo::default()
            .stage(vk::ShaderStageFlags::FRAGMENT)
            .module(module)
            .name(&fs_name),
    ];
    let binding = vk::VertexInputBindingDescription::default()
        .binding(0)
        .stride(mem::size_of::<Vertex>() as u32)
        .input_rate(vk::VertexInputRate::VERTEX);
    let attrs = [
        vk::VertexInputAttributeDescription {
            location: 0,
            binding: 0,
            format: vk::Format::R32G32B32_SFLOAT,
            offset: 0,
        },
        vk::VertexInputAttributeDescription {
            location: 1,
            binding: 0,
            format: vk::Format::R32G32B32_SFLOAT,
            offset: 12,
        },
        vk::VertexInputAttributeDescription {
            location: 2,
            binding: 0,
            format: vk::Format::R32G32_SFLOAT,
            offset: 24,
        },
    ];
    let vertex_input = vk::PipelineVertexInputStateCreateInfo::default()
        .vertex_binding_descriptions(std::slice::from_ref(&binding))
        .vertex_attribute_descriptions(&attrs);
    let viewport = vk::PipelineViewportStateCreateInfo::default()
        .viewport_count(1)
        .scissor_count(1);
    let raster_fill = vk::PipelineRasterizationStateCreateInfo::default()
        .polygon_mode(vk::PolygonMode::FILL)
        .cull_mode(vk::CullModeFlags::NONE)
        .front_face(vk::FrontFace::COUNTER_CLOCKWISE)
        .line_width(1.0);
    let raster_wire = vk::PipelineRasterizationStateCreateInfo::default()
        .polygon_mode(if wire_ok {
            vk::PolygonMode::LINE
        } else {
            vk::PolygonMode::FILL
        })
        .cull_mode(vk::CullModeFlags::NONE)
        .front_face(vk::FrontFace::COUNTER_CLOCKWISE)
        .line_width(1.0);
    let msaa = vk::PipelineMultisampleStateCreateInfo::default()
        .rasterization_samples(vk::SampleCountFlags::TYPE_1);
    let depth = vk::PipelineDepthStencilStateCreateInfo::default()
        .depth_test_enable(true)
        .depth_write_enable(true)
        .depth_compare_op(vk::CompareOp::LESS);
    let blend_att = vk::PipelineColorBlendAttachmentState::default()
        .color_write_mask(vk::ColorComponentFlags::RGBA);
    let blend = vk::PipelineColorBlendStateCreateInfo::default()
        .attachments(std::slice::from_ref(&blend_att));
    let dynamic_states = [vk::DynamicState::VIEWPORT, vk::DynamicState::SCISSOR];
    let dynamic = vk::PipelineDynamicStateCreateInfo::default().dynamic_states(&dynamic_states);

    let ia_tri = vk::PipelineInputAssemblyStateCreateInfo::default()
        .topology(vk::PrimitiveTopology::TRIANGLE_LIST);
    let ia_line = vk::PipelineInputAssemblyStateCreateInfo::default()
        .topology(vk::PrimitiveTopology::LINE_LIST);

    let info_tri = vk::GraphicsPipelineCreateInfo::default()
        .stages(&stages)
        .vertex_input_state(&vertex_input)
        .input_assembly_state(&ia_tri)
        .viewport_state(&viewport)
        .rasterization_state(&raster_fill)
        .multisample_state(&msaa)
        .depth_stencil_state(&depth)
        .color_blend_state(&blend)
        .dynamic_state(&dynamic)
        .layout(layout)
        .render_pass(render_pass)
        .subpass(0);
    let info_wire = vk::GraphicsPipelineCreateInfo::default()
        .stages(&stages)
        .vertex_input_state(&vertex_input)
        .input_assembly_state(&ia_tri)
        .viewport_state(&viewport)
        .rasterization_state(&raster_wire)
        .multisample_state(&msaa)
        .depth_stencil_state(&depth)
        .color_blend_state(&blend)
        .dynamic_state(&dynamic)
        .layout(layout)
        .render_pass(render_pass)
        .subpass(0);
    let info_line = vk::GraphicsPipelineCreateInfo::default()
        .stages(&stages)
        .vertex_input_state(&vertex_input)
        .input_assembly_state(&ia_line)
        .viewport_state(&viewport)
        .rasterization_state(&raster_fill)
        .multisample_state(&msaa)
        .depth_stencil_state(&depth)
        .color_blend_state(&blend)
        .dynamic_state(&dynamic)
        .layout(layout)
        .render_pass(render_pass)
        .subpass(0);
    let infos = [info_tri, info_wire, info_line];
    let pipes = unsafe {
        device
            .create_graphics_pipelines(vk::PipelineCache::null(), &infos, None)
            .map_err(|(_, e)| e.to_string())?
    };
    unsafe { device.destroy_shader_module(module, None) };
    Ok((pipes[0], pipes[1], pipes[2]))
}

fn load_spv() -> Vec<u32> {
    let bytes = include_bytes!(concat!(env!("OUT_DIR"), "/mesh.spv"));
    bytes
        .chunks_exact(4)
        .map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]]))
        .collect()
}

pub fn cmd_image_barrier(
    device: &Device,
    cmd: vk::CommandBuffer,
    image: vk::Image,
    old: vk::ImageLayout,
    new: vk::ImageLayout,
    src_access: vk::AccessFlags,
    dst_access: vk::AccessFlags,
    src_stage: vk::PipelineStageFlags,
    dst_stage: vk::PipelineStageFlags,
    aspect: vk::ImageAspectFlags,
) {
    let barrier = vk::ImageMemoryBarrier::default()
        .old_layout(old)
        .new_layout(new)
        .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
        .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
        .image(image)
        .subresource_range(vk::ImageSubresourceRange {
            aspect_mask: aspect,
            base_mip_level: 0,
            level_count: 1,
            base_array_layer: 0,
            layer_count: 1,
        })
        .src_access_mask(src_access)
        .dst_access_mask(dst_access);
    unsafe {
        device.cmd_pipeline_barrier(
            cmd,
            src_stage,
            dst_stage,
            vk::DependencyFlags::empty(),
            &[],
            &[],
            &[barrier],
        );
    }
}

fn tight_rgba(width: u32, height: u32, stride: u32, rgba: &[u8]) -> Cow<'_, [u8]> {
    let row = if stride > 0 { stride } else { width * 4 };
    let tight = width * 4;
    let needed = (height * tight) as usize;
    if row == tight && rgba.len() >= needed {
        Cow::Borrowed(&rgba[..needed])
    } else {
        let mut packed = Vec::with_capacity(needed);
        for y in 0..height as usize {
            let start = y * row as usize;
            let end = start + tight as usize;
            if end <= rgba.len() {
                packed.extend_from_slice(&rgba[start..end]);
            } else {
                packed.resize(packed.len() + tight as usize, 255);
            }
        }
        Cow::Owned(packed)
    }
}

fn pack_vertices(mesh: &MeshData) -> Vec<Vertex> {
    let vert_count = mesh.vertex_count();
    let cx = mesh.center_x;
    let cy = mesh.center_y;
    let cz = mesh.center_z;
    let has_n = mesh.normals.len() == mesh.positions.len();
    let has_uv = mesh.tex_coords.len() >= vert_count * 2;
    let mut verts = vec![Vertex::default(); vert_count];
    for i in 0..vert_count {
        verts[i].pos = [
            mesh.positions[i * 3] - cx,
            mesh.positions[i * 3 + 1] - cy,
            mesh.positions[i * 3 + 2] - cz,
        ];
        if has_n {
            verts[i].nrm = [
                mesh.normals[i * 3],
                mesh.normals[i * 3 + 1],
                mesh.normals[i * 3 + 2],
            ];
        } else {
            verts[i].nrm = [0.0, 1.0, 0.0];
        }
        if has_uv {
            verts[i].uv = [mesh.tex_coords[i * 2], mesh.tex_coords[i * 2 + 1]];
        }
    }
    verts
}

fn build_helper_lines(mesh: &MeshData) -> Vec<Vertex> {
    let mut list = Vec::with_capacity(256);
    let extent = (mesh.max_x - mesh.min_x)
        .max(mesh.max_z - mesh.min_z)
        .max(mesh.radius * 2.0);
    let half = (extent * 1.5).max(mesh.radius * 3.0) * 0.5;
    let y = mesh.min_y - mesh.center_y;
    let divs = 20i32;
    let step = (half * 2.0) / divs as f32;
    let minor = [0.12f32, 0.16, 0.23];
    let major = [0.23f32, 0.51, 0.96];
    for i in 0..=divs {
        let a = -half + i as f32 * step;
        let color = if i == divs / 2 { major } else { minor };
        add_line(&mut list, [-half, y, a], [half, y, a], color);
        add_line(&mut list, [a, y, -half], [a, y, half], color);
    }
    let len = (mesh.radius * 0.45).max(0.05);
    add_line(
        &mut list,
        [0.0, 0.0, 0.0],
        [len, 0.0, 0.0],
        [0.94, 0.27, 0.27],
    );
    add_line(
        &mut list,
        [0.0, 0.0, 0.0],
        [0.0, len, 0.0],
        [0.13, 0.77, 0.37],
    );
    add_line(
        &mut list,
        [0.0, 0.0, 0.0],
        [0.0, 0.0, len],
        [0.23, 0.51, 0.96],
    );
    list
}

fn add_line(list: &mut Vec<Vertex>, a: [f32; 3], b: [f32; 3], color: [f32; 3]) {
    list.push(Vertex {
        pos: a,
        nrm: color,
        uv: [0.0, 0.0],
    });
    list.push(Vertex {
        pos: b,
        nrm: color,
        uv: [0.0, 0.0],
    });
}
