// Spike 6: fly across the Tel Aviv slice at 100 m/s while chunks stream from
// NVMe with the OS cache bypassed. D3D12, ray traced view.
//   stream build <scene.bin> <pack.bin>
//   stream run <pack.bin> <shader.dxil> <image dir>
#define WIN32_LEAN_AND_MEAN
#define NOMINMAX
#include <windows.h>
#include <d3d12.h>
#include <dstorage.h>
#include <dxgi1_6.h>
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
#include <map>
#include <string>
#include <thread>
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
static double now_ms() {
    return std::chrono::duration<double, std::milli>(std::chrono::steady_clock::now().time_since_epoch()).count();
}

constexpr int GRID = 16;                 // 16 x 16 chunks
constexpr float CHUNK = 128.0f;          // metres
constexpr float ORIGIN = -1024.0f;
constexpr uint32_t PAYLOAD = 16u << 20;  // texture stand-in per chunk
constexpr float DETAIL = 1.2f;           // metres between detail vertices
constexpr uint32_t PACK_MAGIC = 0x314B5043;

struct ChunkEntry {
    uint64_t offset;          // of the detail geometry in the pack, 4096-aligned
    uint64_t payload_offset;  // 4096-aligned
    uint32_t vertices, triangles;
    uint32_t proxy_vertex_first, proxy_vertices, proxy_index_first, proxy_triangles;
    uint64_t geometry_bytes() const { return vertices * 12ull + triangles * 16ull; }
};
struct PackHeader {
    uint32_t magic, chunks, proxy_vertices, proxy_triangles;
};
struct Float3 { float x, y, z; };

// ---- Pack builder ----

struct Mesh {
    std::vector<Float3> vertices;
    std::vector<uint32_t> indices, materials;
    uint32_t add(Float3 p) { vertices.push_back(p); return uint32_t(vertices.size() - 1); }
    void tri(uint32_t a, uint32_t b, uint32_t c, uint32_t m) {
        indices.insert(indices.end(), {a, b, c});
        materials.push_back(m);
    }
};

static int chunk_of(float x, float z) {
    int cx = std::clamp(int((x - ORIGIN) / CHUNK), 0, GRID - 1);
    int cz = std::clamp(int((z - ORIGIN) / CHUNK), 0, GRID - 1);
    return cz * GRID + cx;
}

// Splits a triangle into n*n smaller ones and appends them to the mesh.
static void subdivide(Mesh& m, Float3 a, Float3 b, Float3 c, uint32_t material, int n) {
    auto lerp = [&](int i, int j) {
        float u = float(i) / float(n), v = float(j) / float(n), w = 1 - u - v;
        return Float3{a.x * w + b.x * u + c.x * v, a.y * w + b.y * u + c.y * v, a.z * w + b.z * u + c.z * v};
    };
    std::vector<uint32_t> ids;
    auto at = [&](int i, int j) { return ids[size_t(j * (n + 1) - j * (j - 1) / 2 + i)]; };
    for (int j = 0; j <= n; ++j)
        for (int i = 0; i <= n - j; ++i) ids.push_back(m.add(lerp(i, j)));
    for (int j = 0; j < n; ++j)
        for (int i = 0; i < n - j; ++i) {
            m.tri(at(i, j), at(i + 1, j), at(i, j + 1), material);
            if (i + j < n - 1) m.tri(at(i + 1, j), at(i + 1, j + 1), at(i, j + 1), material);
        }
}

