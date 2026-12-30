//! The thin Vulkan layer: device, buffers, one command buffer, the two build
//! paths and a ray query pass.

use crate::mesh::*;
use crate::{Camera, GRID, HEIGHT, INSTANCES, WIDTH};
use ash::vk::TaggedStructure;
use ash::{Device, khr, nv, vk};

type Flags = vk::BuildAccelerationStructureFlagsKHR;

pub struct Buffer {
    pub handle: vk::Buffer,
    pub address: u64,
    pub ptr: *mut u8, // null unless host visible
}

pub struct Gpu {
    _entry: ash::Entry,
    instance: ash::Instance,
    pub physical: vk::PhysicalDevice,
    pub device: Device,
    queue: vk::Queue,
    cmd: vk::CommandBuffer,
    fence: vk::Fence,
    queries: vk::QueryPool,
    period_ns: f64,
    pub name: String,
    pub accel: khr::acceleration_structure::Device,
    pub clas: nv::cluster_acceleration_structure::Device,
    pub cluster_props: vk::PhysicalDeviceClusterAccelerationStructurePropertiesNV<'static>,
    pub scratch_align: u64,
}

pub fn align(v: u64, a: u64) -> u64 {
    v.div_ceil(a.max(1)) * a.max(1)
}

impl Gpu {
    pub unsafe fn new() -> Gpu {
        unsafe {
            let entry = ash::Entry::load().expect("vulkan-1.dll");
            let app = vk::ApplicationInfo::default().api_version(vk::API_VERSION_1_3);
            let instance = entry.create_instance(&vk::InstanceCreateInfo::default().application_info(&app), None).unwrap();
            let physical = instance.enumerate_physical_devices().unwrap()[0];

            let mut cluster_props = vk::PhysicalDeviceClusterAccelerationStructurePropertiesNV::default();
            let mut as_props = vk::PhysicalDeviceAccelerationStructurePropertiesKHR::default();
            let mut props = vk::PhysicalDeviceProperties2::default().push(&mut cluster_props).push(&mut as_props);
            instance.get_physical_device_properties2(physical, &mut props);
            let name = props.properties.device_name_as_c_str().unwrap().to_string_lossy().into_owned();
            let period_ns = props.properties.limits.timestamp_period as f64;
            let scratch_align = as_props.min_acceleration_structure_scratch_offset_alignment as u64;

            let family = instance
                .get_physical_device_queue_family_properties(physical)
                .iter()
                .position(|q| q.queue_flags.contains(vk::QueueFlags::GRAPHICS | vk::QueueFlags::COMPUTE))
                .unwrap() as u32;
            let priorities = [1.0];
            let queues = [vk::DeviceQueueCreateInfo::default().queue_family_index(family).queue_priorities(&priorities)];
            let extensions = [
                khr::acceleration_structure::NAME.as_ptr(),
                khr::deferred_host_operations::NAME.as_ptr(),
                khr::ray_query::NAME.as_ptr(),
                nv::cluster_acceleration_structure::NAME.as_ptr(),
            ];
            let mut f12 = vk::PhysicalDeviceVulkan12Features::default().buffer_device_address(true);
            let mut fas = vk::PhysicalDeviceAccelerationStructureFeaturesKHR::default().acceleration_structure(true);
            let mut frq = vk::PhysicalDeviceRayQueryFeaturesKHR::default().ray_query(true);
            let mut fcl = vk::PhysicalDeviceClusterAccelerationStructureFeaturesNV::default().cluster_acceleration_structure(true);
            let info = vk::DeviceCreateInfo::default()
                .queue_create_infos(&queues)
                .enabled_extension_names(&extensions)
                .push(&mut f12)
                .push(&mut fas)
                .push(&mut frq)
                .push(&mut fcl);
            let device = instance.create_device(physical, &info, None).unwrap();
            let queue = device.get_device_queue(family, 0);
            let pool = device
                .create_command_pool(
                    &vk::CommandPoolCreateInfo::default()
                        .queue_family_index(family)
                        .flags(vk::CommandPoolCreateFlags::RESET_COMMAND_BUFFER),
                    None,
                )
                .unwrap();
            let cmd = device
                .allocate_command_buffers(&vk::CommandBufferAllocateInfo::default().command_pool(pool).command_buffer_count(1))
                .unwrap()[0];
            let fence = device.create_fence(&vk::FenceCreateInfo::default(), None).unwrap();
            let queries = device
                .create_query_pool(&vk::QueryPoolCreateInfo::default().query_type(vk::QueryType::TIMESTAMP).query_count(8), None)
                .unwrap();
            let accel = khr::acceleration_structure::Device::load(&instance, &device);
            let clas = nv::cluster_acceleration_structure::Device::load(&instance, &device);
            let mut cluster_props: vk::PhysicalDeviceClusterAccelerationStructurePropertiesNV<'static> =
                std::mem::transmute(cluster_props);
            cluster_props.p_next = std::ptr::null_mut();
            Gpu {
                _entry: entry,
                instance,
                physical,
                device,
                queue,
                cmd,
                fence,
                queries,
                period_ns,
                name,
                accel,
                clas,
                cluster_props,
                scratch_align,
            }
        }
    }

