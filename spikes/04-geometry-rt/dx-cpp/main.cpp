// Spike 4, Direct3D 12 from C++23. Same scene, changes and measurements as the
// Vulkan versions. Cluster geometry goes through NVAPI, which works on the
// retail driver.
#define WIN32_LEAN_AND_MEAN
#define NOMINMAX
#include <windows.h>
#include <d3d12.h>
#include <dxgi1_6.h>
#include <nvapi.h>
#include <wrl/client.h>

#include <algorithm>
#include <array>
#include <chrono>
#include <cmath>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <fstream>
#include <functional>
#include <span>
#include <string>
#include <vector>

using Microsoft::WRL::ComPtr;

constexpr uint32_t GRID = 16, INSTANCES = GRID * GRID, WIDTH = 1280, HEIGHT = 720, FRAMES = 120;
constexpr uint32_t PATCH = 8, PATCH_VERTICES = 81, PATCH_TRIANGLES = 128, STREAM_MAX = 1536;
constexpr std::array<uint32_t, 4> LOD_PATCHES{8, 4, 2, 1};

#define CHECK(x)                                                                          \
    do {                                                                                  \
        if (HRESULT r_ = (x); FAILED(r_)) {                                               \
            std::fprintf(stderr, "%s:%d HRESULT %08lx\n", __FILE__, __LINE__, ulong(r_)); \
            std::exit(1);                                                                 \
        }                                                                                 \
    } while (0)
#define NVCHECK(x)                                                                \
    do {                                                                          \
        if (NvAPI_Status r_ = (x); r_ != NVAPI_OK) {                              \
            std::fprintf(stderr, "%s:%d NVAPI %d\n", __FILE__, __LINE__, int(r_)); \
            std::exit(1);                                                         \
        }                                                                         \
    } while (0)
using ulong = unsigned long;

static uint64_t align_up(uint64_t v, uint64_t a) { return (v + a - 1) / a * a; }

struct Buffer {
    ComPtr<ID3D12Resource> res;
    D3D12_GPU_VIRTUAL_ADDRESS address{};
    std::byte* ptr{};
};

// Device: GPU only. Upload: CPU writes, GPU reads. Shared: CPU-visible system
// memory that may also be used as a UAV. Readback: GPU writes, CPU reads.
enum class Memory { Device, Upload, Shared, Readback };

struct Gpu {
    ComPtr<ID3D12Device5> device;
    ComPtr<ID3D12CommandQueue> queue;
    ComPtr<ID3D12CommandAllocator> allocator;
    ComPtr<ID3D12GraphicsCommandList4> cmd;
    ComPtr<ID3D12Fence> fence;
    ComPtr<ID3D12QueryHeap> queries;
    Buffer query_readback;
    HANDLE event{};
    mutable uint64_t fence_value{};
    double frequency{};
    std::string name;

