//! Spike 4, Direct3D 12 from Rust: the twin of ../dx-cpp.
#![allow(unsafe_op_in_unsafe_fn, non_snake_case)]

mod nvapi;

use nvapi::*;
use std::cell::Cell;
use std::ffi::c_void;
use std::mem::ManuallyDrop;
use std::time::Instant;
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Graphics::Direct3D::{D3D_FEATURE_LEVEL_12_1, ID3DBlob};
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::System::Threading::{CreateEventW, INFINITE, WaitForSingleObject};
use windows::core::{Interface, PCWSTR};

const GRID: usize = 16;
const INSTANCES: usize = GRID * GRID;
const WIDTH: u32 = 1280;
const HEIGHT: u32 = 720;
const FRAMES: usize = 120;
const PATCH: usize = 8;
const PATCH_VERTICES: usize = (PATCH + 1) * (PATCH + 1);
const PATCH_TRIANGLES: usize = PATCH * PATCH * 2;
const STREAM_MAX: usize = 1536;
const LOD_PATCHES: [usize; 4] = [8, 4, 2, 1];

fn align_up(v: u64, a: u64) -> u64 {
    v.div_ceil(a) * a
}

struct Buffer {
    res: ID3D12Resource,
    address: u64,
    ptr: *mut u8,
}

/// Device: GPU only. Upload: CPU writes, GPU reads. Shared: CPU-visible system
/// memory that may also be used as a UAV. Readback: GPU writes, CPU reads.
#[derive(Clone, Copy, PartialEq)]
enum Memory {
    Device,
    Upload,
    Shared,
    Readback,
}

struct Gpu {
    device: ID3D12Device5,
    queue: ID3D12CommandQueue,
    allocator: ID3D12CommandAllocator,
    cmd: ID3D12GraphicsCommandList4,
    fence: ID3D12Fence,
    queries: ID3D12QueryHeap,
    query_readback: Option<Buffer>,
    event: HANDLE,
    fence_value: Cell<u64>,
    frequency: f64,
    name: String,
}