    pub unsafe fn buffer(&self, size: u64, usage: vk::BufferUsageFlags, host: bool) -> Buffer {
        unsafe {
            let usage = usage | vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS;
            let handle = self.device.create_buffer(&vk::BufferCreateInfo::default().size(size.max(16)).usage(usage), None).unwrap();
            let req = self.device.get_buffer_memory_requirements(handle);
            let wanted = if host {
                vk::MemoryPropertyFlags::HOST_VISIBLE | vk::MemoryPropertyFlags::HOST_COHERENT
            } else {
                vk::MemoryPropertyFlags::DEVICE_LOCAL
            };
            let mem = self.instance.get_physical_device_memory_properties(self.physical);
            let index = (0..mem.memory_type_count)
                .find(|&i| req.memory_type_bits & (1 << i) != 0 && mem.memory_types[i as usize].property_flags.contains(wanted))
                .unwrap();
            let mut flags = vk::MemoryAllocateFlagsInfo::default().flags(vk::MemoryAllocateFlags::DEVICE_ADDRESS);
            let memory = self
                .device
                .allocate_memory(
                    &vk::MemoryAllocateInfo::default().allocation_size(req.size).memory_type_index(index).push(&mut flags),
                    None,
                )
                .expect("out of GPU memory");
            self.device.bind_buffer_memory(handle, memory, 0).unwrap();
            let address = self.device.get_buffer_device_address(&vk::BufferDeviceAddressInfo::default().buffer(handle));
            let ptr = if host {
                self.device.map_memory(memory, 0, vk::WHOLE_SIZE, vk::MemoryMapFlags::empty()).unwrap() as *mut u8
            } else {
                std::ptr::null_mut()
            };
            Buffer { handle, address, ptr }
        }
    }

    /// Host-visible copy of `data` (small enough here that staging is not needed
    /// for what is being measured).
    pub unsafe fn upload<T: Copy>(&self, data: &[T], usage: vk::BufferUsageFlags) -> Buffer {
        unsafe {
            let staging = self.buffer(size_of_val(data) as u64, vk::BufferUsageFlags::TRANSFER_SRC, true);
            std::ptr::copy_nonoverlapping(data.as_ptr() as *const u8, staging.ptr, size_of_val(data));
            let out = self.buffer(size_of_val(data) as u64, usage | vk::BufferUsageFlags::TRANSFER_DST, false);
            self.submit(|cmd| {
                let copy = [vk::BufferCopy::default().size(size_of_val(data) as u64)];
                self.device.cmd_copy_buffer(cmd, staging.handle, out.handle, &copy);
            });
            out
        }
    }

    pub unsafe fn submit(&self, record: impl FnOnce(vk::CommandBuffer)) {
        unsafe {
            let d = &self.device;
            d.begin_command_buffer(self.cmd, &vk::CommandBufferBeginInfo::default()).unwrap();
            record(self.cmd);
            self.barrier(self.cmd);
            d.end_command_buffer(self.cmd).unwrap();
            let cmds = [self.cmd];
            d.queue_submit(self.queue, &[vk::SubmitInfo::default().command_buffers(&cmds)], self.fence).unwrap();
            d.wait_for_fences(&[self.fence], true, u64::MAX).expect("device lost");
            d.reset_fences(&[self.fence]).unwrap();
        }
    }

    /// Like `submit`, returning the GPU timestamps (ms) written by `stamp(i)`.
    pub unsafe fn timed(&self, record: impl FnOnce(vk::CommandBuffer, &dyn Fn(u32))) -> [f64; 8] {
        unsafe {
            let mut used = 0u32;
            let used_ref = std::cell::Cell::new(0u32);
            self.submit(|cmd| {
                self.device.cmd_reset_query_pool(cmd, self.queries, 0, 8);
                record(cmd, &|i| {
                    self.device.cmd_write_timestamp(cmd, vk::PipelineStageFlags::BOTTOM_OF_PIPE, self.queries, i);
                    used_ref.set(used_ref.get().max(i + 1));
                });
            });
            used = used.max(used_ref.get());
            let mut raw = vec![0u64; used as usize];
            self.device
                .get_query_pool_results(self.queries, 0, &mut raw, vk::QueryResultFlags::TYPE_64 | vk::QueryResultFlags::WAIT)
                .unwrap();
            let mut out = [0.0; 8];
            for (o, r) in out.iter_mut().zip(raw) {
                *o = r as f64 * self.period_ns / 1e6;
            }
            out
        }
    }