    Gpu() {
        ComPtr<IDXGIFactory6> factory;
        CHECK(CreateDXGIFactory2(0, IID_PPV_ARGS(&factory)));
        ComPtr<IDXGIAdapter1> adapter;
        CHECK(factory->EnumAdapterByGpuPreference(0, DXGI_GPU_PREFERENCE_HIGH_PERFORMANCE, IID_PPV_ARGS(&adapter)));
        DXGI_ADAPTER_DESC1 desc;
        adapter->GetDesc1(&desc);
        for (const wchar_t* w = desc.Description; *w; ++w) name += char(*w);
        CHECK(D3D12CreateDevice(adapter.Get(), D3D_FEATURE_LEVEL_12_1, IID_PPV_ARGS(&device)));

        NVCHECK(NvAPI_Initialize());
        NVAPI_D3D12_RAYTRACING_CLUSTER_OPERATIONS_CAPS caps{};
        NVCHECK(NvAPI_D3D12_GetRaytracingCaps(device.Get(), NVAPI_D3D12_RAYTRACING_CAPS_TYPE_CLUSTER_OPERATIONS, &caps, sizeof caps));
        if (!(caps & NVAPI_D3D12_RAYTRACING_CLUSTER_OPERATIONS_CAP_STANDARD)) {
            std::fprintf(stderr, "cluster operations not supported\n");
            std::exit(1);
        }
        NVAPI_D3D12_SET_CREATE_PIPELINE_STATE_OPTIONS_PARAMS options{};
        options.version = NVAPI_D3D12_SET_CREATE_PIPELINE_STATE_OPTIONS_PARAMS_VER;
        options.flags = NVAPI_D3D12_PIPELINE_CREATION_STATE_FLAGS_ENABLE_CLUSTER_SUPPORT;
        NVCHECK(NvAPI_D3D12_SetCreatePipelineStateOptions(device.Get(), &options));

        D3D12_COMMAND_QUEUE_DESC qd{D3D12_COMMAND_LIST_TYPE_DIRECT};
        CHECK(device->CreateCommandQueue(&qd, IID_PPV_ARGS(&queue)));
        CHECK(device->CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT, IID_PPV_ARGS(&allocator)));
        CHECK(device->CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, allocator.Get(), nullptr, IID_PPV_ARGS(&cmd)));
        CHECK(cmd->Close());
        CHECK(device->CreateFence(0, D3D12_FENCE_FLAG_NONE, IID_PPV_ARGS(&fence)));
        event = CreateEventW(nullptr, FALSE, FALSE, nullptr);
        D3D12_QUERY_HEAP_DESC qh{D3D12_QUERY_HEAP_TYPE_TIMESTAMP, 8, 0};
        CHECK(device->CreateQueryHeap(&qh, IID_PPV_ARGS(&queries)));
        query_readback = buffer(64, Memory::Readback);
        uint64_t f;
        CHECK(queue->GetTimestampFrequency(&f));
        frequency = double(f);
    }

    Buffer buffer(uint64_t size, Memory memory, D3D12_RESOURCE_STATES state = D3D12_RESOURCE_STATE_COMMON) const {
        D3D12_HEAP_PROPERTIES heap{D3D12_HEAP_TYPE_DEFAULT};
        D3D12_RESOURCE_FLAGS flags = D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS;
        if (memory == Memory::Upload) {
            heap.Type = D3D12_HEAP_TYPE_UPLOAD;
            flags = D3D12_RESOURCE_FLAG_NONE;
            state = D3D12_RESOURCE_STATE_GENERIC_READ;
        } else if (memory == Memory::Shared) {
            heap = {D3D12_HEAP_TYPE_CUSTOM, D3D12_CPU_PAGE_PROPERTY_WRITE_COMBINE, D3D12_MEMORY_POOL_L0, 0, 0};
        } else if (memory == Memory::Readback) {
            heap.Type = D3D12_HEAP_TYPE_READBACK;
            flags = D3D12_RESOURCE_FLAG_NONE;
            state = D3D12_RESOURCE_STATE_COPY_DEST;
        }
        D3D12_RESOURCE_DESC rd{D3D12_RESOURCE_DIMENSION_BUFFER, 0, align_up(std::max<uint64_t>(size, 16), 256), 1, 1, 1,
                               DXGI_FORMAT_UNKNOWN, {1, 0}, D3D12_TEXTURE_LAYOUT_ROW_MAJOR, flags};
        Buffer out;
        CHECK(device->CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &rd, state, nullptr, IID_PPV_ARGS(&out.res)));
        out.address = out.res->GetGPUVirtualAddress();
        if (memory != Memory::Device) CHECK(out.res->Map(0, nullptr, reinterpret_cast<void**>(&out.ptr)));
        return out;
    }
    Buffer structure(uint64_t size) const { return buffer(size, Memory::Device, D3D12_RESOURCE_STATE_RAYTRACING_ACCELERATION_STRUCTURE); }

    template <class T> Buffer upload(std::span<const T> data) const {
        Buffer staging = buffer(data.size_bytes(), Memory::Upload);
        std::memcpy(staging.ptr, data.data(), data.size_bytes());
        Buffer out = buffer(data.size_bytes(), Memory::Device);
        submit([&] { cmd->CopyBufferRegion(out.res.Get(), 0, staging.res.Get(), 0, data.size_bytes()); });
        return out;
    }

    void barrier() const {
        D3D12_RESOURCE_BARRIER b{};
        b.Type = D3D12_RESOURCE_BARRIER_TYPE_UAV;
        cmd->ResourceBarrier(1, &b);
    }

    void submit(const std::function<void()>& record) const {
        CHECK(allocator->Reset());
        CHECK(cmd->Reset(allocator.Get(), nullptr));
        record();
        CHECK(cmd->Close());
        ID3D12CommandList* lists[] = {cmd.Get()};
        queue->ExecuteCommandLists(1, lists);
        CHECK(queue->Signal(fence.Get(), ++fence_value));
        CHECK(fence->SetEventOnCompletion(fence_value, event));
        WaitForSingleObject(event, INFINITE);
        CHECK(device->GetDeviceRemovedReason());
    }

    std::array<double, 8> timed(const std::function<void(const std::function<void(uint32_t)>&)>& record) const {
        uint32_t used = 0;
        submit([&] {
            record([&](uint32_t i) {
                cmd->EndQuery(queries.Get(), D3D12_QUERY_TYPE_TIMESTAMP, i);
                used = std::max(used, i + 1);
            });
            cmd->ResolveQueryData(queries.Get(), D3D12_QUERY_TYPE_TIMESTAMP, 0, used, query_readback.res.Get(), 0);
        });
        std::array<uint64_t, 8> raw{};
        std::memcpy(raw.data(), query_readback.ptr, used * 8);
        std::array<double, 8> out{};
        for (uint32_t i = 0; i < used; ++i) out[i] = double(raw[i]) / frequency * 1e3;
        return out;
    }
};