impl Gpu {
    unsafe fn new() -> Gpu {
        let factory: IDXGIFactory6 = CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0)).unwrap();
        let adapter: IDXGIAdapter1 = factory.EnumAdapterByGpuPreference(0, DXGI_GPU_PREFERENCE_HIGH_PERFORMANCE).unwrap();
        let desc = adapter.GetDesc1().unwrap();
        let name = String::from_utf16_lossy(&desc.Description).trim_end_matches('\0').to_string();
        let mut device: Option<ID3D12Device5> = None;
        D3D12CreateDevice(&adapter, D3D_FEATURE_LEVEL_12_1, &mut device).unwrap();
        let device = device.unwrap();
        enable_clusters(device.as_raw());

        let queue: ID3D12CommandQueue = device
            .CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC { Type: D3D12_COMMAND_LIST_TYPE_DIRECT, ..Default::default() })
            .unwrap();
        let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).unwrap();
        let cmd: ID3D12GraphicsCommandList4 = device
            .CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, None::<&ID3D12PipelineState>)
            .unwrap();
        cmd.Close().unwrap();
        let fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
        let event = CreateEventW(None, false, false, PCWSTR::null()).unwrap();
        let mut queries: Option<ID3D12QueryHeap> = None;
        device
            .CreateQueryHeap(&D3D12_QUERY_HEAP_DESC { Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP, Count: 8, NodeMask: 0 }, &mut queries)
            .unwrap();
        let frequency = queue.GetTimestampFrequency().unwrap() as f64;
        let mut g = Gpu {
            device,
            queue,
            allocator,
            cmd,
            fence,
            queries: queries.unwrap(),
            query_readback: None,
            event,
            fence_value: Cell::new(0),
            frequency,
            name,
        };
        g.query_readback = Some(g.buffer(64, Memory::Readback));
        g
    }

    unsafe fn buffer(&self, size: u64, memory: Memory) -> Buffer {
        self.resource(size, memory, D3D12_RESOURCE_STATE_COMMON)
    }

    unsafe fn structure(&self, size: u64) -> Buffer {
        self.resource(size, Memory::Device, D3D12_RESOURCE_STATE_RAYTRACING_ACCELERATION_STRUCTURE)
    }

    unsafe fn resource(&self, size: u64, memory: Memory, mut state: D3D12_RESOURCE_STATES) -> Buffer {
        let mut heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
        let mut flags = D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS;
        match memory {
            Memory::Device => {}
            Memory::Upload => {
                heap.Type = D3D12_HEAP_TYPE_UPLOAD;
                flags = D3D12_RESOURCE_FLAG_NONE;
                state = D3D12_RESOURCE_STATE_GENERIC_READ;
            }
            Memory::Shared => {
                heap.Type = D3D12_HEAP_TYPE_CUSTOM;
                heap.CPUPageProperty = D3D12_CPU_PAGE_PROPERTY_WRITE_COMBINE;
                heap.MemoryPoolPreference = D3D12_MEMORY_POOL_L0;
            }
            Memory::Readback => {
                heap.Type = D3D12_HEAP_TYPE_READBACK;
                flags = D3D12_RESOURCE_FLAG_NONE;
                state = D3D12_RESOURCE_STATE_COPY_DEST;
            }
        }
        let desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
            Width: align_up(size.max(16), 256),
            Height: 1,
            DepthOrArraySize: 1,
            MipLevels: 1,
            Format: DXGI_FORMAT_UNKNOWN,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
            Flags: flags,
            ..Default::default()
        };
        let mut res: Option<ID3D12Resource> = None;
        self.device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, state, None, &mut res).unwrap();
        let res = res.unwrap();
        let address = res.GetGPUVirtualAddress();
        let mut ptr: *mut c_void = std::ptr::null_mut();
        if memory != Memory::Device {
            res.Map(0, None, Some(&mut ptr)).unwrap();
        }
        Buffer { res, address, ptr: ptr.cast() }
    }

    unsafe fn upload<T: Copy>(&self, data: &[T]) -> Buffer {
        let bytes = size_of_val(data);
        let staging = self.buffer(bytes as u64, Memory::Upload);
        std::ptr::copy_nonoverlapping(data.as_ptr().cast::<u8>(), staging.ptr, bytes);
        let out = self.buffer(bytes as u64, Memory::Device);
        self.submit(|| self.cmd.CopyBufferRegion(&out.res, 0, &staging.res, 0, bytes as u64));
        out
    }

    unsafe fn barrier(&self) {
        let b = D3D12_RESOURCE_BARRIER { Type: D3D12_RESOURCE_BARRIER_TYPE_UAV, ..Default::default() };
        self.cmd.ResourceBarrier(&[b]);
    }

    unsafe fn submit(&self, record: impl FnOnce()) {
        self.allocator.Reset().unwrap();
        self.cmd.Reset(&self.allocator, None::<&ID3D12PipelineState>).unwrap();
        record();
        self.cmd.Close().unwrap();
        let list: ID3D12CommandList = self.cmd.cast().unwrap();
        self.queue.ExecuteCommandLists(&[Some(list)]);
        self.fence_value.set(self.fence_value.get() + 1);
        self.queue.Signal(&self.fence, self.fence_value.get()).unwrap();
        self.fence.SetEventOnCompletion(self.fence_value.get(), self.event).unwrap();
        WaitForSingleObject(self.event, INFINITE);
        self.device.GetDeviceRemovedReason().unwrap();
    }

    unsafe fn timed(&self, record: impl FnOnce(&dyn Fn(u32))) -> [f64; 8] {
        let used = Cell::new(0u32);
        let readback = self.query_readback.as_ref().unwrap();
        self.submit(|| {
            record(&|i| {
                self.cmd.EndQuery(&self.queries, D3D12_QUERY_TYPE_TIMESTAMP, i);
                used.set(used.get().max(i + 1));
            });
            self.cmd.ResolveQueryData(&self.queries, D3D12_QUERY_TYPE_TIMESTAMP, 0, used.get(), &readback.res, 0);
        });
        let mut out = [0.0; 8];
        for (i, slot) in out.iter_mut().enumerate().take(used.get() as usize) {
            *slot = readback.ptr.cast::<u64>().add(i).read_volatile() as f64 / self.frequency * 1e3;
        }
        out
    }
}

// ---- Geometry ----

fn triangle_wave(x: f32) -> f32 {
    let t = x - x.floor();
    (t * 4.0 - 2.0).abs() - 1.0
}