    pub unsafe fn barrier(&self, cmd: vk::CommandBuffer) {
        let b = [vk::MemoryBarrier::default()
            .src_access_mask(vk::AccessFlags::MEMORY_WRITE)
            .dst_access_mask(vk::AccessFlags::MEMORY_READ | vk::AccessFlags::MEMORY_WRITE)];
        unsafe {
            self.device.cmd_pipeline_barrier(
                cmd,
                vk::PipelineStageFlags::ALL_COMMANDS,
                vk::PipelineStageFlags::ALL_COMMANDS,
                vk::DependencyFlags::empty(),
                &b,
                &[],
                &[],
            );
        }
    }

    unsafe fn structure(&self, ty: vk::AccelerationStructureTypeKHR, size: u64) -> (vk::AccelerationStructureKHR, u64) {
        unsafe {
            let buffer = self.buffer(size, vk::BufferUsageFlags::ACCELERATION_STRUCTURE_STORAGE_KHR, false);
            let info = vk::AccelerationStructureCreateInfoKHR::default().buffer(buffer.handle).size(size).ty(ty);
            let handle = self.accel.create_acceleration_structure(&info, None).unwrap();
            let address = self.accel.get_acceleration_structure_device_address(
                &vk::AccelerationStructureDeviceAddressInfoKHR::default().acceleration_structure(handle),
            );
            (handle, address)
        }
    }
}

// ---- Top level ----

pub struct Tlas {
    pub handle: vk::AccelerationStructureKHR,
    instances: Buffer,
    scratch: Buffer,
}

impl Tlas {
    unsafe fn new(g: &Gpu, blas: &[u64]) -> Tlas {
        unsafe {
            let list: Vec<vk::AccelerationStructureInstanceKHR> = blas
                .iter()
                .enumerate()
                .map(|(i, &address)| {
                    let (x, z) = ((i % GRID) as f32, (i / GRID) as f32);
                    let half = (GRID - 1) as f32 * 0.5;
                    let matrix = [1.0, 0.0, 0.0, (x - half) * 3.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, (z - half) * 3.0];
                    vk::AccelerationStructureInstanceKHR {
                        transform: vk::TransformMatrixKHR { matrix },
                        instance_custom_index_and_mask: vk::Packed24_8::new(i as u32, 0xff),
                        instance_shader_binding_table_record_offset_and_flags: vk::Packed24_8::new(0, 0),
                        acceleration_structure_reference: vk::AccelerationStructureReferenceKHR { device_handle: address },
                    }
                })
                .collect();
            let instances = g.buffer(size_of_val(&list[..]) as u64, vk::BufferUsageFlags::ACCELERATION_STRUCTURE_BUILD_INPUT_READ_ONLY_KHR, true);
            std::ptr::copy_nonoverlapping(list.as_ptr() as *const u8, instances.ptr, size_of_val(&list[..]));
            let geometry = [Self::geometry(instances.address)];
            let info = Self::info(&geometry);
            let mut sizes = vk::AccelerationStructureBuildSizesInfoKHR::default();
            g.accel.get_acceleration_structure_build_sizes(
                vk::AccelerationStructureBuildTypeKHR::DEVICE,
                &info,
                Some(&[INSTANCES as u32]),
                &mut sizes,
            );
            let (handle, _) = g.structure(vk::AccelerationStructureTypeKHR::TOP_LEVEL, sizes.acceleration_structure_size);
            let scratch = g.buffer(sizes.build_scratch_size + g.scratch_align, vk::BufferUsageFlags::STORAGE_BUFFER, false);
            Tlas { handle, instances, scratch }
        }
    }

    fn geometry(address: u64) -> vk::AccelerationStructureGeometryKHR<'static> {
        vk::AccelerationStructureGeometryKHR::default().geometry_type(vk::GeometryTypeKHR::INSTANCES).geometry(
            vk::AccelerationStructureGeometryDataKHR {
                instances: vk::AccelerationStructureGeometryInstancesDataKHR::default()
                    .data(vk::DeviceOrHostAddressConstKHR { device_address: address }),
            },
        )
    }

    fn info<'a>(geometry: &'a [vk::AccelerationStructureGeometryKHR<'a>]) -> vk::AccelerationStructureBuildGeometryInfoKHR<'a> {
        vk::AccelerationStructureBuildGeometryInfoKHR::default()
            .ty(vk::AccelerationStructureTypeKHR::TOP_LEVEL)
            .flags(Flags::PREFER_FAST_TRACE)
            .mode(vk::BuildAccelerationStructureModeKHR::BUILD)
            .geometries(geometry)
    }

    pub unsafe fn build(&self, g: &Gpu, cmd: vk::CommandBuffer) {
        let geometry = [Self::geometry(self.instances.address)];
        let info = Self::info(&geometry).dst_acceleration_structure(self.handle).scratch_data(vk::DeviceOrHostAddressKHR {
            device_address: align(self.scratch.address, g.scratch_align),
        });
        let range = [vk::AccelerationStructureBuildRangeInfoKHR::default().primitive_count(INSTANCES as u32)];
        unsafe { g.accel.cmd_build_acceleration_structures(cmd, &[info], &[Some(&range[..])]) }
    }
}

