//! The part of nvapi.h this spike needs, declared by hand. There is no Rust
//! binding for it; every struct carries its size in `version`, so a layout
//! mistake shows up as NVAPI_INCOMPATIBLE_STRUCT_VERSION.

use std::ffi::c_void;

pub const CAPS_CLUSTER_OPERATIONS: i32 = 3;
pub const ENABLE_CLUSTER_SUPPORT: u32 = 1 << 2;
pub const FLAG_FAST_TRACE: u32 = 1;
pub const TYPE_BLAS_FROM_CLAS: i32 = 1;
pub const TYPE_CLAS_FROM_TRIANGLES: i32 = 2;
pub const MODE_IMPLICIT: i32 = 0;
pub const MODE_EXPLICIT: i32 = 1;
pub const INDEX_8BIT: u32 = 1;

const fn version<T>(v: u32) -> u32 {
    size_of::<T>() as u32 | (v << 16)
}

#[repr(C)]
pub struct PipelineOptions {
    pub version: u32,
    pub flags: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct ClasDesc {
    pub max_total_clas_count: u32,
    pub max_clas_count_per_arg: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct TrianglesDesc {
    pub vertex_format: u32,
    pub max_geometry_index_value: u32,
    pub max_unique_geometry_count_per_arg: u32,
    pub max_triangle_count_per_arg: u32,
    pub max_vertex_count_per_arg: u32,
    pub max_total_triangle_count: u32,
    pub max_total_vertex_count: u32,
    pub min_position_truncate_bit_count: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub union InputDesc {
    pub clas: ClasDesc,
    pub triangles: TrianglesDesc,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Inputs {
    pub max_arg_count: u32,
    pub flags: u32,
    pub op_type: i32,
    pub mode: i32,
    pub desc: InputDesc,
}

#[repr(C)]
#[derive(Default)]
pub struct Requirements {
    pub result_data_max_size: u64,
    pub scratch_data_size: u64,
}

#[repr(C)]
struct RequirementsParams {
    version: u32,
    input: *const Inputs,
    info: *mut Requirements,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct AddressAndStride {
    pub start: u64,
    pub stride: u64,
}

#[repr(C)]
pub struct OperationDesc {
    pub inputs: Inputs,
    pub address_resolution_flags: u32,
    pub batch_result_data: u64,
    pub batch_scratch_data: u64,
    pub destination_address_array: AddressAndStride,
    pub result_size_array: AddressAndStride,
    pub indirect_arg_array: AddressAndStride,
    pub indirect_arg_count: u64,
}

#[repr(C)]
struct ExecuteParams {
    version: u32,
    desc: *const OperationDesc,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct TriangleArgs {
    pub cluster_id: u32,
    pub cluster_flags: u32,
    /// triangleCount:9, vertexCount:9, positionTruncateBitCount:6, indexFormat:4, ommIndexFormat:4
    pub counts: u32,
    pub base_geometry_index_and_flags: u32,
    pub index_buffer_stride: u16,
    pub vertex_buffer_stride: u16,
    pub geometry_index_stride: u16,
    pub omm_index_stride: u16,
    pub index_buffer: u64,
    pub vertex_buffer: u64,
    pub geometry_index_buffer: u64,
    pub omm_array: u64,
    pub omm_index_buffer: u64,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct ClusterArgs {
    pub cluster_count: u32,
    pub reserved: u32,
    pub cluster_vas: u64,
}

const _: () = assert!(size_of::<TriangleArgs>() == 64 && size_of::<ClusterArgs>() == 16 && size_of::<Inputs>() == 48);

unsafe extern "C" {
    fn NvAPI_Initialize() -> i32;
    fn NvAPI_D3D12_GetRaytracingCaps(device: *mut c_void, caps_type: i32, data: *mut c_void, size: usize) -> i32;
    fn NvAPI_D3D12_SetCreatePipelineStateOptions(device: *mut c_void, params: *const PipelineOptions) -> i32;
    fn NvAPI_D3D12_GetRaytracingMultiIndirectClusterOperationRequirementsInfo(device: *mut c_void, params: *const RequirementsParams) -> i32;
    fn NvAPI_D3D12_RaytracingExecuteMultiIndirectClusterOperation(list: *mut c_void, params: *const ExecuteParams) -> i32;
}

fn check(status: i32) {
    assert!(status == 0, "NVAPI status {status}");
}

pub unsafe fn enable_clusters(device: *mut c_void) {
    unsafe {
        check(NvAPI_Initialize());
        let mut caps = 0u32;
        check(NvAPI_D3D12_GetRaytracingCaps(device, CAPS_CLUSTER_OPERATIONS, (&raw mut caps).cast(), size_of::<u32>()));
        assert!(caps & 1 != 0, "cluster operations not supported");
        let options = PipelineOptions { version: version::<PipelineOptions>(1), flags: ENABLE_CLUSTER_SUPPORT };
        check(NvAPI_D3D12_SetCreatePipelineStateOptions(device, &options));
    }
}

pub unsafe fn requirements(device: *mut c_void, inputs: &Inputs) -> Requirements {
    let mut info = Requirements::default();
    let params = RequirementsParams { version: version::<RequirementsParams>(1), input: inputs, info: &mut info };
    unsafe { check(NvAPI_D3D12_GetRaytracingMultiIndirectClusterOperationRequirementsInfo(device, &params)) };
    info
}

pub unsafe fn execute(list: *mut c_void, desc: &OperationDesc) {
    let params = ExecuteParams { version: version::<ExecuteParams>(1), desc };
    unsafe { check(NvAPI_D3D12_RaytracingExecuteMultiIndirectClusterOperation(list, &params)) };
}