// ---- Geometry ----

static float triangle_wave(float x) {
    float t = x - std::floor(x);
    return std::fabs(t * 4.0f - 2.0f) - 1.0f;
}

static std::array<float, 3> surface(int face, float u, float v) {
    std::array<float, 3> p;
    switch (face) {
        case 0: p = {1, u, v}; break;
        case 1: p = {-1, v, u}; break;
        case 2: p = {v, 1, u}; break;
        case 3: p = {u, -1, v}; break;
        case 4: p = {u, v, 1}; break;
        default: p = {v, u, -1};
    }
    float l = std::sqrt(p[0] * p[0] + p[1] * p[1] + p[2] * p[2]);
    std::array<float, 3> d{p[0] / l, p[1] / l, p[2] / l};
    float r = 1.0f + 0.12f * triangle_wave(d[0] * 2.0f) * triangle_wave(d[1] * 2.0f) * triangle_wave(d[2] * 2.0f);
    return {d[0] * r, d[1] * r, d[2] * r};
}

struct Lod {
    uint32_t clusters;
    Buffer vertices, indices32, indices8;
    uint32_t triangles() const { return clusters * PATCH_TRIANGLES; }
};

static Lod make_lod(const Gpu& g, uint32_t per_edge) {
    std::vector<std::array<float, 3>> vertices;
    for (int face = 0; face < 6; ++face)
        for (uint32_t pv = 0; pv < per_edge; ++pv)
            for (uint32_t pu = 0; pu < per_edge; ++pu)
                for (uint32_t j = 0; j <= PATCH; ++j)
                    for (uint32_t i = 0; i <= PATCH; ++i) {
                        auto at = [&](uint32_t p, uint32_t k) { return -1.0f + 2.0f * float(p * PATCH + k) / float(per_edge * PATCH); };
                        vertices.push_back(surface(face, at(pu, i), at(pv, j)));
                    }
    std::vector<uint8_t> pattern;
    for (uint32_t j = 0; j < PATCH; ++j)
        for (uint32_t i = 0; i < PATCH; ++i) {
            uint8_t a = uint8_t(j * (PATCH + 1) + i), b = uint8_t(a + 1), c = uint8_t(a + PATCH + 1);
            for (uint8_t x : {a, b, c, b, uint8_t(c + 1), c}) pattern.push_back(x);
        }
    uint32_t clusters = 6 * per_edge * per_edge;
    std::vector<uint32_t> indices;
    for (uint32_t c = 0; c < clusters; ++c)
        for (uint8_t i : pattern) indices.push_back(c * PATCH_VERTICES + i);
    return {clusters, g.upload<std::array<float, 3>>(vertices), g.upload<uint32_t>(indices), g.upload<uint8_t>(pattern)};
}

// ---- Top level ----

struct Tlas {
    Buffer result, instances, scratch;

    static D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS inputs(D3D12_GPU_VIRTUAL_ADDRESS data) {
        D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS in{};
        in.Type = D3D12_RAYTRACING_ACCELERATION_STRUCTURE_TYPE_TOP_LEVEL;
        in.Flags = D3D12_RAYTRACING_ACCELERATION_STRUCTURE_BUILD_FLAG_PREFER_FAST_TRACE;
        in.NumDescs = INSTANCES;
        in.DescsLayout = D3D12_ELEMENTS_LAYOUT_ARRAY;
        in.InstanceDescs = data;
        return in;
    }
    void init(const Gpu& g, std::span<const D3D12_GPU_VIRTUAL_ADDRESS> blas) {
        std::vector<D3D12_RAYTRACING_INSTANCE_DESC> list(blas.size());
        for (uint32_t i = 0; i < blas.size(); ++i) {
            float x = float(i % GRID), z = float(i / GRID), half = float(GRID - 1) * 0.5f;
            list[i] = {.Transform = {{1, 0, 0, (x - half) * 3.0f}, {0, 1, 0, 0}, {0, 0, 1, (z - half) * 3.0f}},
                       .InstanceID = i, .InstanceMask = 0xff, .AccelerationStructure = blas[i]};
        }
        size_t bytes = list.size() * sizeof list[0];
        instances = g.buffer(bytes, Memory::Upload);
        std::memcpy(instances.ptr, list.data(), bytes);
        auto in = inputs(instances.address);
        D3D12_RAYTRACING_ACCELERATION_STRUCTURE_PREBUILD_INFO info{};
        g.device->GetRaytracingAccelerationStructurePrebuildInfo(&in, &info);
        result = g.structure(info.ResultDataMaxSizeInBytes);
        scratch = g.buffer(info.ScratchDataSizeInBytes, Memory::Device);
    }
    void build(const Gpu& g) const {
        D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_DESC d{};
        d.DestAccelerationStructureData = result.address;
        d.Inputs = inputs(instances.address);
        d.ScratchAccelerationStructureData = scratch.address;
        g.cmd->BuildRaytracingAccelerationStructure(&d, 0, nullptr);
    }
};