fn surface(face: usize, u: f32, v: f32) -> [f32; 3] {
    let p = match face {
        0 => [1.0, u, v],
        1 => [-1.0, v, u],
        2 => [v, 1.0, u],
        3 => [u, -1.0, v],
        4 => [u, v, 1.0],
        _ => [v, u, -1.0],
    };
    let l = (p[0] * p[0] + p[1] * p[1] + p[2] * p[2]).sqrt();
    let d = [p[0] / l, p[1] / l, p[2] / l];
    let r = 1.0 + 0.12 * triangle_wave(d[0] * 2.0) * triangle_wave(d[1] * 2.0) * triangle_wave(d[2] * 2.0);
    [d[0] * r, d[1] * r, d[2] * r]
}

struct Lod {
    clusters: usize,
    vertices: Buffer,
    indices32: Buffer,
    indices8: Buffer,
}

impl Lod {
    fn triangles(&self) -> usize {
        self.clusters * PATCH_TRIANGLES
    }

    unsafe fn upload(g: &Gpu, per_edge: usize) -> Lod {
        let mut vertices: Vec<[f32; 3]> = Vec::new();
        for face in 0..6 {
            for pv in 0..per_edge {
                for pu in 0..per_edge {
                    for j in 0..=PATCH {
                        for i in 0..=PATCH {
                            let at = |p: usize, k: usize| -1.0 + 2.0 * (p * PATCH + k) as f32 / (per_edge * PATCH) as f32;
                            vertices.push(surface(face, at(pu, i), at(pv, j)));
                        }
                    }
                }
            }
        }
        let mut pattern: Vec<u8> = Vec::new();
        for j in 0..PATCH {
            for i in 0..PATCH {
                let a = (j * (PATCH + 1) + i) as u8;
                let (b, c) = (a + 1, a + PATCH as u8 + 1);
                pattern.extend_from_slice(&[a, b, c, b, c + 1, c]);
            }
        }
        let clusters = 6 * per_edge * per_edge;
        let indices: Vec<u32> = (0..clusters)
            .flat_map(|c| pattern.iter().map(move |&i| (c * PATCH_VERTICES) as u32 + i as u32))
            .collect();
        Lod { clusters, vertices: g.upload(&vertices), indices32: g.upload(&indices), indices8: g.upload(&pattern) }
    }
}

// ---- Top level ----

struct Tlas {
    result: Buffer,
    instances: Buffer,
    scratch: Buffer,
}

fn tlas_inputs(data: u64) -> D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS {
    D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS {
        Type: D3D12_RAYTRACING_ACCELERATION_STRUCTURE_TYPE_TOP_LEVEL,
        Flags: D3D12_RAYTRACING_ACCELERATION_STRUCTURE_BUILD_FLAG_PREFER_FAST_TRACE,
        NumDescs: INSTANCES as u32,
        DescsLayout: D3D12_ELEMENTS_LAYOUT_ARRAY,
        Anonymous: D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS_0 { InstanceDescs: data },
    }
}

impl Tlas {
    unsafe fn new(g: &Gpu, blas: &[u64]) -> Tlas {
        let half = (GRID - 1) as f32 * 0.5;
        let list: Vec<D3D12_RAYTRACING_INSTANCE_DESC> = blas
            .iter()
            .enumerate()
            .map(|(i, &address)| {
                let (x, z) = ((i % GRID) as f32, (i / GRID) as f32);
                D3D12_RAYTRACING_INSTANCE_DESC {
                    Transform: [1.0, 0.0, 0.0, (x - half) * 3.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, (z - half) * 3.0],
                    _bitfield1: i as u32 | (0xff << 24),
                    _bitfield2: 0,
                    AccelerationStructure: address,
                }
            })
            .collect();
        let bytes = size_of_val(list.as_slice());
        let instances = g.buffer(bytes as u64, Memory::Upload);
        std::ptr::copy_nonoverlapping(list.as_ptr().cast::<u8>(), instances.ptr, bytes);
        let mut info = D3D12_RAYTRACING_ACCELERATION_STRUCTURE_PREBUILD_INFO::default();
        g.device.GetRaytracingAccelerationStructurePrebuildInfo(&tlas_inputs(instances.address), &mut info);
        Tlas {
            result: g.structure(info.ResultDataMaxSizeInBytes),
            scratch: g.buffer(info.ScratchDataSizeInBytes, Memory::Device),
            instances,
        }
    }

