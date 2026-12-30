// Spike 5 host: loads the Tel Aviv slice, moves 200 cars and their lights,
// runs the lighting passes and times each one. D3D12, ray queries only.
// usage: lighting <scene.bin> <shader dir> <image dir>
#define WIN32_LEAN_AND_MEAN
#define NOMINMAX
#include <windows.h>
#include <d3d12.h>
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
struct Light { Float3 pos; float radius; Float3 color; float pad; };
struct CarState { float cur[4], prev[4]; };
struct Vec2 { float x, z; };
struct Route {
    std::vector<Vec2> points;
    std::vector<float> at; // distance along the route of each point
    float speed{}, offset{};
    void finish() {
        at.assign(1, 0.0f);
        for (size_t i = 1; i < points.size(); ++i)
            at.push_back(at.back() + std::hypot(points[i].x - points[i - 1].x, points[i].z - points[i - 1].z));
    }
    // Position and heading at distance s, driving back and forth.
    std::array<float, 4> sample(float s) const {
        float total = std::max(at.back(), 1.0f);
        float m = std::fmod(s, 2 * total);
        bool back = m > total;
        float d = back ? 2 * total - m : m;
        size_t i = size_t(std::upper_bound(at.begin(), at.end(), d) - at.begin());
        i = std::clamp<size_t>(i, 1, points.size() - 1);
        Vec2 a = points[i - 1], b = points[i];
        float len = std::max(at[i] - at[i - 1], 1e-4f), t = std::clamp((d - at[i - 1]) / len, 0.0f, 1.0f);
        float c = (b.x - a.x) / len, sn = (b.z - a.z) / len;
        if (back) { c = -c; sn = -sn; }
        return {a.x + (b.x - a.x) * t - sn * 1.8f, a.z + (b.z - a.z) * t + c * 1.8f, c, sn}; // keep to the right
    }
};

struct Scene {
    std::vector<Float3> vertices;
    std::vector<uint32_t> indices, materials;
    std::vector<Light> lamps;
    std::vector<Route> cars;
    Route camera;
    uint32_t static_tris{}, car_tris{};

    explicit Scene(const char* path) {
        std::ifstream in(path, std::ios::binary);
        if (!in) { std::fprintf(stderr, "cannot read %s\n", path); std::exit(1); }
        uint32_t h[8];
        auto read = [&](void* p, size_t n) { in.read(static_cast<char*>(p), std::streamsize(n)); };
        read(h, sizeof h);
        if (h[0] != 0x454E4353) { std::fprintf(stderr, "bad scene file\n"); std::exit(1); }
        vertices.resize(h[1]); indices.resize(h[2]); static_tris = h[3]; car_tris = h[4];
        materials.resize(size_t(static_tris) + car_tris); lamps.resize(h[5]); cars.resize(h[6]);
        read(vertices.data(), vertices.size() * 12);
        read(indices.data(), indices.size() * 4);
        read(materials.data(), materials.size() * 4);
        read(lamps.data(), lamps.size() * sizeof(Light));
        for (auto& car : cars) {
            uint32_t n;
            read(&n, 4); read(&car.speed, 4); read(&car.offset, 4);
            car.points.resize(n);
            read(car.points.data(), n * 8);
            car.finish();
        }
        camera.points.resize(h[7]);
        read(camera.points.data(), h[7] * 8);
        camera.finish();
    }
};

// ---- Device ----

struct Buffer {
    ComPtr<ID3D12Resource> res;
    D3D12_GPU_VIRTUAL_ADDRESS address{};
    std::byte* ptr{};
};
enum class Memory { Device, Upload, Readback };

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
        D3D12_COMMAND_QUEUE_DESC qd{D3D12_COMMAND_LIST_TYPE_DIRECT};
        CHECK(device->CreateCommandQueue(&qd, IID_PPV_ARGS(&queue)));
        CHECK(device->CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT, IID_PPV_ARGS(&allocator)));
        CHECK(device->CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, allocator.Get(), nullptr, IID_PPV_ARGS(&cmd)));
        CHECK(cmd->Close());
        CHECK(device->CreateFence(0, D3D12_FENCE_FLAG_NONE, IID_PPV_ARGS(&fence)));
        event = CreateEventW(nullptr, FALSE, FALSE, nullptr);
        D3D12_QUERY_HEAP_DESC qh{D3D12_QUERY_HEAP_TYPE_TIMESTAMP, 16, 0};
        CHECK(device->CreateQueryHeap(&qh, IID_PPV_ARGS(&queries)));
        query_readback = buffer(128, Memory::Readback);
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
};

// ---- Renderer ----

struct Frame {
    float eye[4], right[4], up[4], forward[4];
    float prevEye[4], prevRight[4], prevUp[4], prevForward[4];
    uint32_t width, height, frameIndex, lightCount;
    float gridMin, gridCell;
    uint32_t gridDim, flags;
};

struct View { Float3 eye, target; };

static void basis(const View& v, float aspect, float out[4][4]) {
    auto norm = [](Float3 a) { float l = std::sqrt(a.x * a.x + a.y * a.y + a.z * a.z); return Float3{a.x / l, a.y / l, a.z / l}; };
    auto cross = [](Float3 a, Float3 b) { return Float3{a.y * b.z - a.z * b.y, a.z * b.x - a.x * b.z, a.x * b.y - a.y * b.x}; };
    Float3 f = norm({v.target.x - v.eye.x, v.target.y - v.eye.y, v.target.z - v.eye.z});
    Float3 r = norm(cross(f, {0, 1, 0}));
    Float3 u = cross(r, f);
    float tx = 0.75f, ty = 0.75f / aspect;
    float values[4][4] = {{v.eye.x, v.eye.y, v.eye.z, 0}, {r.x * tx, r.y * tx, r.z * tx, 0}, {u.x * ty, u.y * ty, u.z * ty, 0}, {f.x, f.y, f.z, 0}};
    std::memcpy(out, values, sizeof values);
}