struct Path {
    Tlas tlas;
    virtual void build(const Gpu& g, std::span<const uint32_t> objects, uint32_t lod) = 0;
    virtual ~Path() = default;
};

// ---- Classic ----

struct Classic final : Path {
    D3D12_RAYTRACING_ACCELERATION_STRUCTURE_BUILD_FLAGS flags;
    const std::vector<Lod>& lods;
    std::vector<Buffer> blas;
    Buffer scratch;
    uint64_t scratch_step{}, slot_bytes{};

    static D3D12_RAYTRACING_GEOMETRY_DESC geometry(const Lod& l) {
        D3D12_RAYTRACING_GEOMETRY_DESC g{};
        g.Type = D3D12_RAYTRACING_GEOMETRY_TYPE_TRIANGLES;
        g.Flags = D3D12_RAYTRACING_GEOMETRY_FLAG_OPAQUE;
        g.Triangles.IndexFormat = DXGI_FORMAT_R32_UINT;
        g.Triangles.VertexFormat = DXGI_FORMAT_R32G32B32_FLOAT;
        g.Triangles.IndexCount = l.triangles() * 3;
        g.Triangles.VertexCount = l.clusters * PATCH_VERTICES;
        g.Triangles.IndexBuffer = l.indices32.address;
        g.Triangles.VertexBuffer = {l.vertices.address, 12};
        return g;
    }
    D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS inputs(const D3D12_RAYTRACING_GEOMETRY_DESC* geo) const {
        D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS in{};
        in.Type = D3D12_RAYTRACING_ACCELERATION_STRUCTURE_TYPE_BOTTOM_LEVEL;
        in.Flags = flags;
        in.NumDescs = 1;
        in.DescsLayout = D3D12_ELEMENTS_LAYOUT_ARRAY;
        in.pGeometryDescs = geo;
        return in;
    }
    Classic(const Gpu& g, const std::vector<Lod>& lods, D3D12_RAYTRACING_ACCELERATION_STRUCTURE_BUILD_FLAGS flags) : flags(flags), lods(lods) {
        auto geo = geometry(lods[0]);
        auto in = inputs(&geo);
        D3D12_RAYTRACING_ACCELERATION_STRUCTURE_PREBUILD_INFO info{};
        g.device->GetRaytracingAccelerationStructurePrebuildInfo(&in, &info);
        slot_bytes = align_up(info.ResultDataMaxSizeInBytes, 256);
        std::vector<D3D12_GPU_VIRTUAL_ADDRESS> addresses;
        for (uint32_t i = 0; i < INSTANCES; ++i) {
            blas.push_back(g.structure(slot_bytes));
            addresses.push_back(blas.back().address);
        }
        scratch_step = align_up(info.ScratchDataSizeInBytes, 256);
        scratch = g.buffer(scratch_step * 96, Memory::Device);
        tlas.init(g, addresses);
    }
    void build(const Gpu& g, std::span<const uint32_t> objects, uint32_t lod) override {
        const Lod& l = lods[lod];
        auto geo = geometry(l);
        uint64_t step = std::min(align_up(scratch_step * l.triangles() / lods[0].triangles() + 65536, 256), scratch_step);
        for (size_t n = 0; n < objects.size(); ++n) {
            D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_DESC d{};
            d.DestAccelerationStructureData = blas[objects[n]].address;
            d.Inputs = inputs(&geo);
            d.ScratchAccelerationStructureData = scratch.address + n * step;
            g.cmd->BuildRaytracingAccelerationStructure(&d, 0, nullptr);
        }
    }
};

// ---- Clusters ----

