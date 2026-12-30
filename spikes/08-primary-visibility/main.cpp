// Spike 8: primary visibility of the detailed Tel Aviv slice, ray query against
// mesh-shader rasterisation with frustum and occlusion culling. Same triangles,
// same camera, both write (chunk, triangle) per pixel.
//   primary <pack.bin from spike 6> <shader dir>
#define WIN32_LEAN_AND_MEAN
#define NOMINMAX
#include <windows.h>
#include <d3d12.h>
#include <dxgi1_6.h>
#include <wrl/client.h>

#include <algorithm>
#include <array>
#include <cmath>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <fstream>
#include <functional>
#include <string>
#include <unordered_map>
#include <vector>

using Microsoft::WRL::ComPtr;
using ulong = unsigned long;

#define CHECK(x)                                                                          \
    do {                                                                                  \
        if (HRESULT r_ = (x); FAILED(r_)) {                                               \
            std::fprintf(stderr, "%s:%d HRESULT %08lx\n", __FILE__, __LINE__, ulong(r_)); \
            std::exit(1);                                                                 \
        }                                                                                 \
    } while (0)

static uint64_t align_up(uint64_t v, uint64_t a) { return (v + a - 1) / a * a; }

struct Float3 { float x, y, z; };
static Float3 operator-(Float3 a, Float3 b) { return {a.x - b.x, a.y - b.y, a.z - b.z}; }
static Float3 operator+(Float3 a, Float3 b) { return {a.x + b.x, a.y + b.y, a.z + b.z}; }
static Float3 operator*(Float3 a, float s) { return {a.x * s, a.y * s, a.z * s}; }
static float dot(Float3 a, Float3 b) { return a.x * b.x + a.y * b.y + a.z * b.z; }
static Float3 cross(Float3 a, Float3 b) { return {a.y * b.z - a.z * b.y, a.z * b.x - a.x * b.z, a.x * b.y - a.y * b.x}; }
static Float3 normalize(Float3 a) { return a * (1.0f / std::sqrt(dot(a, a))); }

struct ChunkEntry {
    uint64_t offset, payload_offset;
    uint32_t vertices, triangles;
    uint32_t proxy_vertex_first, proxy_vertices, proxy_index_first, proxy_triangles;
};
struct PackHeader { uint32_t magic, chunks, proxy_vertices, proxy_triangles; };
struct Meshlet { Float3 centre; float radius; uint32_t vertex_first, triangle_first, vertex_count, triangle_count; };

struct Frame {
    float eye[4], right[4], up[4], forward[4];
    float planes[5][4];
    uint32_t width, height, occlusion, hiz_levels;
    float near_plane, pad[3];
    uint32_t hiz[14][4];
};

struct Buffer {
    ComPtr<ID3D12Resource> res;
    D3D12_GPU_VIRTUAL_ADDRESS address{};
    std::byte* ptr{};
};
enum class Memory { Device, Upload, Readback };

struct Gpu {
    ComPtr<ID3D12Device5> device;
    ComPtr<ID3D12Device2> device2;
    ComPtr<IDXGIAdapter3> adapter;
    ComPtr<ID3D12CommandQueue> queue;
    ComPtr<ID3D12CommandAllocator> allocator;
    ComPtr<ID3D12GraphicsCommandList6> cmd;
    ComPtr<ID3D12Fence> fence;
    ComPtr<ID3D12QueryHeap> queries;
    Buffer query_readback;
    HANDLE event{};
    mutable uint64_t fence_value{};
    double frequency{};