    unsafe fn build(&self, g: &Gpu) {
        let desc = D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_DESC {
            DestAccelerationStructureData: self.result.address,
            Inputs: tlas_inputs(self.instances.address),
            SourceAccelerationStructureData: 0,
            ScratchAccelerationStructureData: self.scratch.address,
        };
        g.cmd.BuildRaytracingAccelerationStructure(&desc, None);
    }
}

trait Path {
    fn tlas(&self) -> &Tlas;
    unsafe fn build(&mut self, g: &Gpu, objects: &[usize], lod: usize);
}

// ---- Classic ----

struct Classic<'a> {
    flags: D3D12_RAYTRACING_ACCELERATION_STRUCTURE_BUILD_FLAGS,
    lods: &'a [Lod],
    blas: Vec<Buffer>,
    scratch: Buffer,
    scratch_step: u64,
    slot_bytes: u64,
    tlas: Tlas,
}

fn geometry(l: &Lod) -> D3D12_RAYTRACING_GEOMETRY_DESC {
    D3D12_RAYTRACING_GEOMETRY_DESC {
        Type: D3D12_RAYTRACING_GEOMETRY_TYPE_TRIANGLES,
        Flags: D3D12_RAYTRACING_GEOMETRY_FLAG_OPAQUE,
        Anonymous: D3D12_RAYTRACING_GEOMETRY_DESC_0 {
            Triangles: D3D12_RAYTRACING_GEOMETRY_TRIANGLES_DESC {
                Transform3x4: 0,
                IndexFormat: DXGI_FORMAT_R32_UINT,
                VertexFormat: DXGI_FORMAT_R32G32B32_FLOAT,
                IndexCount: (l.triangles() * 3) as u32,
                VertexCount: (l.clusters * PATCH_VERTICES) as u32,
                IndexBuffer: l.indices32.address,
                VertexBuffer: D3D12_GPU_VIRTUAL_ADDRESS_AND_STRIDE { StartAddress: l.vertices.address, StrideInBytes: 12 },
            },
        },
    }
}

fn blas_build_inputs(
    flags: D3D12_RAYTRACING_ACCELERATION_STRUCTURE_BUILD_FLAGS,
    geo: &D3D12_RAYTRACING_GEOMETRY_DESC,
) -> D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS {
    D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS {
        Type: D3D12_RAYTRACING_ACCELERATION_STRUCTURE_TYPE_BOTTOM_LEVEL,
        Flags: flags,
        NumDescs: 1,
        DescsLayout: D3D12_ELEMENTS_LAYOUT_ARRAY,
        Anonymous: D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS_0 { pGeometryDescs: geo },
    }
}

impl<'a> Classic<'a> {
    unsafe fn new(g: &Gpu, lods: &'a [Lod], flags: D3D12_RAYTRACING_ACCELERATION_STRUCTURE_BUILD_FLAGS) -> Self {
        let geo = geometry(&lods[0]);
        let mut info = D3D12_RAYTRACING_ACCELERATION_STRUCTURE_PREBUILD_INFO::default();
        g.device.GetRaytracingAccelerationStructurePrebuildInfo(&blas_build_inputs(flags, &geo), &mut info);
        let slot_bytes = align_up(info.ResultDataMaxSizeInBytes, 256);
        let blas: Vec<Buffer> = (0..INSTANCES).map(|_| g.structure(slot_bytes)).collect();
        let addresses: Vec<u64> = blas.iter().map(|b| b.address).collect();
        let scratch_step = align_up(info.ScratchDataSizeInBytes, 256);
        Classic {
            flags,
            lods,
            scratch: g.buffer(scratch_step * 96, Memory::Device),
            scratch_step,
            slot_bytes,
            tlas: Tlas::new(g, &addresses),
            blas,
        }
    }
}

impl Path for Classic<'_> {
    fn tlas(&self) -> &Tlas {
        &self.tlas
    }

    unsafe fn build(&mut self, g: &Gpu, objects: &[usize], lod: usize) {
        let l = &self.lods[lod];
        let geo = geometry(l);
        let step = align_up(self.scratch_step * l.triangles() as u64 / self.lods[0].triangles() as u64 + 65536, 256).min(self.scratch_step);
        for (n, &object) in objects.iter().enumerate() {
            let desc = D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_DESC {
                DestAccelerationStructureData: self.blas[object].address,
                Inputs: blas_build_inputs(self.flags, &geo),
                SourceAccelerationStructureData: 0,
                ScratchAccelerationStructureData: self.scratch.address + n as u64 * step,
            };
            g.cmd.BuildRaytracingAccelerationStructure(&desc, None);
        }
    }
}