using ClusterInputs = NVAPI_D3D12_RAYTRACING_MULTI_INDIRECT_CLUSTER_OPERATION_INPUTS;
using TriangleArgs = NVAPI_D3D12_RAYTRACING_ACCELERATION_STRUCTURE_MULTI_INDIRECT_TRIANGLE_CLUSTER_ARGS;
using ClusterArgs = NVAPI_D3D12_RAYTRACING_ACCELERATION_STRUCTURE_MULTI_INDIRECT_CLUSTER_ARGS;

static ClusterInputs triangle_inputs(uint32_t clusters) {
    ClusterInputs in{};
    in.maxArgCount = clusters;
    in.flags = NVAPI_D3D12_RAYTRACING_MULTI_INDIRECT_CLUSTER_OPERATION_FLAG_FAST_TRACE;
    in.type = NVAPI_D3D12_RAYTRACING_MULTI_INDIRECT_CLUSTER_OPERATION_TYPE_BUILD_CLAS_FROM_TRIANGLES;
    in.mode = NVAPI_D3D12_RAYTRACING_MULTI_INDIRECT_CLUSTER_OPERATION_MODE_IMPLICIT_DESTINATIONS;
    in.trianglesDesc = {.vertexFormat = DXGI_FORMAT_R32G32B32_FLOAT, .maxGeometryIndexValue = 0, .maxUniqueGeometryCountPerArg = 1,
                        .maxTriangleCountPerArg = PATCH_TRIANGLES, .maxVertexCountPerArg = PATCH_VERTICES,
                        .maxTotalTriangleCount = clusters * PATCH_TRIANGLES, .maxTotalVertexCount = clusters * PATCH_VERTICES,
                        .minPositionTruncateBitCount = 0};
    return in;
}
static ClusterInputs blas_inputs(uint32_t args, uint32_t total_clusters, uint32_t per_arg) {
    ClusterInputs in{};
    in.maxArgCount = args;
    in.flags = NVAPI_D3D12_RAYTRACING_MULTI_INDIRECT_CLUSTER_OPERATION_FLAG_FAST_TRACE;
    in.type = NVAPI_D3D12_RAYTRACING_MULTI_INDIRECT_CLUSTER_OPERATION_TYPE_BUILD_BLAS_FROM_CLAS;
    in.mode = NVAPI_D3D12_RAYTRACING_MULTI_INDIRECT_CLUSTER_OPERATION_MODE_EXPLICIT_DESTINATIONS;
    in.clasDesc = {total_clusters, per_arg};
    return in;
}

static TriangleArgs cluster_args(const Lod& lod, uint32_t cluster) {
    TriangleArgs a{};
    a.clusterId = cluster;
    a.triangleCount = PATCH_TRIANGLES;
    a.vertexCount = PATCH_VERTICES;
    a.indexFormat = NVAPI_D3D12_RAYTRACING_MULTI_INDIRECT_CLUSTER_OPERATION_INDEX_FORMAT_8BIT;
    a.indexBufferStride = 1;
    a.vertexBufferStride = 12;
    a.indexBuffer = lod.indices8.address;
    a.vertexBuffer = lod.vertices.address + uint64_t(cluster % lod.clusters) * PATCH_VERTICES * 12;
    return a;
}

static NVAPI_D3D12_RAYTRACING_MULTI_INDIRECT_CLUSTER_OPERATION_REQUIREMENTS_INFO requirements(const Gpu& g, const ClusterInputs& in) {
    NVAPI_D3D12_RAYTRACING_MULTI_INDIRECT_CLUSTER_OPERATION_REQUIREMENTS_INFO info{};
    NVAPI_GET_RAYTRACING_MULTI_INDIRECT_CLUSTER_OPERATION_REQUIREMENTS_INFO_PARAMS p{};
    p.version = NVAPI_GET_RAYTRACING_MULTI_INDIRECT_CLUSTER_OPERATION_REQUIREMENTS_INFO_PARAMS_VER;
    p.pInput = &in;
    p.pInfo = &info;
    NVCHECK(NvAPI_D3D12_GetRaytracingMultiIndirectClusterOperationRequirementsInfo(g.device.Get(), &p));
    return info;
}

static void execute(const Gpu& g, const NVAPI_D3D12_RAYTRACING_MULTI_INDIRECT_CLUSTER_OPERATION_DESC& desc) {
    NVAPI_RAYTRACING_EXECUTE_MULTI_INDIRECT_CLUSTER_OPERATION_PARAMS p{};
    p.version = NVAPI_RAYTRACING_EXECUTE_MULTI_INDIRECT_CLUSTER_OPERATION_PARAMS_VER;
    p.pDesc = &desc;
    NVCHECK(NvAPI_D3D12_RaytracingExecuteMultiIndirectClusterOperation(g.cmd.Get(), &p));
}