    Gpu() {
        ComPtr<IDXGIFactory6> factory;
        CHECK(CreateDXGIFactory2(0, IID_PPV_ARGS(&factory)));
        CHECK(factory->EnumAdapterByGpuPreference(0, DXGI_GPU_PREFERENCE_HIGH_PERFORMANCE, IID_PPV_ARGS(&adapter)));
        DXGI_ADAPTER_DESC1 desc;
        adapter->GetDesc1(&desc);
        std::printf("device: %ls\n", desc.Description);
        CHECK(D3D12CreateDevice(adapter.Get(), D3D_FEATURE_LEVEL_12_1, IID_PPV_ARGS(&device)));
        CHECK(device.As(&device2));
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

    Buffer upload(const void* data, size_t bytes) const {
        Buffer staging = buffer(bytes, Memory::Upload);
        std::memcpy(staging.ptr, data, bytes);
        Buffer out = buffer(bytes, Memory::Device);
        submit([&] { cmd->CopyBufferRegion(out.res.Get(), 0, staging.res.Get(), 0, bytes); });
        return out;
    }

    void barrier() const {
        D3D12_RESOURCE_BARRIER b{};
        b.Type = D3D12_RESOURCE_BARRIER_TYPE_UAV;
        cmd->ResourceBarrier(1, &b);
    }

    void transition(ID3D12Resource* r, D3D12_RESOURCE_STATES from, D3D12_RESOURCE_STATES to) const {
        D3D12_RESOURCE_BARRIER b{};
        b.Type = D3D12_RESOURCE_BARRIER_TYPE_TRANSITION;
        b.Transition = {r, D3D12_RESOURCE_BARRIER_ALL_SUBRESOURCES, from, to};
        cmd->ResourceBarrier(1, &b);
    }

    void memory_line() const {
        DXGI_QUERY_VIDEO_MEMORY_INFO local{};
        adapter->QueryVideoMemoryInfo(0, DXGI_MEMORY_SEGMENT_GROUP_LOCAL, &local);
        std::printf("memory: %llu MB on card, budget %llu MB\n", static_cast<unsigned long long>(local.CurrentUsage >> 20),
                    static_cast<unsigned long long>(local.Budget >> 20));
    }
};

struct Chunk {
    Buffer geometry, blas, meshlets, meshlet_vertices, meshlet_triangles;
    uint32_t id, meshlet_count, triangles;
    Float3 centre;
    float radius;
    std::vector<char> data; // CPU copy, to explain pixels where the two methods disagree
    uint32_t vertex_count;
};

// Greedy meshlets in triangle order: at most 64 vertices and 124 triangles.
static void build_meshlets(const Float3* positions, const uint32_t* indices, uint32_t triangles, std::vector<Meshlet>& out,
                           std::vector<uint32_t>& vertices, std::vector<uint32_t>& packed) {
    std::unordered_map<uint32_t, uint32_t> local;
    Meshlet m{};
    auto close = [&] {
        if (!m.triangle_count) return;
        Float3 lo{1e9f, 1e9f, 1e9f}, hi{-1e9f, -1e9f, -1e9f};
        for (uint32_t i = 0; i < m.vertex_count; ++i) {
            Float3 p = positions[vertices[m.vertex_first + i]];
            lo = {std::min(lo.x, p.x), std::min(lo.y, p.y), std::min(lo.z, p.z)};
            hi = {std::max(hi.x, p.x), std::max(hi.y, p.y), std::max(hi.z, p.z)};
        }
        m.centre = (lo + hi) * 0.5f;
        Float3 half = (hi - lo) * 0.5f;
        m.radius = std::sqrt(dot(half, half));
        out.push_back(m);
        m = {{}, 0, uint32_t(vertices.size()), uint32_t(packed.size()), 0, 0};
        local.clear();
    };
    for (uint32_t t = 0; t < triangles; ++t) {
        uint32_t fresh = 0;
        for (int k = 0; k < 3; ++k) fresh += !local.count(indices[t * 3 + k]);
        if (m.vertex_count + fresh > 64 || m.triangle_count == 124) close();
        uint32_t corner[3];
        for (int k = 0; k < 3; ++k) {
            uint32_t v = indices[t * 3 + k];
            auto [it, added] = local.try_emplace(v, m.vertex_count);
            if (added) {
                vertices.push_back(v);
                ++m.vertex_count;
            }
            corner[k] = it->second;
        }
        packed.push_back(corner[0] | corner[1] << 8 | corner[2] << 16);
        ++m.triangle_count;
    }
    close();
}

template <class T> struct alignas(void*) Subobject {
    D3D12_PIPELINE_STATE_SUBOBJECT_TYPE type;
    T value;
};

static std::vector<char> load(const std::string& path) {
    std::ifstream in(path, std::ios::binary | std::ios::ate);
    if (!in) { std::fprintf(stderr, "missing %s\n", path.c_str()); std::exit(1); }
    std::vector<char> data(static_cast<size_t>(in.tellg()));
    in.seekg(0);
    in.read(data.data(), std::streamsize(data.size()));
    return data;
}

struct Renderer {
    const Gpu& g;
    ComPtr<ID3D12RootSignature> root;
    ComPtr<ID3D12PipelineState> trace, reduce, raster;
    ComPtr<ID3D12DescriptorHeap> srv_heap, rtv_heap, dsv_heap;
    ComPtr<ID3D12Resource> target, depth;
    Buffer frame_cb, hiz, ids, ids_readback;
    uint32_t width{}, height{}, ids_pitch{};