// ---- Clusters ----

fn triangle_inputs(clusters: usize) -> Inputs {
    let n = clusters as u32;
    Inputs {
        max_arg_count: n,
        flags: FLAG_FAST_TRACE,
        op_type: TYPE_CLAS_FROM_TRIANGLES,
        mode: MODE_IMPLICIT,
        desc: InputDesc {
            triangles: TrianglesDesc {
                vertex_format: DXGI_FORMAT_R32G32B32_FLOAT.0 as u32,
                max_geometry_index_value: 0,
                max_unique_geometry_count_per_arg: 1,
                max_triangle_count_per_arg: PATCH_TRIANGLES as u32,
                max_vertex_count_per_arg: PATCH_VERTICES as u32,
                max_total_triangle_count: n * PATCH_TRIANGLES as u32,
                max_total_vertex_count: n * PATCH_VERTICES as u32,
                min_position_truncate_bit_count: 0,
            },
        },
    }
}

fn blas_inputs(args: usize, total_clusters: usize, per_arg: usize) -> Inputs {
    Inputs {
        max_arg_count: args as u32,
        flags: FLAG_FAST_TRACE,
        op_type: TYPE_BLAS_FROM_CLAS,
        mode: MODE_EXPLICIT,
        desc: InputDesc {
            clas: ClasDesc { max_total_clas_count: total_clusters as u32, max_clas_count_per_arg: per_arg as u32 },
        },
    }
}

fn cluster_args(lod: &Lod, cluster: usize) -> TriangleArgs {
    TriangleArgs {
        cluster_id: cluster as u32,
        counts: PATCH_TRIANGLES as u32 | (PATCH_VERTICES as u32) << 9 | INDEX_8BIT << 24,
        index_buffer_stride: 1,
        vertex_buffer_stride: 12,
        index_buffer: lod.indices8.address,
        vertex_buffer: lod.vertices.address + ((cluster % lod.clusters) * PATCH_VERTICES * 12) as u64,
        ..Default::default()
    }
}

fn operation(inputs: Inputs) -> OperationDesc {
    OperationDesc {
        inputs,
        address_resolution_flags: 0,
        batch_result_data: 0,
        batch_scratch_data: 0,
        destination_address_array: AddressAndStride::default(),
        result_size_array: AddressAndStride::default(),
        indirect_arg_array: AddressAndStride::default(),
        indirect_arg_count: 0,
    }
}

struct Cluster {
    first: [usize; 4],
    count: [usize; 4],
    _clas_data: Buffer,
    clas_addresses: Buffer,
    _slab: Buffer,
    infos: Buffer,
    destinations: Buffer,
    counter: Buffer,
    scratch: Buffer,
    stream_infos: Buffer,
    stream_data: Buffer,
    stream_addresses: Buffer,
    stream_scratch: Buffer,
    slots: Vec<u64>,
    slot_bytes: u64,
    clas_bytes: u64,
    tlas: Tlas,
}