pub trait Path {
    /// Give these objects new bottom level structures at detail level `lod`.
    unsafe fn build(&mut self, g: &Gpu, cmd: vk::CommandBuffer, objects: &[usize], lod: usize);
    fn tlas(&self) -> &Tlas;
}

// ---- Classic: one BLAS per object, built from triangles ----

struct LodInput {
    vertices: u64,
    indices: u64,
    vertex_count: u32,
    triangles: u32,
}

pub struct Classic {
    flags: Flags,
    lods: Vec<LodInput>,
    blas: Vec<vk::AccelerationStructureKHR>,
    scratch: Buffer,
    scratch_step: u64,
    tlas: Tlas,
    pub slot_bytes: u64,
}

fn triangle_geometry(l: &LodInput) -> vk::AccelerationStructureGeometryKHR<'static> {
    let triangles = vk::AccelerationStructureGeometryTrianglesDataKHR::default()
        .vertex_format(vk::Format::R32G32B32_SFLOAT)
        .vertex_data(vk::DeviceOrHostAddressConstKHR { device_address: l.vertices })
        .vertex_stride(12)
        .max_vertex(l.vertex_count - 1)
        .index_type(vk::IndexType::UINT32)
        .index_data(vk::DeviceOrHostAddressConstKHR { device_address: l.indices });
    vk::AccelerationStructureGeometryKHR::default()
        .geometry_type(vk::GeometryTypeKHR::TRIANGLES)
        .flags(vk::GeometryFlagsKHR::OPAQUE)
        .geometry(vk::AccelerationStructureGeometryDataKHR { triangles })
}

impl Classic {
    pub unsafe fn new(g: &Gpu, lods: &[Lod], flags: Flags) -> Classic {
        unsafe {
            let lods: Vec<LodInput> = lods
                .iter()
                .map(|l| LodInput {
                    vertices: l.vertices.address,
                    indices: l.indices32.address,
                    vertex_count: (l.clusters * PATCH_VERTICES) as u32,
                    triangles: l.triangles() as u32,
                })
                .collect();
            // Each object's slot is sized for the finest level.
            let geometry = [triangle_geometry(&lods[0])];
            let info = vk::AccelerationStructureBuildGeometryInfoKHR::default()
                .ty(vk::AccelerationStructureTypeKHR::BOTTOM_LEVEL)
                .flags(flags)
                .geometries(&geometry);
            let mut sizes = vk::AccelerationStructureBuildSizesInfoKHR::default();
            g.accel.get_acceleration_structure_build_sizes(
                vk::AccelerationStructureBuildTypeKHR::DEVICE,
                &info,
                Some(&[lods[0].triangles]),
                &mut sizes,
            );
            let slot_bytes = align(sizes.acceleration_structure_size, 256);
            let (mut blas, mut addresses) = (Vec::new(), Vec::new());
            for _ in 0..INSTANCES {
                let (h, a) = g.structure(vk::AccelerationStructureTypeKHR::BOTTOM_LEVEL, slot_bytes);
                blas.push(h);
                addresses.push(a);
            }
            let scratch_step = align(sizes.build_scratch_size, g.scratch_align);
            // Room for 81 fine builds or 256 coarse ones at once.
            let scratch = g.buffer(scratch_step * 96 + g.scratch_align, vk::BufferUsageFlags::STORAGE_BUFFER, false);
            let tlas = Tlas::new(g, &addresses);
            Classic { flags, lods, blas, scratch, scratch_step, tlas, slot_bytes }
        }
    }
}