    Renderer(const Gpu& g, const std::string& dir) : g(g) {
        // 0: frame, 1: draw constants, 2: depth texture, 3..7: SRVs t0..t4, 8..9: UAVs u0..u1
        std::vector<D3D12_ROOT_PARAMETER> p;
        D3D12_ROOT_PARAMETER x{};
        x.ParameterType = D3D12_ROOT_PARAMETER_TYPE_CBV;
        x.Descriptor = {0, 0};
        p.push_back(x);
        x = {};
        x.ParameterType = D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS;
        x.Constants = {1, 0, 4};
        p.push_back(x);
        D3D12_DESCRIPTOR_RANGE range{D3D12_DESCRIPTOR_RANGE_TYPE_SRV, 1, 5, 0, 0};
        x = {};
        x.ParameterType = D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE;
        x.DescriptorTable = {1, &range};
        p.push_back(x);
        for (uint32_t i = 0; i < 5; ++i) {
            x = {};
            x.ParameterType = D3D12_ROOT_PARAMETER_TYPE_SRV;
            x.Descriptor = {i, 0};
            p.push_back(x);
        }
        for (uint32_t i = 0; i < 2; ++i) {
            x = {};
            x.ParameterType = D3D12_ROOT_PARAMETER_TYPE_UAV;
            x.Descriptor = {i, 0};
            p.push_back(x);
        }
        D3D12_ROOT_SIGNATURE_DESC desc{UINT(p.size()), p.data()};
        ComPtr<ID3DBlob> blob, error;
        CHECK(D3D12SerializeRootSignature(&desc, D3D_ROOT_SIGNATURE_VERSION_1, &blob, &error));
        CHECK(g.device->CreateRootSignature(0, blob->GetBufferPointer(), blob->GetBufferSize(), IID_PPV_ARGS(&root)));

        for (auto [name, state] : {std::pair{"trace", std::addressof(trace)}, std::pair{"reduce", std::addressof(reduce)}}) {
            auto code = load(dir + "/" + name + ".dxil");
            D3D12_COMPUTE_PIPELINE_STATE_DESC pd{};
            pd.pRootSignature = root.Get();
            pd.CS = {code.data(), code.size()};
            CHECK(g.device->CreateComputePipelineState(&pd, IID_PPV_ARGS(state->GetAddressOf())));
        }

        auto as = load(dir + "/amplify.dxil"), ms = load(dir + "/mesh.dxil"), ps = load(dir + "/pixel.dxil");
        D3D12_RASTERIZER_DESC rs{};
        rs.FillMode = D3D12_FILL_MODE_SOLID;
        rs.CullMode = D3D12_CULL_MODE_NONE; // the rays do not cull back faces either
        rs.DepthClipEnable = TRUE;
        D3D12_DEPTH_STENCIL_DESC ds{};
        ds.DepthEnable = TRUE;
        ds.DepthWriteMask = D3D12_DEPTH_WRITE_MASK_ALL;
        ds.DepthFunc = D3D12_COMPARISON_FUNC_GREATER; // reverse Z
        D3D12_RT_FORMAT_ARRAY formats{};
        formats.NumRenderTargets = 1;
        formats.RTFormats[0] = DXGI_FORMAT_R32G32_UINT;
        struct {
            Subobject<ID3D12RootSignature*> root;
            Subobject<D3D12_SHADER_BYTECODE> as, ms, ps;
            Subobject<D3D12_RASTERIZER_DESC> rs;
            Subobject<D3D12_DEPTH_STENCIL_DESC> ds;
            Subobject<D3D12_RT_FORMAT_ARRAY> rtv;
            Subobject<DXGI_FORMAT> dsv;
        } stream{{D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_ROOT_SIGNATURE, root.Get()},
                 {D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_AS, {as.data(), as.size()}},
                 {D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_MS, {ms.data(), ms.size()}},
                 {D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_PS, {ps.data(), ps.size()}},
                 {D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_RASTERIZER, rs},
                 {D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_DEPTH_STENCIL, ds},
                 {D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_RENDER_TARGET_FORMATS, formats},
                 {D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_DEPTH_STENCIL_FORMAT, DXGI_FORMAT_D32_FLOAT}};
        D3D12_PIPELINE_STATE_STREAM_DESC sd{sizeof stream, &stream};
        CHECK(g.device2->CreatePipelineState(&sd, IID_PPV_ARGS(&raster)));

        D3D12_DESCRIPTOR_HEAP_DESC hd{D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV, 1, D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE};
        CHECK(g.device->CreateDescriptorHeap(&hd, IID_PPV_ARGS(&srv_heap)));
        hd = {D3D12_DESCRIPTOR_HEAP_TYPE_RTV, 1};
        CHECK(g.device->CreateDescriptorHeap(&hd, IID_PPV_ARGS(&rtv_heap)));
        hd = {D3D12_DESCRIPTOR_HEAP_TYPE_DSV, 1};
        CHECK(g.device->CreateDescriptorHeap(&hd, IID_PPV_ARGS(&dsv_heap)));
        frame_cb = g.buffer(1024, Memory::Upload);
    }