static void build_pack(const char* scene_path, const char* pack_path) {
    std::ifstream in(scene_path, std::ios::binary);
    uint32_t h[8];
    auto read = [&](void* p, size_t n) { in.read(static_cast<char*>(p), std::streamsize(n)); };
    read(h, sizeof h);
    if (!in || h[0] != 0x454E4353) { std::fprintf(stderr, "bad scene file\n"); std::exit(1); }
    std::vector<Float3> vertices(h[1]);
    std::vector<uint32_t> indices(h[2]), materials(size_t(h[3]) + h[4]);
    read(vertices.data(), vertices.size() * 12);
    read(indices.data(), indices.size() * 4);
    read(materials.data(), materials.size() * 4);

    std::vector<Mesh> detail(GRID * GRID), proxy(GRID * GRID);
    // Ground: one tile per chunk (the scene's single big ground quad is skipped).
    for (int c = 0; c < GRID * GRID; ++c) {
        float x0 = ORIGIN + float(c % GRID) * CHUNK, z0 = ORIGIN + float(c / GRID) * CHUNK, x1 = x0 + CHUNK, z1 = z0 + CHUNK;
        int n = int(std::ceil(CHUNK / 2.0f));
        subdivide(detail[c], {x0, 0, z0}, {x1, 0, z0}, {x1, 0, z1}, 0, n);
        subdivide(detail[c], {x0, 0, z0}, {x1, 0, z1}, {x0, 0, z1}, 0, n);
        subdivide(proxy[c], {x0, 0, z0}, {x1, 0, z0}, {x1, 0, z1}, 0, 1);
        subdivide(proxy[c], {x0, 0, z0}, {x1, 0, z1}, {x0, 0, z1}, 0, 1);
    }
    for (uint32_t t = 0; t < h[3]; ++t) {
        uint32_t m = materials[t];
        if (m == 0) continue;
        Float3 a = vertices[indices[t * 3]], b = vertices[indices[t * 3 + 1]], c = vertices[indices[t * 3 + 2]];
        int chunk = chunk_of((a.x + b.x + c.x) / 3, (a.z + b.z + c.z) / 3);
        auto len = [](Float3 p, Float3 q) { return std::hypot(p.x - q.x, p.y - q.y, p.z - q.z); };
        float longest = std::max({len(a, b), len(b, c), len(c, a)});
        subdivide(detail[chunk], a, b, c, m, std::clamp(int(std::ceil(longest / DETAIL)), 1, 32));
        subdivide(proxy[chunk], a, b, c, m, 1);
    }

    PackHeader header{PACK_MAGIC, GRID * GRID, 0, 0};
    std::vector<ChunkEntry> entries(GRID * GRID);
    Mesh all_proxy;
    for (int c = 0; c < GRID * GRID; ++c) {
        ChunkEntry& e = entries[c];
        e.vertices = uint32_t(detail[c].vertices.size());
        e.triangles = uint32_t(detail[c].materials.size());
        e.proxy_vertex_first = uint32_t(all_proxy.vertices.size());
        e.proxy_vertices = uint32_t(proxy[c].vertices.size());
        e.proxy_index_first = uint32_t(all_proxy.indices.size());
        e.proxy_triangles = uint32_t(proxy[c].materials.size());
        all_proxy.vertices.insert(all_proxy.vertices.end(), proxy[c].vertices.begin(), proxy[c].vertices.end());
        all_proxy.indices.insert(all_proxy.indices.end(), proxy[c].indices.begin(), proxy[c].indices.end());
        all_proxy.materials.insert(all_proxy.materials.end(), proxy[c].materials.begin(), proxy[c].materials.end());
    }
    header.proxy_vertices = uint32_t(all_proxy.vertices.size());
    header.proxy_triangles = uint32_t(all_proxy.materials.size());

    uint64_t table = sizeof header + entries.size() * sizeof(ChunkEntry) + header.proxy_vertices * 12ull + header.proxy_triangles * 16ull;
    uint64_t at = align_up(table, 4096), total_tris = 0;
    for (auto& e : entries) {
        e.offset = at;
        at = align_up(at + e.geometry_bytes(), 4096);
        e.payload_offset = at;
        at += PAYLOAD;
        total_tris += e.triangles;
    }
    std::ofstream out(pack_path, std::ios::binary);
    auto write = [&](const void* p, size_t n) { out.write(static_cast<const char*>(p), std::streamsize(n)); };
    auto pad_to = [&](uint64_t offset) {
        static const std::vector<char> zeros(4096);
        while (uint64_t(out.tellp()) < offset) write(zeros.data(), std::min<uint64_t>(zeros.size(), offset - uint64_t(out.tellp())));
    };
    write(&header, sizeof header);
    write(entries.data(), entries.size() * sizeof(ChunkEntry));
    write(all_proxy.vertices.data(), all_proxy.vertices.size() * 12);
    write(all_proxy.indices.data(), all_proxy.indices.size() * 4);
    write(all_proxy.materials.data(), all_proxy.materials.size() * 4);
    std::vector<uint32_t> noise(PAYLOAD / 4);
    uint32_t state = 12345;
    for (auto& v : noise) v = state = state * 1664525u + 1013904223u;
    for (int c = 0; c < GRID * GRID; ++c) {
        pad_to(entries[c].offset);
        write(detail[c].vertices.data(), detail[c].vertices.size() * 12);
        write(detail[c].indices.data(), detail[c].indices.size() * 4);
        write(detail[c].materials.data(), detail[c].materials.size() * 4);
        pad_to(entries[c].payload_offset);
        write(noise.data(), PAYLOAD);
    }
    uint64_t max_geo = 0;
    uint32_t max_tris = 0;
    for (auto& e : entries) { max_geo = std::max(max_geo, e.geometry_bytes()); max_tris = std::max(max_tris, e.triangles); }
    std::printf("pack: %.2f GB, %d chunks of %.0f m, detail triangles %.1f M (largest chunk %u, %.1f MB geometry), proxy triangles %u\n",
                double(at) / 1e9, GRID * GRID, CHUNK, double(total_tris) / 1e6, max_tris, double(max_geo) / 1e6, header.proxy_triangles);
}

// ---- Device ----

struct Buffer {
    ComPtr<ID3D12Resource> res;
    D3D12_GPU_VIRTUAL_ADDRESS address{};
    std::byte* ptr{};
};
enum class Memory { Device, Upload, Readback };

struct Gpu {
    ComPtr<ID3D12Device5> device;
    ComPtr<ID3D12CommandQueue> queue, copy_queue;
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
        D3D12_COMMAND_QUEUE_DESC qd{D3D12_COMMAND_LIST_TYPE_DIRECT};
        CHECK(device->CreateCommandQueue(&qd, IID_PPV_ARGS(&queue)));
        qd.Type = D3D12_COMMAND_LIST_TYPE_COPY;
        CHECK(device->CreateCommandQueue(&qd, IID_PPV_ARGS(&copy_queue)));
        CHECK(device->CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT, IID_PPV_ARGS(&allocator)));
        CHECK(device->CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, allocator.Get(), nullptr, IID_PPV_ARGS(&cmd)));
        CHECK(cmd->Close());
        CHECK(device->CreateFence(0, D3D12_FENCE_FLAG_NONE, IID_PPV_ARGS(&fence)));
        event = CreateEventW(nullptr, FALSE, FALSE, nullptr);
        D3D12_QUERY_HEAP_DESC qh{D3D12_QUERY_HEAP_TYPE_TIMESTAMP, 4, 0};
        CHECK(device->CreateQueryHeap(&qh, IID_PPV_ARGS(&queries)));
        query_readback = buffer(32, Memory::Readback);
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

    Buffer upload(const void* data, size_t bytes) const {
        Buffer staging = buffer(bytes, Memory::Upload);
        std::memcpy(staging.ptr, data, bytes);
        Buffer out = buffer(bytes, Memory::Device);
        submit([&] { cmd->CopyBufferRegion(out.res.Get(), 0, staging.res.Get(), 0, bytes); });
        return out;
    }
};

// ---- Streaming ----

constexpr int SLOTS = 64;         // chunks of detail resident at most (one texture slot each)
constexpr uint64_t GEOMETRY_POOL = 500ull << 20;
constexpr uint64_t BLAS_POOL = 1200ull << 20;
constexpr int IN_FLIGHT = 6;      // chunk reads at once
constexpr float VISIBLE = 350.0f; // detail must be there within this distance
constexpr float LOAD = 500.0f;    // start loading at this distance
constexpr float UNLOAD = 600.0f;
constexpr int BUILDS_PER_FRAME = 1;

struct Chunk {
    enum State { Absent, Reading, Copying, ReadyToBuild, Resident } state = Absent;
    int slot = -1;
    double requested = 0;
    uint64_t geo_at = 0, geo_size = 0, blas_at = 0, blas_size = 0;
    Buffer blas; // released when the chunk is unloaded
};