struct Cluster final : Path {
    std::array<uint32_t, 4> first{}, count{};
    Buffer clas_data, clas_addresses, slab, infos, destinations, counter, scratch, stream_infos, stream_data, stream_addresses, stream_scratch;
    std::vector<D3D12_GPU_VIRTUAL_ADDRESS> slots;
    uint64_t slot_bytes{}, clas_bytes{};

    Cluster(const Gpu& g, const std::vector<Lod>& lods) {
        std::vector<TriangleArgs> all;
        for (int l = 0; l < 4; ++l) {
            first[l] = uint32_t(all.size());
            count[l] = lods[l].clusters;
            for (uint32_t c = 0; c < lods[l].clusters; ++c) all.push_back(cluster_args(lods[l], c));
        }
        uint32_t total = uint32_t(all.size());
        auto in = triangle_inputs(total);
        auto need = requirements(g, in);
        clas_bytes = need.resultDataMaxSizeInBytes;
        clas_data = g.structure(clas_bytes);
        Buffer scratch0 = g.buffer(need.scratchDataSizeInBytes, Memory::Device);
        Buffer src = g.upload<TriangleArgs>(all);
        clas_addresses = g.buffer(total * 8ull, Memory::Device);
        Buffer n = g.upload<uint32_t>(std::span<const uint32_t>(&total, 1));
        NVAPI_D3D12_RAYTRACING_MULTI_INDIRECT_CLUSTER_OPERATION_DESC desc{};
        desc.inputs = in;
        desc.batchResultData = clas_data.address;
        desc.batchScratchData = scratch0.address;
        desc.destinationAddressArray = {clas_addresses.address, 8};
        desc.indirectArgArray = {src.address, sizeof(TriangleArgs)};
        desc.indirectArgCount = n.address;
        g.submit([&] { execute(g, desc); });

        slot_bytes = align_up(requirements(g, blas_inputs(1, count[0], count[0])).resultDataMaxSizeInBytes, 256);
        slab = g.structure(slot_bytes * INSTANCES);
        for (uint32_t i = 0; i < INSTANCES; ++i) slots.push_back(slab.address + i * slot_bytes);
        scratch = g.buffer(requirements(g, blas_inputs(INSTANCES, count[0] * INSTANCES, count[0])).scratchDataSizeInBytes, Memory::Device);
        infos = g.buffer(INSTANCES * sizeof(ClusterArgs), Memory::Upload);
        destinations = g.buffer(INSTANCES * 8ull, Memory::Shared);
        counter = g.buffer(4, Memory::Upload);

        std::vector<TriangleArgs> stream_args;
        for (uint32_t c = 0; c < STREAM_MAX; ++c) stream_args.push_back(cluster_args(lods[0], c));
        stream_infos = g.upload<TriangleArgs>(stream_args);
        auto sneed = requirements(g, triangle_inputs(STREAM_MAX));
        stream_data = g.structure(sneed.resultDataMaxSizeInBytes);
        stream_scratch = g.buffer(sneed.scratchDataSizeInBytes, Memory::Device);
        stream_addresses = g.buffer(STREAM_MAX * 8ull, Memory::Device);
        tlas.init(g, slots);
    }

    void stream(const Gpu& g, uint32_t n) const {
        std::memcpy(counter.ptr, &n, 4);
        NVAPI_D3D12_RAYTRACING_MULTI_INDIRECT_CLUSTER_OPERATION_DESC desc{};
        desc.inputs = triangle_inputs(n);
        desc.batchResultData = stream_data.address;
        desc.batchScratchData = stream_scratch.address;
        desc.destinationAddressArray = {stream_addresses.address, 8};
        desc.indirectArgArray = {stream_infos.address, sizeof(TriangleArgs)};
        desc.indirectArgCount = counter.address;
        execute(g, desc);
    }

    void build(const Gpu& g, std::span<const uint32_t> objects, uint32_t lod) override {
        uint32_t k = uint32_t(objects.size()), clusters = count[lod];
        for (uint32_t n = 0; n < k; ++n) {
            ClusterArgs a{clusters, 0, clas_addresses.address + first[lod] * 8ull};
            std::memcpy(infos.ptr + n * sizeof a, &a, sizeof a);
            std::memcpy(destinations.ptr + n * 8, &slots[objects[n]], 8);
        }
        std::memcpy(counter.ptr, &k, 4);
        NVAPI_D3D12_RAYTRACING_MULTI_INDIRECT_CLUSTER_OPERATION_DESC desc{};
        desc.inputs = blas_inputs(k, clusters * k, clusters);
        desc.batchScratchData = scratch.address;
        desc.destinationAddressArray = {destinations.address, 8};
        desc.indirectArgArray = {infos.address, sizeof(ClusterArgs)};
        desc.indirectArgCount = counter.address;
        execute(g, desc);
    }
};