    void resize(uint32_t w, uint32_t h, Frame& f) {
        width = w;
        height = h;
        D3D12_HEAP_PROPERTIES heap{D3D12_HEAP_TYPE_DEFAULT};
        D3D12_RESOURCE_DESC rd{D3D12_RESOURCE_DIMENSION_TEXTURE2D, 0, w, h, 1, 1, DXGI_FORMAT_R32G32_UINT, {1, 0},
                               D3D12_TEXTURE_LAYOUT_UNKNOWN, D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET};
        D3D12_CLEAR_VALUE clear{DXGI_FORMAT_R32G32_UINT};
        CHECK(g.device->CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &rd, D3D12_RESOURCE_STATE_RENDER_TARGET, &clear,
                                                IID_PPV_ARGS(target.ReleaseAndGetAddressOf())));
        rd.Format = DXGI_FORMAT_R32_TYPELESS;
        rd.Flags = D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL;
        clear = {DXGI_FORMAT_D32_FLOAT};
        CHECK(g.device->CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &rd, D3D12_RESOURCE_STATE_DEPTH_WRITE, &clear,
                                                IID_PPV_ARGS(depth.ReleaseAndGetAddressOf())));
        g.device->CreateRenderTargetView(target.Get(), nullptr, rtv_heap->GetCPUDescriptorHandleForHeapStart());
        D3D12_DEPTH_STENCIL_VIEW_DESC dv{DXGI_FORMAT_D32_FLOAT, D3D12_DSV_DIMENSION_TEXTURE2D};
        g.device->CreateDepthStencilView(depth.Get(), &dv, dsv_heap->GetCPUDescriptorHandleForHeapStart());
        D3D12_SHADER_RESOURCE_VIEW_DESC sv{DXGI_FORMAT_R32_FLOAT, D3D12_SRV_DIMENSION_TEXTURE2D,
                                           D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING};
        sv.Texture2D.MipLevels = 1;
        g.device->CreateShaderResourceView(depth.Get(), &sv, srv_heap->GetCPUDescriptorHandleForHeapStart());