constexpr float GRID_MIN = -1216.0f, GRID_CELL = 16.0f;
constexpr uint32_t GRID_DIM = 152;

struct Renderer {
    const Gpu& g;
    const Scene& scene;
    ComPtr<ID3D12RootSignature> root;
    std::map<std::string, ComPtr<ID3D12PipelineState>> pipelines;

    Buffer vertices, indices, materials, blas_city, blas_car, tlas, tlas_scratch;
    Buffer frame_cb, lights, cells, cell_lights, car_states, instances;
    uint32_t width{}, height{};
    Buffer surfaces[2], res_temporal, res_history, noisy, history[2], filter_a, filter_b, output, guide, sharp, guide_half, readback;
    uint32_t swap = 0, frame_index = 0;
    uint32_t tune = 4 | 16 | 32; // hybrid: 2 bounce rays, even directions, fair average (results-hybrid-tuning.txt)
    float prev_basis[4][4]{};
    std::vector<Light> all_lights;
    std::vector<uint32_t> grid_counts, grid_offsets, grid_items;
    double cpu_update_ms = 0;

    Renderer(const Gpu& g, const Scene& scene, const std::string& shader_dir) : g(g), scene(scene) {
        create_pipelines(shader_dir);
        vertices = g.upload(scene.vertices.data(), scene.vertices.size() * 12);
        indices = g.upload(scene.indices.data(), scene.indices.size() * 4);
        materials = g.upload(scene.materials.data(), scene.materials.size() * 4);
        blas_city = build_blas(0, scene.static_tris);
        blas_car = build_blas(scene.static_tris, scene.car_tris);

        frame_cb = g.buffer(256, Memory::Upload);
        all_lights = scene.lamps;
        all_lights.resize(scene.lamps.size() + scene.cars.size());
        lights = g.buffer(all_lights.size() * sizeof(Light), Memory::Upload);
        cells = g.buffer(GRID_DIM * GRID_DIM * 8, Memory::Upload);
        cell_lights = g.buffer(all_lights.size() * 36 * 4, Memory::Upload);
        car_states = g.buffer(scene.cars.size() * sizeof(CarState), Memory::Upload);
        instances = g.buffer((scene.cars.size() + 1) * sizeof(D3D12_RAYTRACING_INSTANCE_DESC), Memory::Upload);

        auto in = tlas_inputs();
        D3D12_RAYTRACING_ACCELERATION_STRUCTURE_PREBUILD_INFO info{};
        g.device->GetRaytracingAccelerationStructurePrebuildInfo(&in, &info);
        tlas = g.buffer(info.ResultDataMaxSizeInBytes, Memory::Device, D3D12_RESOURCE_STATE_RAYTRACING_ACCELERATION_STRUCTURE);
        tlas_scratch = g.buffer(info.ScratchDataSizeInBytes, Memory::Device);
    }

    void create_pipelines(const std::string& dir) {
        // b0 frame, b1 stage constant, t0..t7, u0..u12
        std::vector<D3D12_ROOT_PARAMETER> p;
        auto add = [&](D3D12_ROOT_PARAMETER_TYPE type, uint32_t reg) {
            D3D12_ROOT_PARAMETER x{};
            x.ParameterType = type;
            x.Descriptor = {reg, 0};
            p.push_back(x);
        };
        add(D3D12_ROOT_PARAMETER_TYPE_CBV, 0);
        D3D12_ROOT_PARAMETER c{};
        c.ParameterType = D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS;
        c.Constants = {1, 0, 1};
        p.push_back(c);
        for (uint32_t i = 0; i < 8; ++i) add(D3D12_ROOT_PARAMETER_TYPE_SRV, i);
        for (uint32_t i = 0; i < 13; ++i) add(D3D12_ROOT_PARAMETER_TYPE_UAV, i);
        D3D12_ROOT_SIGNATURE_DESC desc{UINT(p.size()), p.data()};
        ComPtr<ID3DBlob> blob, error;
        CHECK(D3D12SerializeRootSignature(&desc, D3D_ROOT_SIGNATURE_VERSION_1, &blob, &error));
        CHECK(g.device->CreateRootSignature(0, blob->GetBufferPointer(), blob->GetBufferSize(), IID_PPV_ARGS(&root)));
        for (const char* name : {"primary", "restirTemporal", "restirSpatial", "indirect", "temporalFilter", "atrous", "hybrid", "reference", "composite",
                                "hybridDirect", "hybridBounce", "halfTemporal", "halfAtrous", "compositeHybrid", "referenceGi"}) {
            std::ifstream in(dir + "/" + name + ".dxil", std::ios::binary | std::ios::ate);
            if (!in) { std::fprintf(stderr, "missing shader %s\n", name); std::exit(1); }
            std::vector<char> code(static_cast<size_t>(in.tellg()));
            in.seekg(0);
            in.read(code.data(), std::streamsize(code.size()));
            D3D12_COMPUTE_PIPELINE_STATE_DESC pd{};
            pd.pRootSignature = root.Get();
            pd.CS = {code.data(), code.size()};
            CHECK(g.device->CreateComputePipelineState(&pd, IID_PPV_ARGS(&pipelines[name])));
        }
    }