impl Path for Classic {
    unsafe fn build(&mut self, g: &Gpu, cmd: vk::CommandBuffer, objects: &[usize], lod: usize) {
        let l = &self.lods[lod];
        let geometry = [triangle_geometry(l)];
        // Coarser levels need less scratch, in proportion to their triangles.
        let step = align(self.scratch_step * l.triangles as u64 / self.lods[0].triangles as u64 + 65536, g.scratch_align)
            .min(self.scratch_step);
        let base = align(self.scratch.address, g.scratch_align);
        let infos: Vec<_> = objects
            .iter()
            .enumerate()
            .map(|(n, &o)| {
                vk::AccelerationStructureBuildGeometryInfoKHR::default()
                    .ty(vk::AccelerationStructureTypeKHR::BOTTOM_LEVEL)
                    .flags(self.flags)
                    .mode(vk::BuildAccelerationStructureModeKHR::BUILD)
                    .dst_acceleration_structure(self.blas[o])
                    .geometries(&geometry)
                    .scratch_data(vk::DeviceOrHostAddressKHR { device_address: base + n as u64 * step })
            })
            .collect();
        let range = [vk::AccelerationStructureBuildRangeInfoKHR::default().primitive_count(l.triangles)];
        let ranges: Vec<Option<&[vk::AccelerationStructureBuildRangeInfoKHR]>> = objects.iter().map(|_| Some(&range[..])).collect();
        unsafe { g.accel.cmd_build_acceleration_structures(cmd, &infos, &ranges) }
    }
    fn tlas(&self) -> &Tlas {
        &self.tlas
    }
}

// ---- Clusters: CLAS built once per level, objects rebuilt from references ----

pub struct Cluster {
    first: [usize; 4],
    count: [usize; 4],
    clas_addresses: Buffer,
    slots: Vec<u64>,
    infos: Buffer,
    destinations: Buffer,
    counter: Buffer,
    scratch: Buffer,
    stream_infos: Buffer,
    stream_data: Buffer,
    stream_addresses: Buffer,
    stream_scratch: Buffer,
    tlas: Tlas,
    pub slot_bytes: u64,
    pub clas_bytes: u64,
}

const STREAM_MAX: usize = 1536;

fn triangle_input(clusters: usize) -> vk::ClusterAccelerationStructureTriangleClusterInputNV<'static> {
    vk::ClusterAccelerationStructureTriangleClusterInputNV::default()
        .vertex_format(vk::Format::R32G32B32_SFLOAT)
        .max_geometry_index_value(0)
        .max_cluster_unique_geometry_count(1)
        .max_cluster_triangle_count(PATCH_TRIANGLES as u32)
        .max_cluster_vertex_count(PATCH_VERTICES as u32)
        .max_total_triangle_count((clusters * PATCH_TRIANGLES) as u32)
        .max_total_vertex_count((clusters * PATCH_VERTICES) as u32)
}

fn clas_input(tri: &mut vk::ClusterAccelerationStructureTriangleClusterInputNV<'static>, count: usize) -> vk::ClusterAccelerationStructureInputInfoNV<'static> {
    vk::ClusterAccelerationStructureInputInfoNV::default()
        .max_acceleration_structure_count(count as u32)
        .flags(Flags::PREFER_FAST_TRACE)
        .op_type(vk::ClusterAccelerationStructureOpTypeNV::BUILD_TRIANGLE_CLUSTER)
        .op_mode(vk::ClusterAccelerationStructureOpModeNV::IMPLICIT_DESTINATIONS)
        .op_input(vk::ClusterAccelerationStructureOpInputNV { p_triangle_clusters: tri })
}

fn blas_input(
    bottom: &mut vk::ClusterAccelerationStructureClustersBottomLevelInputNV<'static>,
    count: usize,
) -> vk::ClusterAccelerationStructureInputInfoNV<'static> {
    vk::ClusterAccelerationStructureInputInfoNV::default()
        .max_acceleration_structure_count(count as u32)
        .flags(Flags::PREFER_FAST_TRACE)
        .op_type(vk::ClusterAccelerationStructureOpTypeNV::BUILD_CLUSTERS_BOTTOM_LEVEL)
        .op_mode(vk::ClusterAccelerationStructureOpModeNV::EXPLICIT_DESTINATIONS)
        .op_input(vk::ClusterAccelerationStructureOpInputNV { p_clusters_bottom_level: bottom })
}

fn region(address: u64, stride: u64, count: usize) -> vk::StridedDeviceAddressRegionKHR {
    vk::StridedDeviceAddressRegionKHR { device_address: address, stride, size: stride * count as u64 }
}