        uint32_t levels = 0, offset = 0, lw = w, lh = h;
        while (levels < 14 && (lw > 1 || lh > 1)) {
            lw = (lw + 1) / 2;
            lh = (lh + 1) / 2;
            f.hiz[levels][0] = offset;
            f.hiz[levels][1] = lw;
            f.hiz[levels][2] = lh;
            offset += lw * lh;
            ++levels;
        }
        f.hiz_levels = levels;
        f.width = w;
        f.height = h;
        hiz = g.buffer(offset * 4ull, Memory::Device);
        ids = g.buffer(uint64_t(w) * h * 8, Memory::Device);
        ids_pitch = uint32_t(align_up(w * 8ull, 256));
        ids_readback = g.buffer(uint64_t(ids_pitch) * h, Memory::Readback);
    }

    void bind_common(bool graphics) const {
        auto* c = g.cmd.Get();
        ID3D12DescriptorHeap* heaps[] = {srv_heap.Get()};
        c->SetDescriptorHeaps(1, heaps);
        auto table = srv_heap->GetGPUDescriptorHandleForHeapStart();
        if (graphics) {
            c->SetGraphicsRootSignature(root.Get());
            c->SetGraphicsRootConstantBufferView(0, frame_cb.address);
            c->SetGraphicsRootUnorderedAccessView(9, hiz.address);
        } else {
            c->SetComputeRootSignature(root.Get());
            c->SetComputeRootConstantBufferView(0, frame_cb.address);
            c->SetComputeRootDescriptorTable(2, table);
            c->SetComputeRootUnorderedAccessView(8, ids.address);
            c->SetComputeRootUnorderedAccessView(9, hiz.address);
        }
    }

    void stamp(UINT i) const { g.cmd->EndQuery(g.queries.Get(), D3D12_QUERY_TYPE_TIMESTAMP, i); }
    std::vector<double> times(UINT n) const {
        std::vector<uint64_t> raw(n);
        std::memcpy(raw.data(), g.query_readback.ptr, n * 8);
        std::vector<double> out;
        for (UINT i = 1; i < n; ++i) out.push_back(double(raw[i] - raw[i - 1]) / g.frequency * 1e3);
        return out;
    }

    double ray_trace(const Buffer& tlas) const {
        g.submit([&] {
            auto* c = g.cmd.Get();
            stamp(0);
            bind_common(false);
            c->SetComputeRootShaderResourceView(3, tlas.address);
            c->SetPipelineState(trace.Get());
            c->Dispatch((width + 7) / 8, (height + 7) / 8, 1);
            g.barrier();
            stamp(1);
            c->ResolveQueryData(g.queries.Get(), D3D12_QUERY_TYPE_TIMESTAMP, 0, 2, g.query_readback.res.Get(), 0);
        });
        return times(2)[0];
    }

    // Returns {draw ms, depth pyramid ms}.
    std::vector<double> rasterise(const std::vector<Chunk>& chunks, const Frame& f) const {
        g.submit([&] {
            auto* c = g.cmd.Get();
            stamp(0);
            auto rtv = rtv_heap->GetCPUDescriptorHandleForHeapStart();
            auto dsv = dsv_heap->GetCPUDescriptorHandleForHeapStart();
            const float none[4] = {0, 0, 0, 0};
            c->ClearRenderTargetView(rtv, none, 0, nullptr);
            c->ClearDepthStencilView(dsv, D3D12_CLEAR_FLAG_DEPTH, 0.0f, 0, 0, nullptr);
            c->OMSetRenderTargets(1, &rtv, FALSE, &dsv);
            D3D12_VIEWPORT vp{0, 0, float(width), float(height), 0, 1};
            D3D12_RECT sc{0, 0, LONG(width), LONG(height)};
            c->RSSetViewports(1, &vp);
            c->RSSetScissorRects(1, &sc);
            bind_common(true);
            c->SetPipelineState(raster.Get());
            for (const auto& k : chunks) {
                bool inside = true;
                for (auto& p : f.planes)
                    if (p[0] * k.centre.x + p[1] * k.centre.y + p[2] * k.centre.z + p[3] < -k.radius) inside = false;
                if (!inside) continue;
                const uint32_t constants[4] = {k.id, k.meshlet_count, 0, 0};
                c->SetGraphicsRoot32BitConstants(1, 4, constants, 0);
                c->SetGraphicsRootShaderResourceView(4, k.meshlets.address);
                c->SetGraphicsRootShaderResourceView(5, k.meshlet_vertices.address);
                c->SetGraphicsRootShaderResourceView(6, k.meshlet_triangles.address);
                c->SetGraphicsRootShaderResourceView(7, k.geometry.address);
                c->DispatchMesh((k.meshlet_count + 31) / 32, 1, 1);
            }
            stamp(1);
            g.transition(depth.Get(), D3D12_RESOURCE_STATE_DEPTH_WRITE, D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE);
            bind_common(false);
            c->SetPipelineState(reduce.Get());
            for (uint32_t level = 0; level < f.hiz_levels; ++level) {
                const uint32_t constants[4] = {0, 0, level, 0};
                c->SetComputeRoot32BitConstants(1, 4, constants, 0);
                c->Dispatch((f.hiz[level][1] + 7) / 8, (f.hiz[level][2] + 7) / 8, 1);
                g.barrier();
            }
            g.transition(depth.Get(), D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE, D3D12_RESOURCE_STATE_DEPTH_WRITE);
            stamp(2);
            c->ResolveQueryData(g.queries.Get(), D3D12_QUERY_TYPE_TIMESTAMP, 0, 3, g.query_readback.res.Get(), 0);
        });
        return times(3);
    }

    std::vector<uint32_t> read_ids(bool from_raster) const {
        g.submit([&] {
            auto* c = g.cmd.Get();
            if (from_raster) {
                g.transition(target.Get(), D3D12_RESOURCE_STATE_RENDER_TARGET, D3D12_RESOURCE_STATE_COPY_SOURCE);
                D3D12_TEXTURE_COPY_LOCATION from{target.Get(), D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX};
                D3D12_TEXTURE_COPY_LOCATION to{ids_readback.res.Get(), D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT};
                to.PlacedFootprint.Footprint = {DXGI_FORMAT_R32G32_UINT, width, height, 1, ids_pitch};
                c->CopyTextureRegion(&to, 0, 0, 0, &from, nullptr);
                g.transition(target.Get(), D3D12_RESOURCE_STATE_COPY_SOURCE, D3D12_RESOURCE_STATE_RENDER_TARGET);
            } else {
                for (uint32_t y = 0; y < height; ++y)
                    c->CopyBufferRegion(ids_readback.res.Get(), uint64_t(y) * ids_pitch, ids.res.Get(), uint64_t(y) * width * 8, width * 8ull);
            }
        });
        std::vector<uint32_t> out(size_t(width) * height * 2);
        for (uint32_t y = 0; y < height; ++y) std::memcpy(&out[size_t(y) * width * 2], ids_readback.ptr + size_t(y) * ids_pitch, width * 8ull);
        return out;
    }
};