impl Cluster {
    unsafe fn new(g: &Gpu, lods: &[Lod]) -> Cluster {
        let device = g.device.as_raw();
        let (mut first, mut count) = ([0; 4], [0; 4]);
        let mut all: Vec<TriangleArgs> = Vec::new();
        for l in 0..4 {
            first[l] = all.len();
            count[l] = lods[l].clusters;
            all.extend((0..lods[l].clusters).map(|c| cluster_args(&lods[l], c)));
        }
        let total = all.len();
        let need = requirements(device, &triangle_inputs(total));
        let clas_bytes = need.result_data_max_size;
        let clas_data = g.structure(clas_bytes);
        let scratch0 = g.buffer(need.scratch_data_size, Memory::Device);
        let src = g.upload(&all);
        let clas_addresses = g.buffer(total as u64 * 8, Memory::Device);
        let n = g.upload(&[total as u32]);
        let mut desc = operation(triangle_inputs(total));
        desc.batch_result_data = clas_data.address;
        desc.batch_scratch_data = scratch0.address;
        desc.destination_address_array = AddressAndStride { start: clas_addresses.address, stride: 8 };
        desc.indirect_arg_array = AddressAndStride { start: src.address, stride: size_of::<TriangleArgs>() as u64 };
        desc.indirect_arg_count = n.address;
        g.submit(|| execute(g.cmd.as_raw(), &desc));

        let slot_bytes = align_up(requirements(device, &blas_inputs(1, count[0], count[0])).result_data_max_size, 256);
        let slab = g.structure(slot_bytes * INSTANCES as u64);
        let slots: Vec<u64> = (0..INSTANCES as u64).map(|i| slab.address + i * slot_bytes).collect();
        let scratch = g.buffer(
            requirements(device, &blas_inputs(INSTANCES, count[0] * INSTANCES, count[0])).scratch_data_size,
            Memory::Device,
        );
        let stream_args: Vec<TriangleArgs> = (0..STREAM_MAX).map(|c| cluster_args(&lods[0], c)).collect();
        let sneed = requirements(device, &triangle_inputs(STREAM_MAX));
        Cluster {
            first,
            count,
            _clas_data: clas_data,
            clas_addresses,
            _slab: slab,
            infos: g.buffer((INSTANCES * size_of::<ClusterArgs>()) as u64, Memory::Upload),
            destinations: g.buffer(INSTANCES as u64 * 8, Memory::Shared),
            counter: g.buffer(4, Memory::Upload),
            scratch,
            stream_infos: g.upload(&stream_args),
            stream_data: g.structure(sneed.result_data_max_size),
            stream_addresses: g.buffer(STREAM_MAX as u64 * 8, Memory::Device),
            stream_scratch: g.buffer(sneed.scratch_data_size, Memory::Device),
            tlas: Tlas::new(g, &slots),
            slots,
            slot_bytes,
            clas_bytes,
        }
    }

    unsafe fn stream(&self, g: &Gpu, n: usize) {
        self.counter.ptr.cast::<u32>().write_volatile(n as u32);
        let mut desc = operation(triangle_inputs(n));
        desc.batch_result_data = self.stream_data.address;
        desc.batch_scratch_data = self.stream_scratch.address;
        desc.destination_address_array = AddressAndStride { start: self.stream_addresses.address, stride: 8 };
        desc.indirect_arg_array = AddressAndStride { start: self.stream_infos.address, stride: size_of::<TriangleArgs>() as u64 };
        desc.indirect_arg_count = self.counter.address;
        execute(g.cmd.as_raw(), &desc);
    }
}

impl Path for Cluster {
    fn tlas(&self) -> &Tlas {
        &self.tlas
    }

    unsafe fn build(&mut self, g: &Gpu, objects: &[usize], lod: usize) {
        let (k, clusters) = (objects.len(), self.count[lod]);
        for (n, &object) in objects.iter().enumerate() {
            let args = ClusterArgs {
                cluster_count: clusters as u32,
                reserved: 0,
                cluster_vas: self.clas_addresses.address + self.first[lod] as u64 * 8,
            };
            self.infos.ptr.cast::<ClusterArgs>().add(n).write(args);
            self.destinations.ptr.cast::<u64>().add(n).write(self.slots[object]);
        }
        self.counter.ptr.cast::<u32>().write_volatile(k as u32);
        let mut desc = operation(blas_inputs(k, clusters * k, clusters));
        desc.batch_scratch_data = self.scratch.address;
        desc.destination_address_array = AddressAndStride { start: self.destinations.address, stride: 8 };
        desc.indirect_arg_array = AddressAndStride { start: self.infos.address, stride: size_of::<ClusterArgs>() as u64 };
        desc.indirect_arg_count = self.counter.address;
        execute(g.cmd.as_raw(), &desc);
    }
}

// ---- Ray query pass ----

#[repr(C)]
struct Camera {
    eye: [f32; 4],
    right: [f32; 4],
    up: [f32; 4],
    forward: [f32; 4],
    size: [u32; 4],
}