// ---- Ray query pass ----

struct Camera { float eye[4], right[4], up[4], forward[4]; uint32_t size[4]; };

static Camera camera() {
    auto norm = [](std::array<float, 3> v) {
        float l = std::sqrt(v[0] * v[0] + v[1] * v[1] + v[2] * v[2]);
        return std::array<float, 3>{v[0] / l, v[1] / l, v[2] / l};
    };
    auto cross = [](std::array<float, 3> a, std::array<float, 3> b) {
        return std::array<float, 3>{a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]};
    };
    std::array<float, 3> eye{0.0f, 22.0f, -38.0f};
    auto f = norm({-eye[0], -eye[1], -eye[2]});
    auto r = norm(cross(f, {0, 1, 0}));
    auto u = cross(r, f);
    float tx = 0.7f, ty = 0.7f * float(HEIGHT) / float(WIDTH);
    return {{eye[0], eye[1], eye[2], 0}, {r[0] * tx, r[1] * tx, r[2] * tx, 0}, {u[0] * ty, u[1] * ty, u[2] * ty, 0},
            {f[0], f[1], f[2], 0}, {WIDTH, HEIGHT, 0, 0}};
}

struct Tracer {
    ComPtr<ID3D12RootSignature> root;
    ComPtr<ID3D12PipelineState> pipeline;
    Buffer stats, zeros, readback;

    Tracer(const Gpu& g, const std::vector<char>& dxil) {
        D3D12_ROOT_PARAMETER params[3]{};
        params[0].ParameterType = D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS;
        params[0].Constants = {0, 0, sizeof(Camera) / 4};
        params[1].ParameterType = D3D12_ROOT_PARAMETER_TYPE_SRV;
        params[2].ParameterType = D3D12_ROOT_PARAMETER_TYPE_UAV;
        D3D12_ROOT_SIGNATURE_DESC rsd{3, params};
        ComPtr<ID3DBlob> blob, error;
        CHECK(D3D12SerializeRootSignature(&rsd, D3D_ROOT_SIGNATURE_VERSION_1, &blob, &error));
        CHECK(g.device->CreateRootSignature(0, blob->GetBufferPointer(), blob->GetBufferSize(), IID_PPV_ARGS(&root)));
        D3D12_COMPUTE_PIPELINE_STATE_DESC pd{};
        pd.pRootSignature = root.Get();
        pd.CS = {dxil.data(), dxil.size()};
        CHECK(g.device->CreateComputePipelineState(&pd, IID_PPV_ARGS(&pipeline)));
        stats = g.buffer(16, Memory::Device);
        zeros = g.buffer(16, Memory::Upload);
        std::memset(zeros.ptr, 0, 16);
        readback = g.buffer(16, Memory::Readback);
    }

    std::pair<double, std::array<uint32_t, 3>> trace(const Gpu& g, const Tlas& tlas) const {
        g.submit([&] { g.cmd->CopyBufferRegion(stats.res.Get(), 0, zeros.res.Get(), 0, 16); });
        Camera cam = camera();
        auto t = g.timed([&](const auto& stamp) {
            g.cmd->SetComputeRootSignature(root.Get());
            g.cmd->SetPipelineState(pipeline.Get());
            g.cmd->SetComputeRoot32BitConstants(0, sizeof cam / 4, &cam, 0);
            g.cmd->SetComputeRootShaderResourceView(1, tlas.result.address);
            g.cmd->SetComputeRootUnorderedAccessView(2, stats.address);
            stamp(0);
            g.cmd->Dispatch((WIDTH + 7) / 8, (HEIGHT + 7) / 8, 1);
            stamp(1);
        });
        g.submit([&] { g.cmd->CopyBufferRegion(readback.res.Get(), 0, stats.res.Get(), 0, 16); });
        std::array<uint32_t, 3> s;
        std::memcpy(s.data(), readback.ptr, 12);
        return {t[1] - t[0], s};
    }
};

static double percentile(std::vector<double>& v, double p) {
    std::sort(v.begin(), v.end());
    return v[size_t(double(v.size() - 1) * p)];
}