// First-fit ranges inside one big buffer, so each chunk takes only what it needs.
struct Pool {
    std::map<uint64_t, uint64_t> spans; // free: offset -> size
    uint64_t used = 0, peak = 0;
    explicit Pool(uint64_t size) { spans[0] = size; }
    bool take(uint64_t size, uint64_t& at) {
        for (auto it = spans.begin(); it != spans.end(); ++it)
            if (it->second >= size) {
                at = it->first;
                uint64_t left = it->second - size;
                spans.erase(it);
                if (left) spans[at + size] = left;
                used += size;
                peak = std::max(peak, used);
                return true;
            }
        return false;
    }
    void give(uint64_t at, uint64_t size) {
        used -= size;
        auto next = spans.lower_bound(at);
        if (next != spans.end() && at + size == next->first) {
            size += next->second;
            next = spans.erase(next);
        }
        if (next != spans.begin()) {
            auto before = std::prev(next);
            if (before->first + before->second == at) {
                before->second += size;
                return;
            }
        }
        spans[at] = size;
    }
};

struct Request {           // one chunk read in flight
    int chunk = -1;
    OVERLAPPED io[2]{};
    bool issued = false;
    uint64_t wait = 0;     // DirectStorage fence value
    Buffer staging;        // used by the overlapped path
    ComPtr<ID3D12CommandAllocator> allocator;
    ComPtr<ID3D12GraphicsCommandList> list;
    uint64_t copy_value = 0;
};

struct Slot { uint32_t vertexOffset, indexOffset, materialOffset, pad; };

struct Camera { float eye[4], right[4], up[4], forward[4]; uint32_t width, height, pad[2]; };

static Camera camera_at(float t, uint32_t w, uint32_t h) {
    // Straight across the slice, corner to corner, at 100 m/s and 40 m up.
    float dir = 0.70710678f, start = -900.0f;
    float x = start + 100.0f * t * dir, z = start + 100.0f * t * dir;
    Float3 f{dir * 0.97f, -0.243f, dir * 0.97f};
    Float3 r{-dir, 0, dir};
    Float3 u{r.y * f.z - r.z * f.y, r.z * f.x - r.x * f.z, r.x * f.y - r.y * f.x};
    float tx = 0.8f, ty = 0.8f * float(h) / float(w);
    return {{x, 40, z, 0}, {r.x * tx, r.y * tx, r.z * tx, 0}, {u.x * ty, u.y * ty, u.z * ty, 0}, {f.x, f.y, f.z, 0}, w, h, {0, 0}};
}

struct World {
    const Gpu& g;
    bool use_direct_storage;
    std::vector<ChunkEntry> entries;
    std::vector<Chunk> chunks;
    std::vector<int> free_slots;
    std::array<Request, IN_FLIGHT> requests;

    HANDLE file = INVALID_HANDLE_VALUE;
    ComPtr<IDStorageFactory> factory;
    ComPtr<IDStorageFile> ds_file;
    ComPtr<IDStorageQueue> ds_queue;
    ComPtr<ID3D12Fence> ds_fence, copy_fence;
    uint64_t ds_value = 0, copy_value = 0;

    Pool geo_pool{GEOMETRY_POOL}, blas_space{BLAS_POOL};
    std::vector<uint64_t> blas_bytes; // per chunk, from the driver
    uint64_t largest_geo = 0, scratch_bytes = 0;
    int pool_full = 0;
    const bool pooled_blas = std::getenv("STREAM_POOLED_BLAS") != nullptr;
    D3D12_GPU_VIRTUAL_ADDRESS blas_address(const Chunk& k) const {
        return pooled_blas ? blas_pool.address + k.blas_at : k.blas.address;
    }
    Buffer detail, payload, blas_pool, blas_scratch, proxy_geo, tlas, tlas_scratch, instances;
    std::vector<Buffer> proxy_blas;
    Buffer detail_slots, proxy_slots, frame_cb, output, counters, counters_read, zeros, image_read;
    ComPtr<ID3D12RootSignature> root;
    ComPtr<ID3D12PipelineState> pipeline;
    std::vector<double> load_ms;
    uint64_t bytes_read = 0;
    static constexpr uint32_t W = 1920, H = 1080;