fn cluster_info(lod: &Lod, cluster: usize) -> vk::ClusterAccelerationStructureBuildTriangleClusterInfoNV {
    let c = cluster % lod.clusters;
    vk::ClusterAccelerationStructureBuildTriangleClusterInfoNV {
        cluster_id: cluster as u32,
        cluster_flags: Default::default(),
        triangle_cluster_info_packed: vk::Packed9_9_6_4_4::new(
            PATCH_TRIANGLES as u32,
            PATCH_VERTICES as u32,
            0,
            vk::ClusterAccelerationStructureIndexFormatFlagsNV::TYPE_8BIT.as_raw(),
            0,
        ),
        base_geometry_index_and_geometry_flags: vk::ClusterAccelerationStructureGeometryIndexAndGeometryFlagsNV {
            geometry_index_and_geometry_flags: vk::Packed24_5_3::new(0, 0),
        },
        index_buffer_stride: 1,
        vertex_buffer_stride: 12,
        geometry_index_and_flags_buffer_stride: 0,
        opacity_micromap_index_buffer_stride: 0,
        index_buffer: lod.indices8.address,
        vertex_buffer: lod.vertices.address + (c * PATCH_VERTICES * 12) as u64,
        geometry_index_and_flags_buffer: 0,
        opacity_micromap_array: 0,
        opacity_micromap_index_buffer: 0,
    }
}

impl Cluster {
    pub unsafe fn new(g: &Gpu, lods: &[Lod]) -> Cluster {
        unsafe {
            let p = g.cluster_props;
            let storage = vk::BufferUsageFlags::STORAGE_BUFFER;
            let store = vk::BufferUsageFlags::ACCELERATION_STRUCTURE_STORAGE_KHR;
            let input = vk::BufferUsageFlags::ACCELERATION_STRUCTURE_BUILD_INPUT_READ_ONLY_KHR | storage;

            // 1. All clusters of all levels, built once.
            let (mut first, mut count, mut infos) = ([0; 4], [0; 4], Vec::new());
            for (l, lod) in lods.iter().enumerate() {
                first[l] = infos.len();
                count[l] = lod.clusters;
                for c in 0..lod.clusters {
                    infos.push(cluster_info(lod, c));
                }
            }
            let total = infos.len();
            let mut tri = triangle_input(total);
            let mut info = clas_input(&mut tri, total);
            let mut sizes = vk::AccelerationStructureBuildSizesInfoKHR::default();
            g.clas.get_cluster_acceleration_structure_build_sizes(&info, &mut sizes);
            let clas_bytes = sizes.acceleration_structure_size;
            let data = g.buffer(clas_bytes + p.cluster_byte_alignment as u64, store, false);
            let scratch0 = g.buffer(sizes.build_scratch_size + p.cluster_scratch_byte_alignment as u64, storage, false);
            let src = g.upload(&infos, input);
            let clas_addresses = g.buffer(total as u64 * 8, input, false);
            let n = g.upload(&[total as u32], input);
            info.op_mode = vk::ClusterAccelerationStructureOpModeNV::IMPLICIT_DESTINATIONS;
            let cmds = vk::ClusterAccelerationStructureCommandsInfoNV::default()
                .input(info)
                .dst_implicit_data(align(data.address, p.cluster_byte_alignment as u64))
                .scratch_data(align(scratch0.address, p.cluster_scratch_byte_alignment as u64))
                .dst_addresses_array(region(clas_addresses.address, 8, total))
                .src_infos_array(region(src.address, size_of_val(&infos[0]) as u64, total))
                .src_infos_count(n.address);
            g.submit(|cmd| g.clas.cmd_build_cluster_acceleration_structure_indirect(cmd, &cmds));

            // 2. One fixed slot per object, sized for the finest level.
            let mut bottom = vk::ClusterAccelerationStructureClustersBottomLevelInputNV::default()
                .max_total_cluster_count(count[0] as u32)
                .max_cluster_count_per_acceleration_structure(count[0] as u32);
            let one = blas_input(&mut bottom, 1);
            let mut sizes = vk::AccelerationStructureBuildSizesInfoKHR::default();
            g.clas.get_cluster_acceleration_structure_build_sizes(&one, &mut sizes);
            let slot_bytes = align(sizes.acceleration_structure_size, p.cluster_bottom_level_byte_alignment.max(256) as u64);
            let slab = g.buffer(slot_bytes * INSTANCES as u64 + 4096, store, false);
            let slots: Vec<u64> = (0..INSTANCES).map(|i| align(slab.address, 4096) + i as u64 * slot_bytes).collect();

            let mut bottom = vk::ClusterAccelerationStructureClustersBottomLevelInputNV::default()
                .max_total_cluster_count((count[0] * INSTANCES) as u32)
                .max_cluster_count_per_acceleration_structure(count[0] as u32);
            let many = blas_input(&mut bottom, INSTANCES);
            let mut sizes = vk::AccelerationStructureBuildSizesInfoKHR::default();
            g.clas.get_cluster_acceleration_structure_build_sizes(&many, &mut sizes);
            let scratch = g.buffer(sizes.build_scratch_size + p.cluster_scratch_byte_alignment as u64, storage, false);
            let infos_buf = g.buffer(INSTANCES as u64 * 16, input, true);
            let destinations = g.buffer(INSTANCES as u64 * 8, input, true);
            let counter = g.buffer(4, input, true);

            // 3. Room for streaming in new geometry.
            let stream: Vec<_> = (0..STREAM_MAX).map(|c| cluster_info(&lods[0], c)).collect();
            let stream_infos = g.upload(&stream, input);
            let mut tri = triangle_input(STREAM_MAX);
            let info = clas_input(&mut tri, STREAM_MAX);
            let mut sizes = vk::AccelerationStructureBuildSizesInfoKHR::default();
            g.clas.get_cluster_acceleration_structure_build_sizes(&info, &mut sizes);
            let stream_data = g.buffer(sizes.acceleration_structure_size + p.cluster_byte_alignment as u64, store, false);
            let stream_scratch = g.buffer(sizes.build_scratch_size + p.cluster_scratch_byte_alignment as u64, storage, false);
            let stream_addresses = g.buffer(STREAM_MAX as u64 * 8, input, false);

            let tlas = Tlas::new(g, &slots);
            Cluster {
                first,
                count,
                clas_addresses,
                slots,
                infos: infos_buf,
                destinations,
                counter,
                scratch,
                stream_infos,
                stream_data,
                stream_addresses,
                stream_scratch,
                tlas,
                slot_bytes,
                clas_bytes,
            }
        }
    }