int main(int argc, char** argv) {
    std::ifstream file(argc > 1 ? argv[1] : "../shaders/trace.dxil", std::ios::binary | std::ios::ate);
    if (!file) return std::fprintf(stderr, "trace.dxil not found\n"), 1;
    std::vector<char> dxil(static_cast<size_t>(file.tellg()));
    file.seekg(0);
    file.read(dxil.data(), std::streamsize(dxil.size()));

    Gpu g;
    std::printf("device: %s\n", g.name.c_str());
    std::vector<Lod> lods;
    for (uint32_t p : LOD_PATCHES) lods.push_back(make_lod(g, p));
    Tracer tracer(g, dxil);
    Classic fast_build(g, lods, D3D12_RAYTRACING_ACCELERATION_STRUCTURE_BUILD_FLAG_PREFER_FAST_BUILD);
    Classic fast_trace(g, lods, D3D12_RAYTRACING_ACCELERATION_STRUCTURE_BUILD_FLAG_PREFER_FAST_TRACE);
    Cluster cluster(g, lods);

    std::vector<uint32_t> all(INSTANCES);
    for (uint32_t i = 0; i < INSTANCES; ++i) all[i] = i;
    auto reset = [&](Path& path) {
        for (size_t at = 0; at < all.size(); at += 32)
            g.submit([&] { path.build(g, std::span(all).subspan(at, 32), 1); });
    };
    std::printf("mode,objects,lod,mtris_per_frame,blas_p50_ms,blas_p99_ms,tlas_p50_ms,total_p99_ms,cpu_record_p50_ms,trace_ms,hits,tsum,idsum\n");
    std::pair<const char*, Path*> modes[] = {{"classic fast-build", &fast_build}, {"classic fast-trace", &fast_trace}, {"cluster (CLAS)", &cluster}};
    std::pair<uint32_t, uint32_t> configs[] = {{2, 0}, {10, 0}, {20, 0}, {41, 0}, {81, 0}, {160, 2}};
    for (auto [mode, path] : modes) {
        for (auto [k, lod] : configs) {
            reset(*path);
            std::vector<double> blas, tlas, total, record;
            for (uint32_t frame = 0; frame < FRAMES; ++frame) {
                std::vector<uint32_t> changed(k);
                for (uint32_t i = 0; i < k; ++i) changed[i] = (frame * k + i) % INSTANCES;
                double cpu = 0;
                auto t = g.timed([&](const auto& stamp) {
                    auto start = std::chrono::steady_clock::now();
                    stamp(0);
                    path->build(g, changed, lod);
                    g.barrier();
                    stamp(1);
                    path->tlas.build(g);
                    g.barrier();
                    stamp(2);
                    cpu = std::chrono::duration<double, std::milli>(std::chrono::steady_clock::now() - start).count();
                });
                if (frame >= 10) {
                    blas.push_back(t[1] - t[0]);
                    tlas.push_back(t[2] - t[1]);
                    total.push_back(t[2] - t[0]);
                    record.push_back(cpu);
                }
            }
            reset(*path);
            std::vector<uint32_t> first(k);
            for (uint32_t i = 0; i < k; ++i) first[i] = (i * INSTANCES) / k;
            g.submit([&] { path->build(g, first, lod); });
            g.submit([&] { path->tlas.build(g); });
            auto [trace_ms, hits] = tracer.trace(g, path->tlas);
            std::printf("%s,%u,%u,%.3f,%.3f,%.3f,%.3f,%.3f,%.3f,%.3f,%u,%u,%u\n", mode, k, lod, double(k) * lods[lod].triangles() / 1e6,
                        percentile(blas, 0.5), percentile(blas, 0.99), percentile(tlas, 0.5), percentile(total, 0.99),
                        percentile(record, 0.5), trace_ms, hits[0], hits[1], hits[2]);
            std::fflush(stdout);
        }
    }
    std::printf("stream,clusters,ktris,clas_build_p50_ms,clas_build_p99_ms\n");
    for (uint32_t count : {96u, 384u, 1536u}) {
        std::vector<double> ms;
        for (int i = 0; i < 60; ++i) {
            auto t = g.timed([&](const auto& stamp) {
                stamp(0);
                cluster.stream(g, count);
                g.barrier();
                stamp(1);
            });
            ms.push_back(t[1] - t[0]);
        }
        std::printf("stream,%u,%u,%.3f,%.3f\n", count, count * PATCH_TRIANGLES / 1000, percentile(ms, 0.5), percentile(ms, 0.99));
    }
    std::printf("memory_mb: classic_slot=%.2f cluster_slot=%.2f clas_all_lods=%.2f\n", double(fast_build.slot_bytes) / 1e6,
                double(cluster.slot_bytes) / 1e6, double(cluster.clas_bytes) / 1e6);
}