    Buffer build_blas(uint32_t first_tri, uint32_t tris) const {
        D3D12_RAYTRACING_GEOMETRY_DESC geo{};
        geo.Type = D3D12_RAYTRACING_GEOMETRY_TYPE_TRIANGLES;
        geo.Flags = D3D12_RAYTRACING_GEOMETRY_FLAG_OPAQUE;
        geo.Triangles = {0, DXGI_FORMAT_R32_UINT, DXGI_FORMAT_R32G32B32_FLOAT, tris * 3, UINT(scene.vertices.size()),
                         indices.address + uint64_t(first_tri) * 12, {vertices.address, 12}};
        D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_DESC d{};
        d.Inputs.Type = D3D12_RAYTRACING_ACCELERATION_STRUCTURE_TYPE_BOTTOM_LEVEL;
        d.Inputs.Flags = D3D12_RAYTRACING_ACCELERATION_STRUCTURE_BUILD_FLAG_PREFER_FAST_TRACE;
        d.Inputs.NumDescs = 1;
        d.Inputs.pGeometryDescs = &geo;
        D3D12_RAYTRACING_ACCELERATION_STRUCTURE_PREBUILD_INFO info{};
        g.device->GetRaytracingAccelerationStructurePrebuildInfo(&d.Inputs, &info);
        Buffer result = g.buffer(info.ResultDataMaxSizeInBytes, Memory::Device, D3D12_RESOURCE_STATE_RAYTRACING_ACCELERATION_STRUCTURE);
        Buffer scratch = g.buffer(info.ScratchDataSizeInBytes, Memory::Device);
        d.DestAccelerationStructureData = result.address;
        d.ScratchAccelerationStructureData = scratch.address;
        g.submit([&] { g.cmd->BuildRaytracingAccelerationStructure(&d, 0, nullptr); });
        return result;
    }

    D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS tlas_inputs() const {
        D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS in{};
        in.Type = D3D12_RAYTRACING_ACCELERATION_STRUCTURE_TYPE_TOP_LEVEL;
        in.Flags = D3D12_RAYTRACING_ACCELERATION_STRUCTURE_BUILD_FLAG_PREFER_FAST_TRACE;
        in.NumDescs = UINT(scene.cars.size() + 1);
        in.InstanceDescs = instances.address;
        return in;
    }

    void resize(uint32_t w, uint32_t h) {
        width = w;
        height = h;
        uint64_t n = uint64_t(w) * h;
        for (auto& s : surfaces) s = g.buffer(n * 48, Memory::Device);
        res_temporal = g.buffer(n * 16, Memory::Device);
        res_history = g.buffer(n * 16, Memory::Device);
        noisy = g.buffer(n * 16, Memory::Device);
        for (auto& s : history) s = g.buffer(n * 16, Memory::Device);
        filter_a = g.buffer(n * 16, Memory::Device);
        filter_b = g.buffer(n * 16, Memory::Device);
        output = g.buffer(n * 4, Memory::Device);
        guide = g.buffer(n * 16, Memory::Device);
        sharp = g.buffer(n * 16, Memory::Device);
        guide_half = g.buffer(n * 16, Memory::Device);
        readback = g.buffer(n * 16, Memory::Readback);
        frame_index = 0;
    }

    // Cars, their lights, the light grid and the TLAS instances for time t.
    void update(float t, float previous_t) {
        auto start = std::chrono::steady_clock::now();
        std::vector<CarState> states(scene.cars.size());
        auto* inst = reinterpret_cast<D3D12_RAYTRACING_INSTANCE_DESC*>(instances.ptr);
        D3D12_RAYTRACING_INSTANCE_DESC city{};
        city.Transform[0][0] = city.Transform[1][1] = city.Transform[2][2] = 1;
        city.InstanceMask = 0xff;
        city.AccelerationStructure = blas_city.address;
        inst[0] = city;
        for (size_t i = 0; i < scene.cars.size(); ++i) {
            const Route& r = scene.cars[i];
            auto cur = r.sample(r.offset + r.speed * t), prev = r.sample(r.offset + r.speed * previous_t);
            std::memcpy(states[i].cur, cur.data(), 16);
            std::memcpy(states[i].prev, prev.data(), 16);
            D3D12_RAYTRACING_INSTANCE_DESC d{};
            float c = cur[2], s = cur[3];
            float m[3][4] = {{c, 0, -s, cur[0]}, {0, 1, 0, 0}, {s, 0, c, cur[1]}};
            std::memcpy(d.Transform, m, sizeof m);
            d.InstanceID = scene.static_tris;
            d.InstanceMask = 0xff;
            d.AccelerationStructure = blas_car.address;
            inst[i + 1] = d;
            // One headlight per car, just ahead of the nose.
            all_lights[scene.lamps.size() + i] = {{cur[0] + c * 3.0f, 0.8f, cur[1] + s * 3.0f}, 22.0f, {14.0f, 13.0f, 11.0f}, 0};
        }
        std::memcpy(car_states.ptr, states.data(), states.size() * sizeof(CarState));
        std::memcpy(lights.ptr, all_lights.data(), all_lights.size() * sizeof(Light));

        grid_counts.assign(GRID_DIM * GRID_DIM, 0);
        auto for_cells = [&](const Light& l, auto&& fn) {
            auto cell = [](float v) { return std::clamp(int((v - GRID_MIN) / GRID_CELL), 0, int(GRID_DIM) - 1); };
            for (int z = cell(l.pos.z - l.radius); z <= cell(l.pos.z + l.radius); ++z)
                for (int x = cell(l.pos.x - l.radius); x <= cell(l.pos.x + l.radius); ++x) {
                    float x0 = GRID_MIN + float(x) * GRID_CELL, z0 = GRID_MIN + float(z) * GRID_CELL;
                    float dx = l.pos.x - std::clamp(l.pos.x, x0, x0 + GRID_CELL), dz = l.pos.z - std::clamp(l.pos.z, z0, z0 + GRID_CELL);
                    if (dx * dx + dz * dz < l.radius * l.radius) fn(uint32_t(z) * GRID_DIM + uint32_t(x));
                }
        };
        for (const auto& l : all_lights) for_cells(l, [&](uint32_t c) { ++grid_counts[c]; });
        grid_offsets.assign(GRID_DIM * GRID_DIM, 0);
        uint32_t total = 0;
        auto* cell_out = reinterpret_cast<uint32_t*>(cells.ptr);
        for (size_t c = 0; c < grid_counts.size(); ++c) {
            grid_offsets[c] = total;
            cell_out[c * 2] = total;
            cell_out[c * 2 + 1] = grid_counts[c];
            total += grid_counts[c];
        }
        grid_items.resize(total);
        for (uint32_t i = 0; i < all_lights.size(); ++i)
            for_cells(all_lights[i], [&](uint32_t c) { grid_items[grid_offsets[c]++] = i; });
        if (total * 4ull > cell_lights.res->GetDesc().Width) { std::fprintf(stderr, "light grid overflow\n"); std::exit(1); }
        std::memcpy(cell_lights.ptr, grid_items.data(), total * 4ull);
        cpu_update_ms = std::chrono::duration<double, std::milli>(std::chrono::steady_clock::now() - start).count();
    }