    World(const Gpu& g, const std::wstring& pack, const char* shader, bool ds) : g(g), use_direct_storage(ds) {
        std::ifstream in(pack.c_str(), std::ios::binary);
        PackHeader header{};
        in.read(reinterpret_cast<char*>(&header), sizeof header);
        if (!in || header.magic != PACK_MAGIC) { std::fprintf(stderr, "bad pack\n"); std::exit(1); }
        entries.resize(header.chunks);
        in.read(reinterpret_cast<char*>(entries.data()), std::streamsize(entries.size() * sizeof(ChunkEntry)));
        std::vector<char> proxy(header.proxy_vertices * 12ull + header.proxy_triangles * 16ull);
        in.read(proxy.data(), std::streamsize(proxy.size()));
        chunks.resize(header.chunks);
        for (int i = SLOTS - 1; i >= 0; --i) free_slots.push_back(i);

        // Everything the stream needs is allocated once, before the flight.
        D3D12_RAYTRACING_ACCELERATION_STRUCTURE_PREBUILD_INFO info{};
        for (auto& e : entries) {
            auto geo = geometry(0, e.vertices, 0, e.triangles);
            auto in_desc = blas_inputs(&geo);
            g.device->GetRaytracingAccelerationStructurePrebuildInfo(&in_desc, &info);
            blas_bytes.push_back(align_up(info.ResultDataMaxSizeInBytes, 256));
            scratch_bytes = std::max(scratch_bytes, align_up(info.ScratchDataSizeInBytes, 256));
            largest_geo = std::max(largest_geo, align_up(e.geometry_bytes(), 4096));
        }
        detail = g.buffer(GEOMETRY_POOL, Memory::Device);
        payload = g.buffer(uint64_t(PAYLOAD) * SLOTS, Memory::Device);
        if (pooled_blas) blas_pool = g.buffer(BLAS_POOL, Memory::Device, D3D12_RESOURCE_STATE_RAYTRACING_ACCELERATION_STRUCTURE);
        blas_scratch = g.buffer(scratch_bytes * BUILDS_PER_FRAME, Memory::Device);

        // Proxy world: coarse geometry for every chunk, resident from the start.
        proxy_geo = g.upload(proxy.data(), proxy.size());
        uint64_t vbytes = header.proxy_vertices * 12ull, ibytes = header.proxy_triangles * 12ull;
        std::vector<Slot> pslots;
        for (auto& e : entries) {
            Slot s{e.proxy_vertex_first * 12, uint32_t(vbytes + e.proxy_index_first * 4ull),
                   uint32_t(vbytes + ibytes + e.proxy_index_first / 3 * 4ull), 0};
            pslots.push_back(s);
            auto geo = geometry(proxy_geo.address + s.vertexOffset, e.proxy_vertices, proxy_geo.address + s.indexOffset, e.proxy_triangles);
            proxy_blas.push_back(build_static(geo));
        }
        proxy_slots = g.upload(pslots.data(), pslots.size() * sizeof(Slot));
        detail_slots = g.buffer(SLOTS * sizeof(Slot), Memory::Upload);

        instances = g.buffer(entries.size() * sizeof(D3D12_RAYTRACING_INSTANCE_DESC), Memory::Upload);
        auto top = tlas_inputs();
        g.device->GetRaytracingAccelerationStructurePrebuildInfo(&top, &info);
        tlas = g.buffer(info.ResultDataMaxSizeInBytes, Memory::Device, D3D12_RESOURCE_STATE_RAYTRACING_ACCELERATION_STRUCTURE);
        tlas_scratch = g.buffer(info.ScratchDataSizeInBytes, Memory::Device);

        frame_cb = g.buffer(256, Memory::Upload);
        output = g.buffer(uint64_t(W) * H * 4, Memory::Device);
        image_read = g.buffer(uint64_t(W) * H * 4, Memory::Readback);
        counters = g.buffer(16, Memory::Device);
        counters_read = g.buffer(16, Memory::Readback);
        zeros = g.buffer(16, Memory::Upload);
        std::memset(zeros.ptr, 0, 16);
        create_pipeline(shader);

        CHECK(g.device->CreateFence(0, D3D12_FENCE_FLAG_NONE, IID_PPV_ARGS(&copy_fence)));
        for (auto& r : requests) {
            if (!ds) r.staging = g.buffer(largest_geo + PAYLOAD, Memory::Upload);
            CHECK(g.device->CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_COPY, IID_PPV_ARGS(&r.allocator)));
            CHECK(g.device->CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_COPY, r.allocator.Get(), nullptr, IID_PPV_ARGS(&r.list)));
            CHECK(r.list->Close());
            for (auto& o : r.io) o.hEvent = CreateEventW(nullptr, TRUE, FALSE, nullptr);
        }
        if (ds) {
            CHECK(DStorageGetFactory(IID_PPV_ARGS(&factory)));
            CHECK(factory->SetStagingBufferSize(64u << 20));
            CHECK(factory->OpenFile(pack.c_str(), IID_PPV_ARGS(&ds_file)));
            DSTORAGE_QUEUE_DESC qd{};
            qd.Capacity = DSTORAGE_MAX_QUEUE_CAPACITY;
            qd.Priority = DSTORAGE_PRIORITY_NORMAL;
            qd.SourceType = DSTORAGE_REQUEST_SOURCE_FILE;
            qd.Device = g.device.Get();
            CHECK(factory->CreateQueue(&qd, IID_PPV_ARGS(&ds_queue)));
            CHECK(g.device->CreateFence(0, D3D12_FENCE_FLAG_NONE, IID_PPV_ARGS(&ds_fence)));
        } else {
            // No OS page cache: every read really comes from the drive.
            file = CreateFileW(pack.c_str(), GENERIC_READ, FILE_SHARE_READ, nullptr, OPEN_EXISTING,
                               FILE_FLAG_NO_BUFFERING | FILE_FLAG_OVERLAPPED, nullptr);
            if (file == INVALID_HANDLE_VALUE) { std::fprintf(stderr, "open failed %lu\n", GetLastError()); std::exit(1); }
        }
    }
    ~World() {
        if (file != INVALID_HANDLE_VALUE) CloseHandle(file);
        for (auto& r : requests)
            for (auto& o : r.io) CloseHandle(o.hEvent);
    }

    static D3D12_RAYTRACING_GEOMETRY_DESC geometry(D3D12_GPU_VIRTUAL_ADDRESS v, uint32_t nv, D3D12_GPU_VIRTUAL_ADDRESS i, uint32_t nt) {
        D3D12_RAYTRACING_GEOMETRY_DESC geo{};
        geo.Type = D3D12_RAYTRACING_GEOMETRY_TYPE_TRIANGLES;
        geo.Flags = D3D12_RAYTRACING_GEOMETRY_FLAG_OPAQUE;
        geo.Triangles = {0, DXGI_FORMAT_R32_UINT, DXGI_FORMAT_R32G32B32_FLOAT, nt * 3, nv, i, {v, 12}};
        return geo;
    }
    static D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS blas_inputs(const D3D12_RAYTRACING_GEOMETRY_DESC* geo) {
        D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS in{};
        in.Type = D3D12_RAYTRACING_ACCELERATION_STRUCTURE_TYPE_BOTTOM_LEVEL;
        in.Flags = D3D12_RAYTRACING_ACCELERATION_STRUCTURE_BUILD_FLAG_PREFER_FAST_TRACE;
        in.NumDescs = 1;
        in.pGeometryDescs = geo;
        return in;
    }
    D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS tlas_inputs() const {
        D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS in{};
        in.Type = D3D12_RAYTRACING_ACCELERATION_STRUCTURE_TYPE_TOP_LEVEL;
        in.Flags = D3D12_RAYTRACING_ACCELERATION_STRUCTURE_BUILD_FLAG_PREFER_FAST_TRACE;
        in.NumDescs = UINT(entries.size());
        in.InstanceDescs = instances.address;
        return in;
    }
    Buffer build_static(const D3D12_RAYTRACING_GEOMETRY_DESC& geo) const {
        auto in = blas_inputs(&geo);
        D3D12_RAYTRACING_ACCELERATION_STRUCTURE_PREBUILD_INFO info{};
        g.device->GetRaytracingAccelerationStructurePrebuildInfo(&in, &info);
        Buffer result = g.buffer(info.ResultDataMaxSizeInBytes, Memory::Device, D3D12_RESOURCE_STATE_RAYTRACING_ACCELERATION_STRUCTURE);
        Buffer scratch = g.buffer(info.ScratchDataSizeInBytes, Memory::Device);
        D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_DESC d{};
        d.DestAccelerationStructureData = result.address;
        d.Inputs = in;
        d.ScratchAccelerationStructureData = scratch.address;
        g.submit([&] { g.cmd->BuildRaytracingAccelerationStructure(&d, 0, nullptr); });
        return result;
    }

    void create_pipeline(const char* shader) {
        std::vector<D3D12_ROOT_PARAMETER> p;
        auto add = [&](D3D12_ROOT_PARAMETER_TYPE type, uint32_t reg) {
            D3D12_ROOT_PARAMETER x{};
            x.ParameterType = type;
            x.Descriptor = {reg, 0};
            p.push_back(x);
        };
        add(D3D12_ROOT_PARAMETER_TYPE_CBV, 0);
        for (uint32_t i = 0; i < 6; ++i) add(D3D12_ROOT_PARAMETER_TYPE_SRV, i);
        for (uint32_t i = 0; i < 2; ++i) add(D3D12_ROOT_PARAMETER_TYPE_UAV, i);
        D3D12_ROOT_SIGNATURE_DESC desc{UINT(p.size()), p.data()};
        ComPtr<ID3DBlob> blob, error;
        CHECK(D3D12SerializeRootSignature(&desc, D3D_ROOT_SIGNATURE_VERSION_1, &blob, &error));
        CHECK(g.device->CreateRootSignature(0, blob->GetBufferPointer(), blob->GetBufferSize(), IID_PPV_ARGS(&root)));
        std::ifstream in(shader, std::ios::binary | std::ios::ate);
        if (!in) { std::fprintf(stderr, "missing shader\n"); std::exit(1); }
        std::vector<char> code(static_cast<size_t>(in.tellg()));
        in.seekg(0);
        in.read(code.data(), std::streamsize(code.size()));
        D3D12_COMPUTE_PIPELINE_STATE_DESC pd{};
        pd.pRootSignature = root.Get();
        pd.CS = {code.data(), code.size()};
        CHECK(g.device->CreateComputePipelineState(&pd, IID_PPV_ARGS(&pipeline)));
    }

    float distance(int c, float x, float z) const {
        float x0 = ORIGIN + float(c % GRID) * CHUNK, z0 = ORIGIN + float(c / GRID) * CHUNK;
        float dx = x - std::clamp(x, x0, x0 + CHUNK), dz = z - std::clamp(z, z0, z0 + CHUNK);
        return std::sqrt(dx * dx + dz * dz);
    }

    // Start a read for one chunk into request r.
    void start(Request& r, int c) {
        const ChunkEntry& e = entries[c];
        Chunk& k = chunks[c];
        k.geo_size = align_up(e.geometry_bytes(), 4096);
        k.blas_size = blas_bytes[c];
        if (!geo_pool.take(k.geo_size, k.geo_at)) { ++pool_full; return; }
        if (!blas_space.take(k.blas_size, k.blas_at)) { geo_pool.give(k.geo_at, k.geo_size); ++pool_full; return; }
        if (!pooled_blas)
            k.blas = g.buffer(k.blas_size, Memory::Device, D3D12_RESOURCE_STATE_RAYTRACING_ACCELERATION_STRUCTURE);
        k.slot = free_slots.back();
        free_slots.pop_back();
        k.state = Chunk::Reading;
        k.requested = now_ms();
        r.chunk = c;
        uint64_t geo = align_up(e.geometry_bytes(), 4096);
        bytes_read += geo + PAYLOAD;
        if (use_direct_storage) {
            auto enqueue = [&](uint64_t offset, uint32_t size, ID3D12Resource* to, uint64_t at) {
                DSTORAGE_REQUEST q{};
                q.Options.SourceType = DSTORAGE_REQUEST_SOURCE_FILE;
                q.Options.DestinationType = DSTORAGE_REQUEST_DESTINATION_BUFFER;
                q.Source.File = {ds_file.Get(), offset, size};
                q.Destination.Buffer = {to, at, size};
                q.UncompressedSize = size;
                ds_queue->EnqueueRequest(&q);
            };
            enqueue(e.offset, uint32_t(e.geometry_bytes()), detail.res.Get(), k.geo_at);
            enqueue(e.payload_offset, PAYLOAD, payload.res.Get(), uint64_t(k.slot) * PAYLOAD);
            ds_queue->EnqueueSignal(ds_fence.Get(), r.wait = ++ds_value);
            ds_queue->Submit();
        } else {
            auto read = [&](int i, uint64_t offset, void* to, DWORD size) {
                HANDLE event = r.io[i].hEvent;
                r.io[i] = {};
                r.io[i].hEvent = event;
                r.io[i].Offset = DWORD(offset);
                r.io[i].OffsetHigh = DWORD(offset >> 32);
                if (!ReadFile(file, to, size, nullptr, &r.io[i]) && GetLastError() != ERROR_IO_PENDING) {
                    std::fprintf(stderr, "read failed %lu\n", GetLastError());
                    std::exit(1);
                }
            };
            read(0, e.offset, r.staging.ptr, DWORD(geo));
            read(1, e.payload_offset, r.staging.ptr + largest_geo, PAYLOAD);
        }
        r.issued = true;
    }

    // Move finished reads along: disk -> staging -> GPU copy -> ready to build.
    void poll() {
        for (auto& r : requests) {
            if (r.chunk < 0) continue;
            Chunk& k = chunks[r.chunk];
            if (k.state == Chunk::Reading) {
                if (use_direct_storage) {
                    if (ds_fence->GetCompletedValue() >= r.wait) k.state = Chunk::ReadyToBuild;
                } else if (HasOverlappedIoCompleted(&r.io[0]) && HasOverlappedIoCompleted(&r.io[1])) {
                    CHECK(r.allocator->Reset());
                    CHECK(r.list->Reset(r.allocator.Get(), nullptr));
                    r.list->CopyBufferRegion(detail.res.Get(), k.geo_at, r.staging.res.Get(), 0,
                                             entries[r.chunk].geometry_bytes());
                    r.list->CopyBufferRegion(payload.res.Get(), uint64_t(k.slot) * PAYLOAD, r.staging.res.Get(), largest_geo, PAYLOAD);
                    CHECK(r.list->Close());
                    ID3D12CommandList* lists[] = {r.list.Get()};
                    g.copy_queue->ExecuteCommandLists(1, lists);
                    CHECK(g.copy_queue->Signal(copy_fence.Get(), r.copy_value = ++copy_value));
                    k.state = Chunk::Copying;
                }
            } else if (k.state == Chunk::Copying && copy_fence->GetCompletedValue() >= r.copy_value) {
                k.state = Chunk::ReadyToBuild;
            }
        }
    }

    void schedule(float x, float z) {
        std::vector<std::pair<float, int>> wanted;
        for (int c = 0; c < int(chunks.size()); ++c) {
            float d = distance(c, x, z);
            if (chunks[c].state == Chunk::Resident && d > UNLOAD) {
                free_slots.push_back(chunks[c].slot);
                geo_pool.give(chunks[c].geo_at, chunks[c].geo_size);
                blas_space.give(chunks[c].blas_at, chunks[c].blas_size);
                chunks[c] = {};
            } else if (chunks[c].state == Chunk::Absent && d < LOAD) {
                wanted.push_back({d, c});
            }
        }
        std::sort(wanted.begin(), wanted.end());
        size_t next = 0;
        for (auto& r : requests)
            if (r.chunk < 0 && next < wanted.size() && !free_slots.empty()) start(r, wanted[next++].second);
    }

    struct FrameStats { double cpu_ms, schedule_ms, submit_ms, gpu_ms, build_ms, tlas_ms, trace_ms; uint32_t built_tris; int missing, built; uint32_t holes, detail_px, proxy_px; };

    FrameStats frame(float t) {
        double begin = now_ms();
        Camera cam = camera_at(t, W, H);
        float x = cam.eye[0], z = cam.eye[2];
        poll();
        schedule(x, z);
        const double scheduled = now_ms();

        // Pick the builds for this frame: nearest first.
        std::vector<std::pair<float, int>> ready;
        for (int i = 0; i < IN_FLIGHT; ++i)
            if (requests[i].chunk >= 0 && chunks[requests[i].chunk].state == Chunk::ReadyToBuild)
                ready.push_back({distance(requests[i].chunk, x, z), i});
        std::sort(ready.begin(), ready.end());
        if (ready.size() > BUILDS_PER_FRAME) ready.resize(BUILDS_PER_FRAME);

        auto* slots = reinterpret_cast<Slot*>(detail_slots.ptr);
        std::array<uint32_t, IN_FLIGHT> built_triangles{};
        for (auto [d, i] : ready) {
            int c = requests[i].chunk;
            const ChunkEntry& e = entries[c];
            built_triangles[i] = e.triangles;
            uint32_t base = uint32_t(chunks[c].geo_at);
            slots[chunks[c].slot] = {base, base + e.vertices * 12, base + e.vertices * 12 + e.triangles * 12, 0};
        }

        auto* inst = reinterpret_cast<D3D12_RAYTRACING_INSTANCE_DESC*>(instances.ptr);
        for (int c = 0; c < int(chunks.size()); ++c) {
            bool resident = chunks[c].state == Chunk::Resident;
            for (auto [d, i] : ready) resident |= requests[i].chunk == c;
            D3D12_RAYTRACING_INSTANCE_DESC d{};
            d.Transform[0][0] = d.Transform[1][1] = d.Transform[2][2] = 1;
            d.InstanceMask = 0xff;
            d.InstanceID = resident ? UINT(chunks[c].slot) : 0x800000u | UINT(c);
            d.AccelerationStructure = resident ? blas_address(chunks[c]) : proxy_blas[c].address;
            inst[c] = d;
        }
        std::memcpy(frame_cb.ptr, &cam, sizeof cam);

        const double recording = now_ms();
        g.submit([&] {
            auto* cmd = g.cmd.Get();
            cmd->EndQuery(g.queries.Get(), D3D12_QUERY_TYPE_TIMESTAMP, 0);
            cmd->CopyBufferRegion(counters.res.Get(), 0, zeros.res.Get(), 0, 16);
            uint64_t scratch_step = blas_scratch.res->GetDesc().Width / BUILDS_PER_FRAME;
            int n = 0;
            for (auto [d, i] : ready) {
                int c = requests[i].chunk;
                const ChunkEntry& e = entries[c];
                uint64_t base = detail.address + chunks[c].geo_at;
                auto geo = geometry(base, e.vertices, base + e.vertices * 12ull, e.triangles);
                D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_DESC b{};
                b.DestAccelerationStructureData = blas_address(chunks[c]);
                b.Inputs = blas_inputs(&geo);
                b.ScratchAccelerationStructureData = blas_scratch.address + uint64_t(n++) * scratch_step;
                cmd->BuildRaytracingAccelerationStructure(&b, 0, nullptr);
            }
            g.barrier();
            cmd->EndQuery(g.queries.Get(), D3D12_QUERY_TYPE_TIMESTAMP, 1);
            D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_DESC top{};
            top.DestAccelerationStructureData = tlas.address;
            top.Inputs = tlas_inputs();
            top.ScratchAccelerationStructureData = tlas_scratch.address;
            cmd->BuildRaytracingAccelerationStructure(&top, 0, nullptr);
            g.barrier();
            cmd->EndQuery(g.queries.Get(), D3D12_QUERY_TYPE_TIMESTAMP, 2);
            cmd->SetComputeRootSignature(root.Get());
            cmd->SetPipelineState(pipeline.Get());
            cmd->SetComputeRootConstantBufferView(0, frame_cb.address);
            D3D12_GPU_VIRTUAL_ADDRESS srv[] = {tlas.address, detail.address, proxy_geo.address, detail_slots.address, proxy_slots.address, payload.address};
            for (UINT i = 0; i < 6; ++i) cmd->SetComputeRootShaderResourceView(1 + i, srv[i]);
            cmd->SetComputeRootUnorderedAccessView(7, output.address);
            cmd->SetComputeRootUnorderedAccessView(8, counters.address);
            cmd->Dispatch((W + 7) / 8, (H + 7) / 8, 1);
            g.barrier();
            cmd->CopyBufferRegion(counters_read.res.Get(), 0, counters.res.Get(), 0, 16);
            cmd->EndQuery(g.queries.Get(), D3D12_QUERY_TYPE_TIMESTAMP, 3);
            cmd->ResolveQueryData(g.queries.Get(), D3D12_QUERY_TYPE_TIMESTAMP, 0, 4, g.query_readback.res.Get(), 0);
        });

        for (auto [d, i] : ready) {
            Chunk& k = chunks[requests[i].chunk];
            k.state = Chunk::Resident;
            load_ms.push_back(now_ms() - k.requested);
            requests[i].chunk = -1;
        }
        FrameStats s{};
        s.schedule_ms = scheduled - begin;
        s.submit_ms = now_ms() - recording;
        s.built = int(ready.size());
        for (int c = 0; c < int(chunks.size()); ++c)
            if (chunks[c].state != Chunk::Resident && distance(c, x, z) < VISIBLE) ++s.missing;
        uint64_t stamps[4];
        std::memcpy(stamps, g.query_readback.ptr, 32);
        auto ms = [&](int a, int b) { return double(stamps[b] - stamps[a]) / g.frequency * 1e3; };
        s.gpu_ms = ms(0, 3); s.build_ms = ms(0, 1); s.tlas_ms = ms(1, 2); s.trace_ms = ms(2, 3);
        for (auto [d, i] : ready) s.built_tris += built_triangles[i];
        uint32_t c[3];
        std::memcpy(c, counters_read.ptr, 12);
        s.holes = c[0]; s.detail_px = c[1]; s.proxy_px = c[2];
        s.cpu_ms = now_ms() - begin;
        return s;
    }

    void save(const std::string& path) const {
        g.submit([&] { g.cmd->CopyBufferRegion(image_read.res.Get(), 0, output.res.Get(), 0, uint64_t(W) * H * 4); });
        std::ofstream out(path, std::ios::binary);
        out << "P6\n" << W << " " << H << "\n255\n";
        for (size_t i = 0; i < size_t(W) * H; ++i) out.write(reinterpret_cast<const char*>(image_read.ptr + i * 4), 3);
    }
};