static double percentile(std::vector<double> v, double p) {
    std::sort(v.begin(), v.end());
    return v[size_t(double(v.size() - 1) * p)];
}

// Distance along the pixel's ray to the plane of the named triangle.
static float distance_to(const std::vector<Chunk>& chunks, const Frame& f, uint32_t x, uint32_t y, uint32_t chunk, uint32_t triangle) {
    for (const auto& k : chunks) {
        if (k.id != chunk) continue;
        auto* positions = reinterpret_cast<const Float3*>(k.data.data());
        auto* indices = reinterpret_cast<const uint32_t*>(k.data.data() + k.vertex_count * 12ull);
        if (triangle >= k.triangles) return -2;
        Float3 a = positions[indices[triangle * 3]], b = positions[indices[triangle * 3 + 1]], c = positions[indices[triangle * 3 + 2]];
        float u = (float(x) + 0.5f) / float(f.width) * 2 - 1, v = (float(y) + 0.5f) / float(f.height) * 2 - 1;
        Float3 eye{f.eye[0], f.eye[1], f.eye[2]};
        Float3 dir = normalize(Float3{f.forward[0] + u * f.right[0] - v * f.up[0], f.forward[1] + u * f.right[1] - v * f.up[1],
                                      f.forward[2] + u * f.right[2] - v * f.up[2]});
        Float3 n = cross(b - a, c - a);
        float d = dot(n, dir);
        return std::fabs(d) < 1e-12f ? -1 : dot(n, a - eye) / d;
    }
    return -2;
}

static void explain(const char* label, const std::vector<Chunk>& chunks, const Frame& f, const std::vector<uint32_t>& raster,
                    const std::vector<uint32_t>& ray) {
    size_t only_ray = 0, only_raster = 0, same_depth = 0, raster_farther = 0, raster_nearer = 0, total = raster.size() / 2;
    for (size_t i = 0; i < total; ++i) {
        uint32_t ac = raster[i * 2], at = raster[i * 2 + 1], bc = ray[i * 2], bt = ray[i * 2 + 1];
        const uint32_t none = 0;
        if (ac == bc && (ac == none || at == bt)) continue;
        if (ac == none) { ++only_ray; continue; }
        if (bc == none) { ++only_raster; continue; }
        uint32_t x = uint32_t(i % f.width), y = uint32_t(i / f.width);
        float a = distance_to(chunks, f, x, y, ac - 1, at), b = distance_to(chunks, f, x, y, bc - 1, bt);
        if (std::fabs(a - b) <= 0.02f + 0.001f * b) ++same_depth;
        else if (a > b) ++raster_farther;
        else ++raster_nearer;
    }
    auto pct = [&](size_t n) { return 100.0 * double(n) / double(total); };
    std::fprintf(stderr, "differences %s: same_surface=%.2f%% raster_farther=%.2f%% raster_nearer=%.2f%% only_ray_hit=%.2f%% only_raster_hit=%.2f%%\n",
                 label, pct(same_depth), pct(raster_farther), pct(raster_nearer), pct(only_ray), pct(only_raster));
}

static void set_camera(Frame& f, Float3 eye, Float3 target) {
    Float3 fw = normalize(target - eye), r = normalize(cross(fw, {0, 1, 0})), u = cross(r, fw);
    float tx = 0.75f, ty = 0.75f * float(f.height) / float(f.width);
    auto put = [](float* to, Float3 v) { to[0] = v.x; to[1] = v.y; to[2] = v.z; to[3] = 0; };
    put(f.eye, eye);
    put(f.right, r * tx);
    put(f.up, u * ty);
    put(f.forward, fw);
    f.near_plane = 0.1f;
    // Inward planes: near, left, right, bottom, top.
    Float3 normals[5] = {fw, normalize(r + fw * tx), normalize(fw * tx - r), normalize(u + fw * ty), normalize(fw * ty - u)};
    for (int i = 0; i < 5; ++i) {
        put(f.planes[i], normals[i]);
        f.planes[i][3] = -dot(normals[i], eye);
    }
}