fn camera() -> Camera {
    let norm = |v: [f32; 3]| {
        let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        [v[0] / l, v[1] / l, v[2] / l]
    };
    let cross = |a: [f32; 3], b: [f32; 3]| [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
    let eye = [0.0f32, 22.0, -38.0];
    let f = norm([-eye[0], -eye[1], -eye[2]]);
    let r = norm(cross(f, [0.0, 1.0, 0.0]));
    let u = cross(r, f);
    let (tx, ty) = (0.7f32, 0.7 * HEIGHT as f32 / WIDTH as f32);
    Camera {
        eye: [eye[0], eye[1], eye[2], 0.0],
        right: [r[0] * tx, r[1] * tx, r[2] * tx, 0.0],
        up: [u[0] * ty, u[1] * ty, u[2] * ty, 0.0],
        forward: [f[0], f[1], f[2], 0.0],
        size: [WIDTH, HEIGHT, 0, 0],
    }
}

struct Tracer {
    root: ID3D12RootSignature,
    pipeline: ID3D12PipelineState,
    stats: Buffer,
    zeros: Buffer,
    readback: Buffer,
}

impl Tracer {
    unsafe fn new(g: &Gpu, dxil: &[u8]) -> Tracer {
        let params = [
            D3D12_ROOT_PARAMETER {
                ParameterType: D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS,
                Anonymous: D3D12_ROOT_PARAMETER_0 {
                    Constants: D3D12_ROOT_CONSTANTS { ShaderRegister: 0, RegisterSpace: 0, Num32BitValues: (size_of::<Camera>() / 4) as u32 },
                },
                ..Default::default()
            },
            D3D12_ROOT_PARAMETER { ParameterType: D3D12_ROOT_PARAMETER_TYPE_SRV, ..Default::default() },
            D3D12_ROOT_PARAMETER { ParameterType: D3D12_ROOT_PARAMETER_TYPE_UAV, ..Default::default() },
        ];
        let desc = D3D12_ROOT_SIGNATURE_DESC { NumParameters: 3, pParameters: params.as_ptr(), ..Default::default() };
        let mut blob: Option<ID3DBlob> = None;
        D3D12SerializeRootSignature(&desc, D3D_ROOT_SIGNATURE_VERSION_1, &mut blob, None).unwrap();
        let blob = blob.unwrap();
        let bytes = std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), blob.GetBufferSize());
        let root: ID3D12RootSignature = g.device.CreateRootSignature(0, bytes).unwrap();
        let pso = D3D12_COMPUTE_PIPELINE_STATE_DESC {
            // The desc borrows the root signature without taking a reference.
            pRootSignature: ManuallyDrop::new(std::mem::transmute_copy(&root)),
            CS: D3D12_SHADER_BYTECODE { pShaderBytecode: dxil.as_ptr().cast(), BytecodeLength: dxil.len() },
            ..Default::default()
        };
        let pipeline: ID3D12PipelineState = g.device.CreateComputePipelineState(&pso).unwrap();
        let zeros = g.buffer(16, Memory::Upload);
        std::ptr::write_bytes(zeros.ptr, 0, 16);
        Tracer { root, pipeline, stats: g.buffer(16, Memory::Device), zeros, readback: g.buffer(16, Memory::Readback) }
    }

    unsafe fn trace(&self, g: &Gpu, tlas: &Tlas) -> (f64, [u32; 3]) {
        g.submit(|| g.cmd.CopyBufferRegion(&self.stats.res, 0, &self.zeros.res, 0, 16));
        let cam = camera();
        let t = g.timed(|stamp| {
            g.cmd.SetComputeRootSignature(&self.root);
            g.cmd.SetPipelineState(&self.pipeline);
            g.cmd.SetComputeRoot32BitConstants(0, (size_of::<Camera>() / 4) as u32, (&raw const cam).cast(), 0);
            g.cmd.SetComputeRootShaderResourceView(1, tlas.result.address);
            g.cmd.SetComputeRootUnorderedAccessView(2, self.stats.address);
            stamp(0);
            g.cmd.Dispatch(WIDTH.div_ceil(8), HEIGHT.div_ceil(8), 1);
            stamp(1);
        });
        g.submit(|| g.cmd.CopyBufferRegion(&self.readback.res, 0, &self.stats.res, 0, 16));
        let s = self.readback.ptr.cast::<u32>();
        (t[1] - t[0], [s.read_volatile(), s.add(1).read_volatile(), s.add(2).read_volatile()])
    }
}

fn percentile(v: &mut [f64], p: f64) -> f64 {
    v.sort_by(f64::total_cmp);
    v[((v.len() - 1) as f64 * p) as usize]
}