    void bind() const {
        auto* c = g.cmd.Get();
        c->SetComputeRootSignature(root.Get());
        c->SetComputeRootConstantBufferView(0, frame_cb.address);
        D3D12_GPU_VIRTUAL_ADDRESS srv[] = {tlas.address, vertices.address, indices.address, materials.address,
                                           lights.address, cells.address, cell_lights.address, car_states.address};
        for (UINT i = 0; i < 8; ++i) c->SetComputeRootShaderResourceView(2 + i, srv[i]);
        D3D12_GPU_VIRTUAL_ADDRESS uav[] = {surfaces[swap].address, surfaces[1 - swap].address, res_temporal.address, res_history.address,
                                           noisy.address, history[swap].address, history[1 - swap].address,
                                           filter_a.address, filter_b.address, output.address, guide.address,
                                           sharp.address, guide_half.address};
        for (UINT i = 0; i < 13; ++i) c->SetComputeRootUnorderedAccessView(10 + i, uav[i]);
    }

    void pass(const char* name, uint32_t stage = 0) const {
        g.cmd->SetPipelineState(pipelines.at(name).Get());
        g.cmd->SetComputeRoot32BitConstant(1, stage, 0);
        g.cmd->Dispatch((width + 7) / 8, (height + 7) / 8, 1);
        g.barrier();
    }

    void pass_half(const char* name, uint32_t stage = 0) const {
        g.cmd->SetPipelineState(pipelines.at(name).Get());
        g.cmd->SetComputeRoot32BitConstant(1, stage, 0);
        g.cmd->Dispatch((width / 2 + 7) / 8, (height / 2 + 7) / 8, 1);
        g.barrier();
    }

    enum class Mode { PathTraced, PathTracedNoGi, Hybrid, Reference, Hybrid2, ReferenceGi };

    // Renders one frame and returns named GPU pass times in milliseconds.
    std::vector<std::pair<std::string, double>> render(const View& view, Mode mode) {
        Frame f{};
        float cur[4][4];
        basis(view, float(width) / float(height), cur);
        if (frame_index == 0) std::memcpy(prev_basis, cur, sizeof cur);
        std::memcpy(f.eye, cur, sizeof cur);
        std::memcpy(f.prevEye, prev_basis, sizeof prev_basis);
        std::memcpy(prev_basis, cur, sizeof cur);
        f.width = width; f.height = height; f.frameIndex = frame_index; f.lightCount = uint32_t(all_lights.size());
        f.gridMin = GRID_MIN; f.gridCell = GRID_CELL; f.gridDim = GRID_DIM;
        f.flags = (mode == Mode::PathTraced ? 1u : 0u) | (frame_index > 0 ? 2u : 0u) | (tune << 8);
        std::memcpy(frame_cb.ptr, &f, sizeof f);

        std::vector<std::string> names;
        g.submit([&] {
            auto stamp = [&](const char* name) {
                g.cmd->EndQuery(queries(), D3D12_QUERY_TYPE_TIMESTAMP, UINT(names.size()));
                names.push_back(name);
            };
            stamp("start");
            D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_DESC d{};
            d.DestAccelerationStructureData = tlas.address;
            d.Inputs = tlas_inputs();
            d.ScratchAccelerationStructureData = tlas_scratch.address;
            g.cmd->BuildRaytracingAccelerationStructure(&d, 0, nullptr);
            g.barrier();
            stamp("tlas");
            bind();
            pass("primary");
            stamp("primary");
            if (mode == Mode::Hybrid2) {
                pass("hybridDirect");
                stamp("direct");
                pass_half("hybridBounce");
                stamp("indirect");
                pass_half("halfTemporal");
                pass_half("halfAtrous", 1);
                pass_half("halfAtrous", 2 | 0x100);
                pass_half("halfAtrous", 4);
                if (tune & 1) pass_half("halfAtrous", 8 | 0x100);
                stamp("denoise");
            } else if (mode == Mode::ReferenceGi) {
                pass("referenceGi", frame_index);
                stamp("direct");
            } else if (mode == Mode::Hybrid) {
                pass("hybrid");
                stamp("direct");
            } else if (mode == Mode::Reference) {
                pass("reference");
                stamp("direct");
            } else {
                pass("restirTemporal");
                pass("restirSpatial");
                stamp("direct");
                if (mode == Mode::PathTraced) {
                    pass("indirect");
                    stamp("indirect");
                }
                pass("temporalFilter");
                uint32_t from = 0;
                for (uint32_t step : {1u, 2u, 4u, 8u}) {
                    pass("atrous", step | from);
                    from ^= 0x100;
                }
                stamp("denoise");
            }
            if (mode == Mode::Hybrid2) pass("compositeHybrid", tune & 1);
            else pass("composite");
            stamp("composite");
            g.cmd->ResolveQueryData(queries(), D3D12_QUERY_TYPE_TIMESTAMP, 0, UINT(names.size()), g.query_readback.res.Get(), 0);
        });
        std::vector<uint64_t> raw(names.size());
        std::memcpy(raw.data(), g.query_readback.ptr, raw.size() * 8);
        std::vector<std::pair<std::string, double>> out;
        for (size_t i = 1; i < raw.size(); ++i) out.push_back({names[i], double(raw[i] - raw[i - 1]) / g.frequency * 1e3});
        out.push_back({"total", double(raw.back() - raw.front()) / g.frequency * 1e3});
        swap ^= 1;
        ++frame_index;
        return out;
    }