// Builds single chunks repeatedly, outside streaming, to see what a build costs.
static void bench(const Gpu& g, const std::wstring& pack) {
    std::ifstream in(pack.c_str(), std::ios::binary);
    PackHeader header{};
    in.read(reinterpret_cast<char*>(&header), sizeof header);
    std::vector<ChunkEntry> entries(header.chunks);
    in.read(reinterpret_cast<char*>(entries.data()), std::streamsize(entries.size() * sizeof(ChunkEntry)));
    std::printf("chunk,triangles,flags,build1_ms,build2_ms,build3_ms,result_MB\n");
    for (int c : {119, 120, 135, 136, 0}) {
        const ChunkEntry& e = entries[c];
        std::vector<char> data(e.geometry_bytes());
        in.seekg(std::streamoff(e.offset));
        in.read(data.data(), std::streamsize(data.size()));
        Buffer geo_data = g.upload(data.data(), data.size());
        for (auto [label, flags] : {std::pair{"fast-trace", D3D12_RAYTRACING_ACCELERATION_STRUCTURE_BUILD_FLAG_PREFER_FAST_TRACE},
                                    std::pair{"fast-build", D3D12_RAYTRACING_ACCELERATION_STRUCTURE_BUILD_FLAG_PREFER_FAST_BUILD}}) {
            auto geo = World::geometry(geo_data.address, e.vertices, geo_data.address + e.vertices * 12ull, e.triangles);
            auto inputs = World::blas_inputs(&geo);
            inputs.Flags = flags;
            D3D12_RAYTRACING_ACCELERATION_STRUCTURE_PREBUILD_INFO info{};
            g.device->GetRaytracingAccelerationStructurePrebuildInfo(&inputs, &info);
            Buffer result = g.buffer(info.ResultDataMaxSizeInBytes, Memory::Device, D3D12_RESOURCE_STATE_RAYTRACING_ACCELERATION_STRUCTURE);
            Buffer scratch = g.buffer(info.ScratchDataSizeInBytes, Memory::Device);
            double ms[3];
            for (double& m : ms) {
                g.submit([&] {
                    D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_DESC d{};
                    d.DestAccelerationStructureData = result.address;
                    d.Inputs = inputs;
                    d.ScratchAccelerationStructureData = scratch.address;
                    g.cmd->EndQuery(g.queries.Get(), D3D12_QUERY_TYPE_TIMESTAMP, 0);
                    g.cmd->BuildRaytracingAccelerationStructure(&d, 0, nullptr);
                    g.barrier();
                    g.cmd->EndQuery(g.queries.Get(), D3D12_QUERY_TYPE_TIMESTAMP, 1);
                    g.cmd->ResolveQueryData(g.queries.Get(), D3D12_QUERY_TYPE_TIMESTAMP, 0, 2, g.query_readback.res.Get(), 0);
                });
                uint64_t stamps[2];
                std::memcpy(stamps, g.query_readback.ptr, 16);
                m = double(stamps[1] - stamps[0]) / g.frequency * 1e3;
            }
            std::printf("%d,%u,%s,%.2f,%.2f,%.2f,%.1f\n", c, e.triangles, label, ms[0], ms[1], ms[2],
                        double(info.ResultDataMaxSizeInBytes) / 1e6);
        }
    }
}