fn main() {
    let dxil = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../shaders/trace.dxil")).expect("trace.dxil");
    unsafe {
        let g = Gpu::new();
        println!("device: {}", g.name);
        let lods: Vec<Lod> = LOD_PATCHES.iter().map(|&p| Lod::upload(&g, p)).collect();
        let tracer = Tracer::new(&g, &dxil);
        let mut classic_fast_build = Classic::new(&g, &lods, D3D12_RAYTRACING_ACCELERATION_STRUCTURE_BUILD_FLAG_PREFER_FAST_BUILD);
        let mut classic_fast_trace = Classic::new(&g, &lods, D3D12_RAYTRACING_ACCELERATION_STRUCTURE_BUILD_FLAG_PREFER_FAST_TRACE);
        let mut cluster = Cluster::new(&g, &lods);

        let all: Vec<usize> = (0..INSTANCES).collect();
        let configs: [(usize, usize); 6] = [(2, 0), (10, 0), (20, 0), (41, 0), (81, 0), (160, 2)];
        let modes: [(&str, &mut dyn Path); 3] = [
            ("classic fast-build", &mut classic_fast_build),
            ("classic fast-trace", &mut classic_fast_trace),
            ("cluster (CLAS)", &mut cluster),
        ];
        println!("mode,objects,lod,mtris_per_frame,blas_p50_ms,blas_p99_ms,tlas_p50_ms,total_p99_ms,cpu_record_p50_ms,trace_ms,hits,tsum,idsum");
        for (name, path) in modes {
            for &(k, lod) in &configs {
                for chunk in all.chunks(32) {
                    g.submit(|| path.build(&g, chunk, 1));
                }
                let (mut blas, mut tlas, mut total, mut record) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
                for frame in 0..FRAMES {
                    let changed: Vec<usize> = (0..k).map(|i| (frame * k + i) % INSTANCES).collect();
                    let mut cpu = 0.0;
                    let t = g.timed(|stamp| {
                        let start = Instant::now();
                        stamp(0);
                        path.build(&g, &changed, lod);
                        g.barrier();
                        stamp(1);
                        path.tlas().build(&g);
                        g.barrier();
                        stamp(2);
                        cpu = start.elapsed().as_secs_f64() * 1000.0;
                    });
                    if frame >= 10 {
                        blas.push(t[1] - t[0]);
                        tlas.push(t[2] - t[1]);
                        total.push(t[2] - t[0]);
                        record.push(cpu);
                    }
                }
                for chunk in all.chunks(32) {
                    g.submit(|| path.build(&g, chunk, 1));
                }
                let first: Vec<usize> = (0..k).map(|i| (i * INSTANCES) / k).collect();
                g.submit(|| path.build(&g, &first, lod));
                g.submit(|| path.tlas().build(&g));
                let (trace_ms, hits) = tracer.trace(&g, path.tlas());
                println!(
                    "{name},{k},{lod},{:.3},{:.3},{:.3},{:.3},{:.3},{:.3},{:.3},{},{},{}",
                    (k * lods[lod].triangles()) as f64 / 1e6,
                    percentile(&mut blas, 0.5),
                    percentile(&mut blas, 0.99),
                    percentile(&mut tlas, 0.5),
                    percentile(&mut total, 0.99),
                    percentile(&mut record, 0.5),
                    trace_ms,
                    hits[0],
                    hits[1],
                    hits[2]
                );
            }
        }
        println!("stream,clusters,ktris,clas_build_p50_ms,clas_build_p99_ms");
        for count in [96usize, 384, 1536] {
            let mut ms = Vec::new();
            for _ in 0..60 {
                let t = g.timed(|stamp| {
                    stamp(0);
                    cluster.stream(&g, count);
                    g.barrier();
                    stamp(1);
                });
                ms.push(t[1] - t[0]);
            }
            println!("stream,{count},{},{:.3},{:.3}", count * PATCH_TRIANGLES / 1000, percentile(&mut ms, 0.5), percentile(&mut ms, 0.99));
        }
        println!(
            "memory_mb: classic_slot={:.2} cluster_slot={:.2} clas_all_lods={:.2}",
            classic_fast_build.slot_bytes as f64 / 1e6,
            cluster.slot_bytes as f64 / 1e6,
            cluster.clas_bytes as f64 / 1e6
        );
    }
}