    /// Build `n` clusters as if their geometry had just been streamed in.
    pub unsafe fn stream(&mut self, g: &Gpu, cmd: vk::CommandBuffer, _lod: &Lod, n: usize) {
        let p = g.cluster_props;
        let mut tri = triangle_input(n);
        let info = clas_input(&mut tri, n);
        unsafe {
            std::ptr::write_unaligned(self.counter.ptr as *mut u32, n as u32);
            let cmds = vk::ClusterAccelerationStructureCommandsInfoNV::default()
                .input(info)
                .dst_implicit_data(align(self.stream_data.address, p.cluster_byte_alignment as u64))
                .scratch_data(align(self.stream_scratch.address, p.cluster_scratch_byte_alignment as u64))
                .dst_addresses_array(region(self.stream_addresses.address, 8, n))
                .src_infos_array(region(
                    self.stream_infos.address,
                    size_of::<vk::ClusterAccelerationStructureBuildTriangleClusterInfoNV>() as u64,
                    n,
                ))
                .src_infos_count(self.counter.address);
            g.clas.cmd_build_cluster_acceleration_structure_indirect(cmd, &cmds);
        }
    }
}

impl Path for Cluster {
    unsafe fn build(&mut self, g: &Gpu, cmd: vk::CommandBuffer, objects: &[usize], lod: usize) {
        let k = objects.len();
        let clusters = self.count[lod];
        unsafe {
            for (n, &o) in objects.iter().enumerate() {
                let info = vk::ClusterAccelerationStructureBuildClustersBottomLevelInfoNV {
                    cluster_references_count: clusters as u32,
                    cluster_references_stride: 8,
                    cluster_references: self.clas_addresses.address + (self.first[lod] * 8) as u64,
                };
                std::ptr::write_unaligned((self.infos.ptr as *mut vk::ClusterAccelerationStructureBuildClustersBottomLevelInfoNV).add(n), info);
                std::ptr::write_unaligned((self.destinations.ptr as *mut u64).add(n), self.slots[o]);
            }
            std::ptr::write_unaligned(self.counter.ptr as *mut u32, k as u32);
            let mut bottom = vk::ClusterAccelerationStructureClustersBottomLevelInputNV::default()
                .max_total_cluster_count((clusters * k) as u32)
                .max_cluster_count_per_acceleration_structure(clusters as u32);
            let cmds = vk::ClusterAccelerationStructureCommandsInfoNV::default()
                .input(blas_input(&mut bottom, k))
                .scratch_data(align(self.scratch.address, g.cluster_props.cluster_scratch_byte_alignment as u64))
                .dst_addresses_array(region(self.destinations.address, 8, k))
                .src_infos_array(region(self.infos.address, 16, k))
                .src_infos_count(self.counter.address);
            g.clas.cmd_build_cluster_acceleration_structure_indirect(cmd, &cmds);
        }
    }
    fn tlas(&self) -> &Tlas {
        &self.tlas
    }
}

// ---- Ray query pass ----

pub struct Tracer {
    pipeline: vk::Pipeline,
    layout: vk::PipelineLayout,
    set: vk::DescriptorSet,
    stats: Buffer,
    readback: Buffer,
}