    ID3D12QueryHeap* queries() const { return g.queries.Get(); }

    std::vector<uint32_t> pixels() const {
        g.submit([&] { g.cmd->CopyBufferRegion(readback.res.Get(), 0, output.res.Get(), 0, uint64_t(width) * height * 4); });
        std::vector<uint32_t> out(size_t(width) * height);
        std::memcpy(out.data(), readback.ptr, out.size() * 4);
        return out;
    }

    void save(const std::string& path) const {
        auto px = pixels();
        std::ofstream out(path, std::ios::binary);
        out << "P6\n" << width << " " << height << "\n255\n";
        for (uint32_t p : px) out.write(reinterpret_cast<const char*>(&p), 3);
    }
};

static double percentile(std::vector<double> v, double p) {
    std::sort(v.begin(), v.end());
    return v[size_t(double(v.size() - 1) * p)];
}

static double psnr(const std::vector<uint32_t>& a, const std::vector<uint32_t>& b) {
    double sum = 0;
    for (size_t i = 0; i < a.size(); ++i)
        for (int c = 0; c < 3; ++c) {
            double d = double((a[i] >> (8 * c)) & 255) - double((b[i] >> (8 * c)) & 255);
            sum += d * d;
        }
    double mse = sum / double(a.size() * 3);
    return mse > 0 ? 10.0 * std::log10(255.0 * 255.0 / mse) : 99.0;
}

// The camera drives along the longest street at 10 m/s, eyes at 2.5 m.
static View street_view(const Scene& s, float t) {
    float from = 0.3f * s.camera.at.back() + 10.0f * t;
    auto a = s.camera.sample(from), b = s.camera.sample(from + 25.0f);
    return {{a[0], 2.5f, a[1]}, {b[0], 3.0f, b[1]}};
}
static View aerial_view(const Scene& s) {
    auto a = s.camera.sample(0.45f * s.camera.at.back());
    return {{a[0] - 120.0f, 130.0f, a[1] + 160.0f}, {a[0], 0.0f, a[1]}};
}

// ---- Window viewer: the same renderer, shown live ----

static LRESULT CALLBACK view_proc(HWND w, UINT m, WPARAM wp, LPARAM lp) {
    if (m == WM_DESTROY || (m == WM_KEYDOWN && wp == VK_ESCAPE)) { PostQuitMessage(0); return 0; }
    return DefWindowProcW(w, m, wp, lp);
}