int main(int argc, char** argv) {
    if (argc < 3) return std::fprintf(stderr, "usage: primary <pack.bin> <shader dir>\n"), 1;
    std::ifstream in(argv[1], std::ios::binary);
    PackHeader header{};
    in.read(reinterpret_cast<char*>(&header), sizeof header);
    if (!in) return std::fprintf(stderr, "cannot read pack\n"), 1;
    std::vector<ChunkEntry> entries(header.chunks);
    in.read(reinterpret_cast<char*>(entries.data()), std::streamsize(entries.size() * sizeof(ChunkEntry)));

    Gpu g;
    Renderer r(g, argv[2]);
    struct View { const char* name; Float3 eye, target; };
    const View views[] = {{"street", {251.5f, 2.5f, -581.4f}, {272.3f, 3.0f, -567.4f}},
                          {"aerial", {357.2f, 130.0f, -264.9f}, {477.2f, 0.0f, -424.9f}}};

    std::printf("view,radius_m,triangles_M,width,height,ray_ms,raster_ms,pyramid_ms,raster_no_occlusion_ms,pixels_that_differ_pct\n");
    for (const View& view : views) {
        for (float radius : {350.0f, 700.0f}) {
            std::vector<Chunk> chunks;
            uint64_t triangles = 0, meshlet_total = 0;
            for (uint32_t c = 0; c < header.chunks; ++c) {
                float x0 = -1024.0f + float(c % 16) * 128.0f, z0 = -1024.0f + float(c / 16) * 128.0f;
                float dx = view.eye.x - std::clamp(view.eye.x, x0, x0 + 128.0f), dz = view.eye.z - std::clamp(view.eye.z, z0, z0 + 128.0f);
                if (dx * dx + dz * dz > radius * radius) continue;
                const ChunkEntry& e = entries[c];
                std::vector<char> data(e.vertices * 12ull + e.triangles * 12ull);
                in.seekg(std::streamoff(e.offset));
                in.read(data.data(), std::streamsize(data.size()));
                auto* positions = reinterpret_cast<const Float3*>(data.data());
                auto* indices = reinterpret_cast<const uint32_t*>(data.data() + e.vertices * 12ull);
                std::vector<Meshlet> meshlets;
                std::vector<uint32_t> vertices, packed;
                build_meshlets(positions, indices, e.triangles, meshlets, vertices, packed);
                Chunk k;
                k.id = c;
                k.triangles = e.triangles;
                k.meshlet_count = uint32_t(meshlets.size());
                k.geometry = g.upload(data.data(), data.size());
                k.meshlets = g.upload(meshlets.data(), meshlets.size() * sizeof(Meshlet));
                k.meshlet_vertices = g.upload(vertices.data(), vertices.size() * 4);
                k.meshlet_triangles = g.upload(packed.data(), packed.size() * 4);
                float top = 0;
                for (uint32_t v = 0; v < e.vertices; ++v) top = std::max(top, positions[v].y);
                k.centre = {x0 + 64, top * 0.5f, z0 + 64};
                k.radius = std::sqrt(96.0f * 96.0f * 2 + top * top * 0.25f); // generous: walls may overhang a chunk

                D3D12_RAYTRACING_GEOMETRY_DESC geo{};
                geo.Type = D3D12_RAYTRACING_GEOMETRY_TYPE_TRIANGLES;
                geo.Flags = D3D12_RAYTRACING_GEOMETRY_FLAG_OPAQUE;
                geo.Triangles = {0, DXGI_FORMAT_R32_UINT, DXGI_FORMAT_R32G32B32_FLOAT, e.triangles * 3, e.vertices,
                                 k.geometry.address + e.vertices * 12ull, {k.geometry.address, 12}};
                D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_DESC d{};
                d.Inputs.Type = D3D12_RAYTRACING_ACCELERATION_STRUCTURE_TYPE_BOTTOM_LEVEL;
                d.Inputs.Flags = D3D12_RAYTRACING_ACCELERATION_STRUCTURE_BUILD_FLAG_PREFER_FAST_TRACE;
                d.Inputs.NumDescs = 1;
                d.Inputs.pGeometryDescs = &geo;
                D3D12_RAYTRACING_ACCELERATION_STRUCTURE_PREBUILD_INFO info{};
                g.device->GetRaytracingAccelerationStructurePrebuildInfo(&d.Inputs, &info);
                k.blas = g.buffer(info.ResultDataMaxSizeInBytes, Memory::Device, D3D12_RESOURCE_STATE_RAYTRACING_ACCELERATION_STRUCTURE);
                Buffer scratch = g.buffer(info.ScratchDataSizeInBytes, Memory::Device);
                d.DestAccelerationStructureData = k.blas.address;
                d.ScratchAccelerationStructureData = scratch.address;
                g.submit([&] { g.cmd->BuildRaytracingAccelerationStructure(&d, 0, nullptr); });
                triangles += e.triangles;
                meshlet_total += meshlets.size();
                k.vertex_count = e.vertices;
                k.data = std::move(data);
                chunks.push_back(std::move(k));
            }

            std::vector<D3D12_RAYTRACING_INSTANCE_DESC> instances(chunks.size());
            for (size_t i = 0; i < chunks.size(); ++i) {
                auto& d = instances[i];
                d = {};
                d.Transform[0][0] = d.Transform[1][1] = d.Transform[2][2] = 1;
                d.InstanceMask = 0xff;
                d.InstanceID = chunks[i].id;
                d.AccelerationStructure = chunks[i].blas.address;
            }
            Buffer instance_buffer = g.upload(instances.data(), instances.size() * sizeof(instances[0]));
            D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_DESC top{};
            top.Inputs.Type = D3D12_RAYTRACING_ACCELERATION_STRUCTURE_TYPE_TOP_LEVEL;
            top.Inputs.Flags = D3D12_RAYTRACING_ACCELERATION_STRUCTURE_BUILD_FLAG_PREFER_FAST_TRACE;
            top.Inputs.NumDescs = UINT(instances.size());
            top.Inputs.InstanceDescs = instance_buffer.address;
            D3D12_RAYTRACING_ACCELERATION_STRUCTURE_PREBUILD_INFO info{};
            g.device->GetRaytracingAccelerationStructurePrebuildInfo(&top.Inputs, &info);
            Buffer tlas = g.buffer(info.ResultDataMaxSizeInBytes, Memory::Device, D3D12_RESOURCE_STATE_RAYTRACING_ACCELERATION_STRUCTURE);
            Buffer scratch = g.buffer(info.ScratchDataSizeInBytes, Memory::Device);
            top.DestAccelerationStructureData = tlas.address;
            top.ScratchAccelerationStructureData = scratch.address;
            g.submit([&] { g.cmd->BuildRaytracingAccelerationStructure(&top, 0, nullptr); });

            std::fprintf(stderr, "%s radius %.0f: %zu chunks, %.1f M triangles, %llu meshlets\n", view.name, radius, chunks.size(),
                         double(triangles) / 1e6, static_cast<unsigned long long>(meshlet_total));
            g.memory_line();

            for (auto [w, h] : {std::pair{1920u, 1080u}, std::pair{2560u, 1440u}, std::pair{3840u, 2160u}}) {
                Frame f{};
                r.resize(w, h, f);
                set_camera(f, view.eye, view.target);
                auto apply = [&](uint32_t occlusion) {
                    f.occlusion = occlusion;
                    std::memcpy(r.frame_cb.ptr, &f, sizeof f);
                };
                std::vector<double> ray, draw, pyramid, plain;
                apply(0);
                for (int i = 0; i < 40; ++i) {
                    auto t = r.rasterise(chunks, f);
                    if (i >= 10) plain.push_back(t[0]);
                }
                apply(1); // culls against the pyramid of the frame before
                for (int i = 0; i < 40; ++i) {
                    auto t = r.rasterise(chunks, f);
                    if (i >= 10) {
                        draw.push_back(t[0]);
                        pyramid.push_back(t[1]);
                    }
                }
                for (int i = 0; i < 40; ++i) {
                    double t = r.ray_trace(tlas);
                    if (i >= 10) ray.push_back(t);
                }
                auto a = r.read_ids(true), b = r.read_ids(false);
                if (w == 1920) {
                    explain("with occlusion", chunks, f, a, b);
                    apply(0);
                    r.rasterise(chunks, f);
                    explain("without occlusion", chunks, f, r.read_ids(true), b);
                    apply(1);
                }
                size_t differ = 0;
                for (size_t i = 0; i < a.size(); i += 2) differ += a[i] != b[i] || (a[i] != 0 && a[i + 1] != b[i + 1]);
                std::printf("%s,%.0f,%.1f,%u,%u,%.2f,%.2f,%.2f,%.2f,%.2f\n", view.name, radius, double(triangles) / 1e6, w, h,
                            percentile(ray, 0.5), percentile(draw, 0.5), percentile(pyramid, 0.5), percentile(plain, 0.5),
                            100.0 * double(differ) / double(a.size() / 2));
                std::fflush(stdout);
            }
        }
    }
}