impl Tracer {
    pub unsafe fn new(g: &Gpu, spirv: &[u8]) -> Tracer {
        unsafe {
            let d = &g.device;
            let words: Vec<u32> = spirv.chunks_exact(4).map(|c| u32::from_le_bytes(c.try_into().unwrap())).collect();
            let module = d.create_shader_module(&vk::ShaderModuleCreateInfo::default().code(&words), None).unwrap();
            let binding = |i, ty| {
                vk::DescriptorSetLayoutBinding::default()
                    .binding(i)
                    .descriptor_type(ty)
                    .descriptor_count(1)
                    .stage_flags(vk::ShaderStageFlags::COMPUTE)
            };
            let bindings = [
                binding(0, vk::DescriptorType::ACCELERATION_STRUCTURE_KHR),
                binding(1, vk::DescriptorType::STORAGE_BUFFER),
            ];
            let set_layout = d.create_descriptor_set_layout(&vk::DescriptorSetLayoutCreateInfo::default().bindings(&bindings), None).unwrap();
            let set_layouts = [set_layout];
            let push = [vk::PushConstantRange::default().stage_flags(vk::ShaderStageFlags::COMPUTE).size(size_of::<Camera>() as u32)];
            let layout = d
                .create_pipeline_layout(&vk::PipelineLayoutCreateInfo::default().set_layouts(&set_layouts).push_constant_ranges(&push), None)
                .unwrap();
            let stage = vk::PipelineShaderStageCreateInfo::default().stage(vk::ShaderStageFlags::COMPUTE).module(module).name(c"main");
            let info = [vk::ComputePipelineCreateInfo::default().stage(stage).layout(layout)];
            let pipeline = d.create_compute_pipelines(vk::PipelineCache::null(), &info, None).unwrap()[0];
            let pool_sizes = [
                vk::DescriptorPoolSize::default().ty(vk::DescriptorType::ACCELERATION_STRUCTURE_KHR).descriptor_count(1),
                vk::DescriptorPoolSize::default().ty(vk::DescriptorType::STORAGE_BUFFER).descriptor_count(1),
            ];
            let pool = d.create_descriptor_pool(&vk::DescriptorPoolCreateInfo::default().max_sets(1).pool_sizes(&pool_sizes), None).unwrap();
            let set = d.allocate_descriptor_sets(&vk::DescriptorSetAllocateInfo::default().descriptor_pool(pool).set_layouts(&set_layouts)).unwrap()[0];
            let stats = g.buffer(16, vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::TRANSFER_SRC | vk::BufferUsageFlags::TRANSFER_DST, false);
            let readback = g.buffer(16, vk::BufferUsageFlags::TRANSFER_DST, true);
            let buffer = [vk::DescriptorBufferInfo::default().buffer(stats.handle).range(vk::WHOLE_SIZE)];
            let write = [vk::WriteDescriptorSet::default()
                .dst_set(set)
                .dst_binding(1)
                .descriptor_type(vk::DescriptorType::STORAGE_BUFFER)
                .buffer_info(&buffer)];
            d.update_descriptor_sets(&write, &[]);
            Tracer { pipeline, layout, set, stats, readback }
        }
    }

    /// Returns the GPU time and the shader's counters.
    pub unsafe fn trace(&self, g: &Gpu, tlas: &Tlas, camera: &Camera) -> (f64, [u32; 3]) {
        unsafe {
            let handles = [tlas.handle];
            let mut accel = vk::WriteDescriptorSetAccelerationStructureKHR::default().acceleration_structures(&handles);
            let mut write = vk::WriteDescriptorSet::default()
                .dst_set(self.set)
                .dst_binding(0)
                .descriptor_type(vk::DescriptorType::ACCELERATION_STRUCTURE_KHR)
                .push(&mut accel);
            write.descriptor_count = 1;
            g.device.update_descriptor_sets(&[write], &[]);
            g.submit(|cmd| g.device.cmd_fill_buffer(cmd, self.stats.handle, 0, 16, 0));
            let t = g.timed(|cmd, stamp| {
                let d = &g.device;
                d.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::COMPUTE, self.pipeline);
                d.cmd_bind_descriptor_sets(cmd, vk::PipelineBindPoint::COMPUTE, self.layout, 0, &[self.set], &[]);
                let bytes = std::slice::from_raw_parts(camera as *const Camera as *const u8, size_of::<Camera>());
                d.cmd_push_constants(cmd, self.layout, vk::ShaderStageFlags::COMPUTE, 0, bytes);
                stamp(0);
                d.cmd_dispatch(cmd, WIDTH.div_ceil(8), HEIGHT.div_ceil(8), 1);
                stamp(1);
            });
            g.submit(|cmd| g.device.cmd_copy_buffer(cmd, self.stats.handle, self.readback.handle, &[vk::BufferCopy::default().size(16)]));
            let s = self.readback.ptr as *const u32;
            (t[1] - t[0], [s.read_volatile(), s.add(1).read_volatile(), s.add(2).read_volatile()])
        }
    }
}