// lighting view <scene.bin> <shader dir> [width height] [--frames n out.ppm]
static int view(int argc, char** argv) {
    Scene scene(argv[2]);
    Gpu g;
    Renderer r(g, scene, argv[3]);
    uint32_t width = 1920, height = 1080;
    if (argc >= 6 && argv[4][0] != '-') {
        width = uint32_t(std::atoi(argv[4])) & ~63u; // rows must be 256-byte aligned for the copy
        height = uint32_t(std::atoi(argv[5])) & ~7u;
    }
    int limit = 0;
    std::string shot;
    for (int i = 4; i + 2 < argc; ++i)
        if (std::string(argv[i]) == "--frames") { limit = std::atoi(argv[i + 1]); shot = argv[i + 2]; }
    r.resize(width, height);

    SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    WNDCLASSW wc{};
    wc.lpfnWndProc = view_proc;
    wc.hInstance = GetModuleHandleW(nullptr);
    wc.lpszClassName = L"valkyrie_view";
    wc.hCursor = LoadCursorW(nullptr, reinterpret_cast<LPCWSTR>(IDC_ARROW));
    RegisterClassW(&wc);
    const int screen_w = GetSystemMetrics(SM_CXSCREEN), screen_h = GetSystemMetrics(SM_CYSCREEN);
    const double fit = std::min({1.0, 0.85 * screen_w / width, 0.85 * screen_h / height});
    RECT rect{0, 0, LONG(width * fit), LONG(height * fit)};
    AdjustWindowRect(&rect, WS_OVERLAPPEDWINDOW, FALSE);
    HWND window = CreateWindowW(wc.lpszClassName, L"Valkyrie spike 5", WS_OVERLAPPEDWINDOW | WS_VISIBLE, CW_USEDEFAULT,
                                CW_USEDEFAULT, rect.right - rect.left, rect.bottom - rect.top, nullptr, nullptr, wc.hInstance, nullptr);

    ComPtr<IDXGIFactory6> factory;
    CHECK(CreateDXGIFactory2(0, IID_PPV_ARGS(&factory)));
    DXGI_SWAP_CHAIN_DESC1 sd{};
    sd.Width = width;
    sd.Height = height;
    sd.Format = DXGI_FORMAT_R8G8B8A8_UNORM;
    sd.SampleDesc.Count = 1;
    sd.BufferUsage = DXGI_USAGE_RENDER_TARGET_OUTPUT;
    sd.BufferCount = 2;
    sd.SwapEffect = DXGI_SWAP_EFFECT_FLIP_DISCARD;
    sd.Scaling = DXGI_SCALING_STRETCH;
    ComPtr<IDXGISwapChain1> swap1;
    CHECK(factory->CreateSwapChainForHwnd(g.queue.Get(), window, &sd, nullptr, nullptr, &swap1));
    ComPtr<IDXGISwapChain3> swap;
    CHECK(swap1.As(&swap));

    View start = street_view(scene, 0);
    Float3 eye = start.eye;
    float yaw = std::atan2(start.target.z - start.eye.z, start.target.x - start.eye.x), pitch = 0.0f;
    int method = 0; // 0 path traced, 1 old hybrid, 2 hybrid with bounce light
    bool tour = true, paused = false, was_t = false, was_space = false, looking = false;
    POINT last_mouse{};
    float car_time = 0, tour_time = 0, gpu_ms = 0;
    auto last = std::chrono::steady_clock::now();
    double since_title = 0;
    int frames = 0, shown = 0;
    MSG msg{};
    while (true) {
        while (PeekMessageW(&msg, nullptr, 0, 0, PM_REMOVE)) {
            if (msg.message == WM_QUIT) return 0;
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        auto now = std::chrono::steady_clock::now();
        const float dt = std::min(std::chrono::duration<float>(now - last).count(), 0.1f);
        last = now;

        const bool focus = GetForegroundWindow() == window;
        auto down = [&](int key) { return focus && (GetAsyncKeyState(key) & 0x8000) != 0; };
        if (down('1')) method = 0;
        if (down('2')) method = 1;
        if (down('3')) method = 2;
        const bool t_key = down('T'), space = down(VK_SPACE);
        if (space && !was_space) paused = !paused;
        POINT mouse{};
        GetCursorPos(&mouse);
        const bool drag = down(VK_RBUTTON) || down(VK_LBUTTON);
        if (drag && looking) {
            yaw += float(mouse.x - last_mouse.x) * 0.004f;
            pitch -= float(mouse.y - last_mouse.y) * 0.004f;
        }
        looking = drag;
        last_mouse = mouse;
        yaw += (float(down(VK_RIGHT)) - float(down(VK_LEFT))) * 1.8f * dt;
        pitch += (float(down(VK_UP)) - float(down(VK_DOWN))) * 1.2f * dt;
        pitch = std::clamp(pitch, -1.45f, 1.45f);
        const float forward = float(down('W')) - float(down('S')), side = float(down('D')) - float(down('A'));
        const float lift = float(down('E')) - float(down('Q'));
        if (t_key && !was_t) tour = !tour;
        if (forward != 0 || side != 0 || lift != 0 || drag) tour = false;
        was_t = t_key;
        was_space = space;

        if (!paused) car_time += dt;
        const float previous = car_time - (paused ? 0.0f : dt);
        if (tour) {
            tour_time += dt;
            View v = street_view(scene, tour_time);
            eye = v.eye;
            yaw = std::atan2(v.target.z - v.eye.z, v.target.x - v.eye.x);
            pitch = 0.02f;
        } else {
            const float speed = (down(VK_SHIFT) ? 80.0f : 15.0f) * dt;
            eye.x += (std::cos(yaw) * forward - std::sin(yaw) * side) * speed;
            eye.z += (std::sin(yaw) * forward + std::cos(yaw) * side) * speed;
            eye.y = std::max(0.5f, eye.y + lift * speed + std::sin(pitch) * forward * speed);
        }
        View v{eye, {eye.x + std::cos(yaw) * std::cos(pitch), eye.y + std::sin(pitch), eye.z + std::sin(yaw) * std::cos(pitch)}};
        r.update(car_time, previous);
        const Renderer::Mode modes_by_key[] = {Renderer::Mode::PathTraced, Renderer::Mode::Hybrid, Renderer::Mode::Hybrid2};
        const char* names_by_key[] = {"Path traced", "Old hybrid", "Hybrid with bounce light"};
        auto passes = r.render(v, modes_by_key[method]);
        gpu_ms = float(passes.back().second);

        ComPtr<ID3D12Resource> back;
        CHECK(swap->GetBuffer(swap->GetCurrentBackBufferIndex(), IID_PPV_ARGS(&back)));
        g.submit([&] {
            D3D12_RESOURCE_BARRIER b{};
            b.Type = D3D12_RESOURCE_BARRIER_TYPE_TRANSITION;
            b.Transition = {back.Get(), D3D12_RESOURCE_BARRIER_ALL_SUBRESOURCES, D3D12_RESOURCE_STATE_PRESENT,
                            D3D12_RESOURCE_STATE_COPY_DEST};
            g.cmd->ResourceBarrier(1, &b);
            D3D12_TEXTURE_COPY_LOCATION from{}, to{};
            from.pResource = r.output.res.Get();
            from.Type = D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT;
            from.PlacedFootprint.Footprint = {DXGI_FORMAT_R8G8B8A8_UNORM, width, height, 1, width * 4};
            to.pResource = back.Get();
            to.Type = D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX;
            g.cmd->CopyTextureRegion(&to, 0, 0, 0, &from, nullptr);
            std::swap(b.Transition.StateBefore, b.Transition.StateAfter);
            g.cmd->ResourceBarrier(1, &b);
        });
        CHECK(swap->Present(1, 0));

        ++frames;
        since_title += dt;
        if (since_title > 0.5) {
            wchar_t title[200];
            swprintf_s(title, L"%hs  %ux%u  GPU %.1f ms  %.0f fps  |  WASD move, Q/E down/up, drag to look, Shift fast, 1 path traced, 2 old hybrid, 3 hybrid+bounce, T tour, Space cars",
                       names_by_key[method], width, height, gpu_ms, frames / since_title);
            SetWindowTextW(window, title);
            std::printf("%s gpu_ms=%.2f fps=%.0f\n", names_by_key[method], gpu_ms, frames / since_title);
            since_title = 0;
            frames = 0;
        }
        if (limit && ++shown >= limit) {
            r.save(shot);
            DestroyWindow(window);
        }
    }
}

static void memory_line(const char* when) {
    ComPtr<IDXGIFactory6> factory;
    CHECK(CreateDXGIFactory2(0, IID_PPV_ARGS(&factory)));
    ComPtr<IDXGIAdapter3> adapter;
    CHECK(factory->EnumAdapterByGpuPreference(0, DXGI_GPU_PREFERENCE_HIGH_PERFORMANCE, IID_PPV_ARGS(&adapter)));
    DXGI_QUERY_VIDEO_MEMORY_INFO local{}, system{};
    adapter->QueryVideoMemoryInfo(0, DXGI_MEMORY_SEGMENT_GROUP_LOCAL, &local);
    adapter->QueryVideoMemoryInfo(0, DXGI_MEMORY_SEGMENT_GROUP_NON_LOCAL, &system);
    std::printf("memory %s: on_card=%llu MB of budget %llu MB, in_system_ram=%llu MB\n", when,
                static_cast<unsigned long long>(local.CurrentUsage >> 20), static_cast<unsigned long long>(local.Budget >> 20),
                static_cast<unsigned long long>(system.CurrentUsage >> 20));
}

static int probe(char** argv) {
    Scene scene(argv[2]);
    Gpu g;
    Renderer r(g, scene, argv[3]);
    r.resize(uint32_t(std::atoi(argv[4])), uint32_t(std::atoi(argv[5])));
    memory_line("after allocating");
    for (auto mode : {Renderer::Mode::PathTraced, Renderer::Mode::Hybrid, Renderer::Mode::Hybrid2}) {
        r.frame_index = 0;
        std::map<std::string, std::vector<double>> times;
        for (int i = 0; i < 24; ++i) {
            r.update(float(i) / 60.0f, float(i - 1) / 60.0f);
            auto passes = r.render(street_view(scene, float(i) / 60.0f), mode);
            if (i >= 8)
                for (auto& [pass, ms] : passes) times[pass].push_back(ms);
        }
        std::printf("%s:", mode == Renderer::Mode::Hybrid ? "old hybrid" : mode == Renderer::Mode::Hybrid2 ? "hybrid with bounce" : "path traced");
        for (auto& [pass, v] : times) std::printf(" %s=%.1f", pass.c_str(), percentile(v, 0.5));
        std::printf("\n");
    }
    memory_line("after rendering");
    return 0;
}

// lighting tune <scene> <shaders>: quality and cost of each switch of the hybrid.
static int tune_hybrid(char** argv) {
    Scene scene(argv[2]);
    Gpu g;
    Renderer r(g, scene, argv[3]);
    using Mode = Renderer::Mode;
    struct Variant { const char* name; uint32_t bits; };
    const Variant variants[] = {{"as before", 0},       {"4th filter step", 1},     {"wider filter", 2},
                                {"2 bounce rays", 4},   {"longer history", 8},      {"even directions", 16},
                                {"fair average", 32},   {"even+fair", 48},          {"even+fair+4th", 49},
                                {"even+fair+2 rays", 52}, {"even+fair+wider", 50},  {"even+fair+history", 56}};
    std::vector<uint32_t> truth[2];
    View views[2] = {street_view(scene, 4.0f), aerial_view(scene)};
    r.resize(1920, 1080);
    for (int v = 0; v < 2; ++v) {
        r.update(4.0f, 4.0f);
        r.frame_index = 0;
        for (int i = 0; i < 1024; ++i) r.render(views[v], Mode::ReferenceGi);
        truth[v] = r.pixels();
    }
    std::printf("variant,ms_1440p,street_8,street_64,street_moving,aerial_8,aerial_64,mean_psnr\n");
    for (const Variant& k : variants) {
        r.tune = k.bits;
        r.resize(2560, 1440);
        r.frame_index = 0;
        std::vector<double> times;
        for (int i = 0; i < 90; ++i) {
            r.update(float(i) / 60.0f, float(i - 1) / 60.0f);
            auto passes = r.render(street_view(scene, float(i) / 60.0f), Mode::Hybrid2);
            if (i >= 30) times.push_back(passes.back().second);
        }
        r.resize(1920, 1080);
        r.update(4.0f, 4.0f);
        double score[5]{};
        for (int v = 0; v < 2; ++v) {
            r.frame_index = 0;
            for (int i = 1; i <= 64; ++i) {
                r.render(views[v], Mode::Hybrid2);
                if (i == 8) score[v * 3] = psnr(truth[v], r.pixels());
                if (i == 64) score[v * 3 + (v == 0 ? 1 : 1)] = psnr(truth[v], r.pixels());
            }
        }
        // Camera driving up the street, scored on the frame where it reaches the reference pose.
        r.frame_index = 0;
        for (int i = 0; i < 64; ++i) r.render(street_view(scene, 4.0f - float(63 - i) / 60.0f), Mode::Hybrid2);
        score[2] = psnr(truth[0], r.pixels());
        std::printf("%s,%.2f,%.2f,%.2f,%.2f,%.2f,%.2f,%.2f\n", k.name, percentile(times, 0.5), score[0], score[1], score[2], score[3], score[4],
                    (score[0] + score[1] + score[2] + score[3] + score[4]) / 5);
        std::fflush(stdout);
        if (k.bits == 0 || k.bits == 48) r.save(std::string("tune-") + std::to_string(k.bits) + ".ppm");
    }
    return 0;
}

int main(int argc, char** argv) {
    if (argc >= 4 && std::string(argv[1]) == "tune") return tune_hybrid(argv);
    if (argc >= 6 && std::string(argv[1]) == "probe") return probe(argv);
    if (argc >= 4 && std::string(argv[1]) == "view") return view(argc, argv);
    if (argc < 4) return std::fprintf(stderr, "usage: lighting <scene.bin> <shader dir> <image dir>\n"), 1;
    Scene scene(argv[1]);
    Gpu g;
    std::printf("device: %s\nlights: %zu (%zu moving)  cars: %zu  triangles: %u\n", g.name.c_str(),
                scene.lamps.size() + scene.cars.size(), scene.cars.size(), scene.cars.size(), scene.static_tris);
    Renderer r(g, scene, argv[2]);
    std::string images = argv[3];
    using Mode = Renderer::Mode;
    constexpr float DT = 1.0f / 60.0f;

    // 1. Frame times while driving, everything moving.
    std::printf("mode,width,height,pass,p50_ms,p99_ms\n");
    std::pair<const char*, Mode> modes[] = {{"path traced (ReSTIR+GI)", Mode::PathTraced},
                                            {"direct only (ReSTIR)", Mode::PathTracedNoGi},
                                            {"hybrid fallback", Mode::Hybrid},
                                            {"hybrid with bounce light", Mode::Hybrid2}};
    std::pair<uint32_t, uint32_t> sizes[] = {{1280, 720}, {1920, 1080}, {2560, 1440}, {3840, 2160}};
    for (auto [w, h] : sizes) {
        r.resize(w, h);
        for (auto [name, mode] : modes) {
            r.frame_index = 0;
            std::map<std::string, std::vector<double>> times;
            std::vector<std::string> order;
            std::vector<double> cpu;
            for (int i = 0; i < 330; ++i) {
                float t = float(i) * DT;
                r.update(t, t - DT);
                auto passes = r.render(street_view(scene, t), mode);
                if (i < 30) continue;
                cpu.push_back(r.cpu_update_ms);
                for (auto& [pass, ms] : passes) {
                    if (!times.count(pass)) order.push_back(pass);
                    times[pass].push_back(ms);
                }
            }
            for (const auto& pass : order)
                std::printf("%s,%u,%u,%s,%.3f,%.3f\n", name, w, h, pass.c_str(), percentile(times[pass], 0.5), percentile(times[pass], 0.99));
            std::printf("%s,%u,%u,cpu_update,%.3f,%.3f\n", name, w, h, percentile(cpu, 0.5), percentile(cpu, 0.99));
            std::fflush(stdout);
        }
    }

    // 2. Quality against two references, then pictures. "direct" is the exact direct
    // light; "bounce" adds one bounce, averaged over 1024 frames.
    r.resize(1920, 1080);
    std::printf("view,method,reference,psnr_db,brightness_vs_reference\n");
    std::pair<const char*, View> views[] = {{"street", street_view(scene, 4.0f)}, {"aerial", aerial_view(scene)}};
    auto brightness = [](const std::vector<uint32_t>& p) {
        double sum = 0;
        for (uint32_t v : p) sum += 0.2126 * (v & 255) + 0.7152 * ((v >> 8) & 255) + 0.0722 * ((v >> 16) & 255);
        return sum / double(p.size());
    };
    for (auto& [view_name, view] : views) {
        r.update(4.0f, 4.0f);
        r.frame_index = 0;
        r.render(view, Mode::Reference);
        auto direct = r.pixels();
        r.save(images + "/" + view_name + "-reference.ppm");
        r.frame_index = 0;
        for (int i = 0; i < 1024; ++i) r.render(view, Mode::ReferenceGi);
        auto full = r.pixels();
        r.save(images + "/" + view_name + "-reference-bounce.ppm");
        struct Case { const char* label; Mode mode; const char* file; const std::vector<uint32_t>* truth; const char* truth_name; };
        for (const Case& k : {Case{"restir", Mode::PathTracedNoGi, "restir", &direct, "direct"},
                              Case{"hybrid", Mode::Hybrid, "hybrid", &direct, "direct"},
                              Case{"path traced", Mode::PathTraced, "pathtraced", &full, "bounce"},
                              Case{"hybrid", Mode::Hybrid, "hybrid", &full, "bounce"},
                              Case{"hybrid with bounce", Mode::Hybrid2, "hybrid2", &full, "bounce"}}) {
            r.frame_index = 0;
            for (int i = 1; i <= 64; ++i) {
                r.render(view, k.mode);
                if (i == 1 || i == 8 || i == 64) {
                    if (k.mode == Mode::Hybrid && i > 1) continue;
                    auto got = r.pixels();
                    std::printf("%s,%s frame %d,%s,%.2f,%.3f\n", view_name, k.label, i, k.truth_name, psnr(*k.truth, got),
                                brightness(got) / brightness(*k.truth));
                }
            }
            r.save(images + "/" + view_name + "-" + k.file + ".ppm");
        }
    }
}