static double percentile(std::vector<double> v, double p) {
    if (v.empty()) return 0;
    std::sort(v.begin(), v.end());
    return v[size_t(double(v.size() - 1) * p)];
}

static void fly(const Gpu& g, const std::wstring& pack, const char* shader, const std::string& images, bool ds) {
    const char* name = ds ? "DirectStorage" : "unbuffered overlapped";
    World w(g, pack, shader, ds);
    // Loading screen: fill the start position, then the flight begins.
    for (int i = 0; i < 2000; ++i) {
        auto s = w.frame(0);
        bool busy = false;
        for (auto& r : w.requests) busy |= r.chunk >= 0;
        if (s.missing == 0 && !busy) break;
        Sleep(1);
    }
    w.load_ms.clear();
    w.bytes_read = 0;

    std::vector<double> cpu, gpu, interval, build, tlas, trace;
    int slow_with_build = 0, shown = 0;
    int over = 0, frames_missing = 0, worst_missing = 0, built = 0;
    uint64_t holes = 0, proxy_px = 0, detail_px = 0;
    const float seconds = 25.0f; // 2.5 km
    const int frames = int(seconds * 60);
    HANDLE timer = CreateWaitableTimerExW(nullptr, nullptr, CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, TIMER_ALL_ACCESS);
    double start = now_ms(), last = start;
    for (int i = 0; i < frames; ++i) {
        auto s = w.frame(std::getenv("STREAM_STILL") ? 0.0f : float(i) / 60.0f); // still: nothing streams
        cpu.push_back(s.cpu_ms);
        build.push_back(s.build_ms);
        tlas.push_back(s.tlas_ms);
        trace.push_back(s.trace_ms);
        if (s.cpu_ms > 33.0) {
            slow_with_build += s.built > 0;
            if (shown++ < 8)
                std::printf("slow frame %d: work=%.1f start_reads=%.1f submit_and_wait=%.1f gpu_build=%.1f gpu_tlas=%.1f gpu_trace=%.1f "
                            "built_triangles=%u\n", i, s.cpu_ms, s.schedule_ms, s.submit_ms, s.build_ms, s.tlas_ms, s.trace_ms, s.built_tris);
        }
        gpu.push_back(s.gpu_ms);
        over += s.cpu_ms > 33.0;
        frames_missing += s.missing > 0;
        worst_missing = std::max(worst_missing, s.missing);
        built += s.built;
        holes += s.holes;
        proxy_px += s.proxy_px;
        detail_px += s.detail_px;
        if (i == frames / 2) w.save(images + (ds ? "/flight-ds.ppm" : "/flight-overlapped.ppm"));
        // Hold 60 frames a second so the drive gets the same time per frame.
        double wait = start + double(i + 1) * 1000.0 / 60.0 - now_ms();
        if (wait > 0.2) {
            LARGE_INTEGER due;
            due.QuadPart = -LONGLONG(wait * 10000.0);
            SetWaitableTimer(timer, &due, 0, nullptr, nullptr, FALSE);
            WaitForSingleObject(timer, INFINITE);
        }
        double t = now_ms();
        if (i != frames / 2 && i != frames / 2 + 1) interval.push_back(t - last); // the screenshot frame is not counted
        last = t;
    }
    CloseHandle(timer);
    double total_s = (now_ms() - start) / 1000.0;
    std::printf("%s,frames=%d,seconds=%.1f,work_p50_ms=%.2f,work_p99_ms=%.2f,work_max_ms=%.2f,frames_over_33ms=%d,"
                "interval_max_ms=%.2f,gpu_p99_ms=%.2f\n",
                name, frames, total_s, percentile(cpu, 0.5), percentile(cpu, 0.99), percentile(cpu, 1.0), over,
                percentile(interval, 1.0), percentile(gpu, 0.99));
    std::printf("%s,build_p99_ms=%.2f,build_max_ms=%.2f,tlas_max_ms=%.2f,trace_p99_ms=%.2f,trace_max_ms=%.2f,slow_frames_that_built=%d\n",
                name, percentile(build, 0.99), percentile(build, 1.0), percentile(tlas, 1.0), percentile(trace, 0.99),
                percentile(trace, 1.0), slow_with_build);
    std::printf("%s,chunks_loaded=%d,load_p50_ms=%.0f,load_p99_ms=%.0f,read_MB_per_s=%.0f,frames_with_detail_missing=%d,"
                "worst_chunks_missing=%d,hole_pixels=%llu,proxy_pixel_share=%.4f\n",
                name, built, percentile(w.load_ms, 0.5), percentile(w.load_ms, 0.99), double(w.bytes_read) / 1e6 / total_s,
                frames_missing, worst_missing, static_cast<unsigned long long>(holes),
                double(proxy_px) / double(std::max<uint64_t>(proxy_px + detail_px, 1)));
    ComPtr<IDXGIFactory4> factory;
    ComPtr<IDXGIAdapter3> adapter;
    CHECK(CreateDXGIFactory2(0, IID_PPV_ARGS(&factory)));
    CHECK(factory->EnumAdapterByLuid(g.device->GetAdapterLuid(), IID_PPV_ARGS(&adapter)));
    DXGI_QUERY_VIDEO_MEMORY_INFO video{};
    CHECK(adapter->QueryVideoMemoryInfo(0, DXGI_MEMORY_SEGMENT_GROUP_LOCAL, &video));
    std::printf("memory_MB: geometry_peak=%.0f/%.0f blas_peak=%.0f/%.0f textures=%.0f pool_full=%d "
                "process_video=%.0f os_budget=%.0f\n",
                double(w.geo_pool.peak) / 1e6, double(GEOMETRY_POOL) / 1e6, double(w.blas_space.peak) / 1e6,
                double(BLAS_POOL) / 1e6, double(PAYLOAD) * SLOTS / 1e6, w.pool_full, double(video.CurrentUsage) / 1e6,
                double(video.Budget) / 1e6);
}

int wmain(int argc, wchar_t** argv) {
    auto narrow = [](const wchar_t* s) { std::string out; for (; *s; ++s) out += char(*s); return out; };
    if (argc == 4 && std::wstring(argv[1]) == L"build") {
        build_pack(narrow(argv[2]).c_str(), narrow(argv[3]).c_str());
        return 0;
    }
    if (argc == 3 && std::wstring(argv[1]) == L"bench") {
        Gpu g;
        bench(g, argv[2]);
        return 0;
    }
    if (argc == 5 && std::wstring(argv[1]) == L"run") {
        Gpu g;
        std::printf("device: %s\n", g.name.c_str());
        std::string shader = narrow(argv[3]), images = narrow(argv[4]);
        // DirectStorage needs a full path.
        wchar_t full[MAX_PATH];
        GetFullPathNameW(argv[2], MAX_PATH, full, nullptr);
        for (bool ds : {false, true}) fly(g, full, shader.c_str(), images, ds);
        return 0;
    }
    std::fprintf(stderr, "usage: stream build <scene.bin> <pack.bin> | stream run <pack.bin> <shader.dxil> <image dir>\n");
    return 1;
}
