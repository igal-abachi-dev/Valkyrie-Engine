// Spike 4, Vulkan from C++23. The twin of ../vk-rust: same scene, same changes,
// same measurements. Loader: volk (no Vulkan SDK needed).
#include <volk.h>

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

constexpr uint32_t GRID = 16, INSTANCES = GRID * GRID, WIDTH = 1280, HEIGHT = 720, FRAMES = 120;
constexpr uint32_t PATCH = 8, PATCH_VERTICES = 81, PATCH_TRIANGLES = 128, STREAM_MAX = 1536;
constexpr std::array<uint32_t, 4> LOD_PATCHES{8, 4, 2, 1};

#define CHECK(x)                                                                 \
    do {                                                                         \
        if (VkResult r_ = (x); r_ != VK_SUCCESS) {                               \
            std::fprintf(stderr, "%s:%d VkResult %d\n", __FILE__, __LINE__, r_); \
            std::exit(1);                                                        \
        }                                                                        \
    } while (0)

static uint64_t align_up(uint64_t v, uint64_t a) { return (v + std::max<uint64_t>(a, 1) - 1) / std::max<uint64_t>(a, 1) * std::max<uint64_t>(a, 1); }

struct Buffer {
    VkBuffer handle{};
    VkDeviceAddress address{};
    std::byte* ptr{};
};

struct Gpu {
    VkInstance instance{};
    VkPhysicalDevice physical{};
    VkDevice device{};
    VkQueue queue{};
    VkCommandBuffer cmd{};
    VkFence fence{};
    VkQueryPool queries{};
    double period_ns{};
    std::string name;
    uint64_t scratch_align{};
    VkPhysicalDeviceClusterAccelerationStructurePropertiesNV cluster{VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_CLUSTER_ACCELERATION_STRUCTURE_PROPERTIES_NV};

    Gpu() {
        CHECK(volkInitialize());
        VkApplicationInfo app{.sType = VK_STRUCTURE_TYPE_APPLICATION_INFO, .apiVersion = VK_API_VERSION_1_3};
        VkInstanceCreateInfo ici{.sType = VK_STRUCTURE_TYPE_INSTANCE_CREATE_INFO, .pApplicationInfo = &app};
        CHECK(vkCreateInstance(&ici, nullptr, &instance));
        volkLoadInstance(instance);
        uint32_t n = 1;
        vkEnumeratePhysicalDevices(instance, &n, &physical);

        VkPhysicalDeviceAccelerationStructurePropertiesKHR asp{VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_ACCELERATION_STRUCTURE_PROPERTIES_KHR, &cluster};
        VkPhysicalDeviceProperties2 props{VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_PROPERTIES_2, &asp};
        vkGetPhysicalDeviceProperties2(physical, &props);
        name = props.properties.deviceName;
        period_ns = props.properties.limits.timestampPeriod;
        scratch_align = asp.minAccelerationStructureScratchOffsetAlignment;

        uint32_t count = 0;
        vkGetPhysicalDeviceQueueFamilyProperties(physical, &count, nullptr);
        std::vector<VkQueueFamilyProperties> families(count);
        vkGetPhysicalDeviceQueueFamilyProperties(physical, &count, families.data());
        uint32_t family = 0;
        while ((families[family].queueFlags & (VK_QUEUE_GRAPHICS_BIT | VK_QUEUE_COMPUTE_BIT)) != (VK_QUEUE_GRAPHICS_BIT | VK_QUEUE_COMPUTE_BIT)) ++family;

        float priority = 1.0f;
        VkDeviceQueueCreateInfo qci{.sType = VK_STRUCTURE_TYPE_DEVICE_QUEUE_CREATE_INFO, .queueFamilyIndex = family, .queueCount = 1, .pQueuePriorities = &priority};
        const char* extensions[] = {VK_KHR_ACCELERATION_STRUCTURE_EXTENSION_NAME, VK_KHR_DEFERRED_HOST_OPERATIONS_EXTENSION_NAME,
                                    VK_KHR_RAY_QUERY_EXTENSION_NAME, VK_NV_CLUSTER_ACCELERATION_STRUCTURE_EXTENSION_NAME};
        VkPhysicalDeviceClusterAccelerationStructureFeaturesNV fcl{.sType = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_CLUSTER_ACCELERATION_STRUCTURE_FEATURES_NV, .clusterAccelerationStructure = VK_TRUE};
        VkPhysicalDeviceRayQueryFeaturesKHR frq{.sType = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_RAY_QUERY_FEATURES_KHR, .pNext = &fcl, .rayQuery = VK_TRUE};
        VkPhysicalDeviceAccelerationStructureFeaturesKHR fas{.sType = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_ACCELERATION_STRUCTURE_FEATURES_KHR, .pNext = &frq, .accelerationStructure = VK_TRUE};
        VkPhysicalDeviceVulkan12Features f12{.sType = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_VULKAN_1_2_FEATURES, .pNext = &fas, .bufferDeviceAddress = VK_TRUE};
        VkDeviceCreateInfo dci{.sType = VK_STRUCTURE_TYPE_DEVICE_CREATE_INFO, .pNext = &f12, .queueCreateInfoCount = 1, .pQueueCreateInfos = &qci,
                               .enabledExtensionCount = 4, .ppEnabledExtensionNames = extensions};
        CHECK(vkCreateDevice(physical, &dci, nullptr, &device));
        volkLoadDevice(device);
        vkGetDeviceQueue(device, family, 0, &queue);

        VkCommandPool pool;
        VkCommandPoolCreateInfo pci{.sType = VK_STRUCTURE_TYPE_COMMAND_POOL_CREATE_INFO, .flags = VK_COMMAND_POOL_CREATE_RESET_COMMAND_BUFFER_BIT, .queueFamilyIndex = family};
        CHECK(vkCreateCommandPool(device, &pci, nullptr, &pool));
        VkCommandBufferAllocateInfo cai{.sType = VK_STRUCTURE_TYPE_COMMAND_BUFFER_ALLOCATE_INFO, .commandPool = pool, .commandBufferCount = 1};
        CHECK(vkAllocateCommandBuffers(device, &cai, &cmd));
        VkFenceCreateInfo fci{.sType = VK_STRUCTURE_TYPE_FENCE_CREATE_INFO};
        CHECK(vkCreateFence(device, &fci, nullptr, &fence));
        VkQueryPoolCreateInfo qpi{.sType = VK_STRUCTURE_TYPE_QUERY_POOL_CREATE_INFO, .queryType = VK_QUERY_TYPE_TIMESTAMP, .queryCount = 8};
        CHECK(vkCreateQueryPool(device, &qpi, nullptr, &queries));
    }

    Buffer buffer(uint64_t size, VkBufferUsageFlags usage, bool host) const {
        Buffer out;
        VkBufferCreateInfo bci{.sType = VK_STRUCTURE_TYPE_BUFFER_CREATE_INFO, .size = std::max<uint64_t>(size, 16), .usage = usage | VK_BUFFER_USAGE_SHADER_DEVICE_ADDRESS_BIT};
        CHECK(vkCreateBuffer(device, &bci, nullptr, &out.handle));
        VkMemoryRequirements req;
        vkGetBufferMemoryRequirements(device, out.handle, &req);
        VkMemoryPropertyFlags wanted = host ? VK_MEMORY_PROPERTY_HOST_VISIBLE_BIT | VK_MEMORY_PROPERTY_HOST_COHERENT_BIT : VK_MEMORY_PROPERTY_DEVICE_LOCAL_BIT;
        VkPhysicalDeviceMemoryProperties mem;
        vkGetPhysicalDeviceMemoryProperties(physical, &mem);
        uint32_t index = 0;
        while (!((req.memoryTypeBits >> index & 1) && (mem.memoryTypes[index].propertyFlags & wanted) == wanted)) ++index;
        VkMemoryAllocateFlagsInfo flags{.sType = VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_FLAGS_INFO, .flags = VK_MEMORY_ALLOCATE_DEVICE_ADDRESS_BIT};
        VkMemoryAllocateInfo ai{.sType = VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO, .pNext = &flags, .allocationSize = req.size, .memoryTypeIndex = index};
        VkDeviceMemory memory;
        CHECK(vkAllocateMemory(device, &ai, nullptr, &memory));
        CHECK(vkBindBufferMemory(device, out.handle, memory, 0));
        VkBufferDeviceAddressInfo bai{.sType = VK_STRUCTURE_TYPE_BUFFER_DEVICE_ADDRESS_INFO, .buffer = out.handle};
        out.address = vkGetBufferDeviceAddress(device, &bai);
        if (host) CHECK(vkMapMemory(device, memory, 0, VK_WHOLE_SIZE, 0, reinterpret_cast<void**>(&out.ptr)));
        return out;
    }

    template <class T> Buffer upload(std::span<const T> data, VkBufferUsageFlags usage) const {
        Buffer staging = buffer(data.size_bytes(), VK_BUFFER_USAGE_TRANSFER_SRC_BIT, true);
        std::memcpy(staging.ptr, data.data(), data.size_bytes());
        Buffer out = buffer(data.size_bytes(), usage | VK_BUFFER_USAGE_TRANSFER_DST_BIT, false);
        submit([&] {
            VkBufferCopy copy{.size = data.size_bytes()};
            vkCmdCopyBuffer(cmd, staging.handle, out.handle, 1, &copy);
        });
        return out;
    }

    void barrier() const {
        VkMemoryBarrier b{.sType = VK_STRUCTURE_TYPE_MEMORY_BARRIER, .srcAccessMask = VK_ACCESS_MEMORY_WRITE_BIT, .dstAccessMask = VK_ACCESS_MEMORY_READ_BIT | VK_ACCESS_MEMORY_WRITE_BIT};
        vkCmdPipelineBarrier(cmd, VK_PIPELINE_STAGE_ALL_COMMANDS_BIT, VK_PIPELINE_STAGE_ALL_COMMANDS_BIT, 0, 1, &b, 0, nullptr, 0, nullptr);
    }

    void submit(const std::function<void()>& record) const {
        VkCommandBufferBeginInfo bi{.sType = VK_STRUCTURE_TYPE_COMMAND_BUFFER_BEGIN_INFO};
        CHECK(vkBeginCommandBuffer(cmd, &bi));
        record();
        barrier();
        CHECK(vkEndCommandBuffer(cmd));
        VkSubmitInfo si{.sType = VK_STRUCTURE_TYPE_SUBMIT_INFO, .commandBufferCount = 1, .pCommandBuffers = &cmd};
        CHECK(vkQueueSubmit(queue, 1, &si, fence));
        CHECK(vkWaitForFences(device, 1, &fence, VK_TRUE, UINT64_MAX));
        CHECK(vkResetFences(device, 1, &fence));
    }

    std::array<double, 8> timed(const std::function<void(const std::function<void(uint32_t)>&)>& record) const {
        uint32_t used = 0;
        submit([&] {
            vkCmdResetQueryPool(cmd, queries, 0, 8);
            record([&](uint32_t i) {
                vkCmdWriteTimestamp(cmd, VK_PIPELINE_STAGE_BOTTOM_OF_PIPE_BIT, queries, i);
                used = std::max(used, i + 1);
            });
        });
        std::array<uint64_t, 8> raw{};
        CHECK(vkGetQueryPoolResults(device, queries, 0, used, sizeof raw, raw.data(), 8, VK_QUERY_RESULT_64_BIT | VK_QUERY_RESULT_WAIT_BIT));
        std::array<double, 8> out{};
        for (uint32_t i = 0; i < used; ++i) out[i] = double(raw[i]) * period_ns / 1e6;
        return out;
    }

    VkAccelerationStructureKHR structure(VkAccelerationStructureTypeKHR type, uint64_t size, VkDeviceAddress* address = nullptr) const {
        Buffer b = buffer(size, VK_BUFFER_USAGE_ACCELERATION_STRUCTURE_STORAGE_BIT_KHR, false);
        VkAccelerationStructureCreateInfoKHR ci{.sType = VK_STRUCTURE_TYPE_ACCELERATION_STRUCTURE_CREATE_INFO_KHR, .buffer = b.handle, .size = size, .type = type};
        VkAccelerationStructureKHR handle;
        CHECK(vkCreateAccelerationStructureKHR(device, &ci, nullptr, &handle));
        if (address) {
            VkAccelerationStructureDeviceAddressInfoKHR ai{.sType = VK_STRUCTURE_TYPE_ACCELERATION_STRUCTURE_DEVICE_ADDRESS_INFO_KHR, .accelerationStructure = handle};
            *address = vkGetAccelerationStructureDeviceAddressKHR(device, &ai);
        }
        return handle;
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
    VkBufferUsageFlags usage = VK_BUFFER_USAGE_ACCELERATION_STRUCTURE_BUILD_INPUT_READ_ONLY_BIT_KHR;
    return {clusters, g.upload<std::array<float, 3>>(vertices, usage), g.upload<uint32_t>(indices, usage), g.upload<uint8_t>(pattern, usage)};
}

// ---- Top level ----

struct Tlas {
    VkAccelerationStructureKHR handle{};
    Buffer instances, scratch;

    static VkAccelerationStructureGeometryKHR geometry(VkDeviceAddress data) {
        VkAccelerationStructureGeometryKHR g{.sType = VK_STRUCTURE_TYPE_ACCELERATION_STRUCTURE_GEOMETRY_KHR, .geometryType = VK_GEOMETRY_TYPE_INSTANCES_KHR};
        g.geometry.instances = {.sType = VK_STRUCTURE_TYPE_ACCELERATION_STRUCTURE_GEOMETRY_INSTANCES_DATA_KHR};
        g.geometry.instances.data.deviceAddress = data;
        return g;
    }
    static VkAccelerationStructureBuildGeometryInfoKHR info(const VkAccelerationStructureGeometryKHR* geometry) {
        return {.sType = VK_STRUCTURE_TYPE_ACCELERATION_STRUCTURE_BUILD_GEOMETRY_INFO_KHR, .type = VK_ACCELERATION_STRUCTURE_TYPE_TOP_LEVEL_KHR,
                .flags = VK_BUILD_ACCELERATION_STRUCTURE_PREFER_FAST_TRACE_BIT_KHR, .mode = VK_BUILD_ACCELERATION_STRUCTURE_MODE_BUILD_KHR,
                .geometryCount = 1, .pGeometries = geometry};
    }
    void init(const Gpu& g, std::span<const VkDeviceAddress> blas) {
        std::vector<VkAccelerationStructureInstanceKHR> list(blas.size());
        for (uint32_t i = 0; i < blas.size(); ++i) {
            float x = float(i % GRID), z = float(i / GRID), half = float(GRID - 1) * 0.5f;
            list[i] = {.transform = {{{1, 0, 0, (x - half) * 3.0f}, {0, 1, 0, 0}, {0, 0, 1, (z - half) * 3.0f}}},
                       .instanceCustomIndex = i, .mask = 0xff, .accelerationStructureReference = blas[i]};
        }
        size_t bytes = list.size() * sizeof list[0];
        instances = g.buffer(bytes, VK_BUFFER_USAGE_ACCELERATION_STRUCTURE_BUILD_INPUT_READ_ONLY_BIT_KHR, true);
        std::memcpy(instances.ptr, list.data(), bytes);
        auto geo = geometry(instances.address);
        auto bi = info(&geo);
        VkAccelerationStructureBuildSizesInfoKHR sizes{VK_STRUCTURE_TYPE_ACCELERATION_STRUCTURE_BUILD_SIZES_INFO_KHR};
        uint32_t count = INSTANCES;
        vkGetAccelerationStructureBuildSizesKHR(g.device, VK_ACCELERATION_STRUCTURE_BUILD_TYPE_DEVICE_KHR, &bi, &count, &sizes);
        handle = g.structure(VK_ACCELERATION_STRUCTURE_TYPE_TOP_LEVEL_KHR, sizes.accelerationStructureSize);
        scratch = g.buffer(sizes.buildScratchSize + g.scratch_align, VK_BUFFER_USAGE_STORAGE_BUFFER_BIT, false);
    }
    void build(const Gpu& g) const {
        auto geo = geometry(instances.address);
        auto bi = info(&geo);
        bi.dstAccelerationStructure = handle;
        bi.scratchData.deviceAddress = align_up(scratch.address, g.scratch_align);
        VkAccelerationStructureBuildRangeInfoKHR range{.primitiveCount = INSTANCES};
        const VkAccelerationStructureBuildRangeInfoKHR* ranges = &range;
        vkCmdBuildAccelerationStructuresKHR(g.cmd, 1, &bi, &ranges);
    }
};

struct Path {
    Tlas tlas;
    virtual void build(const Gpu& g, std::span<const uint32_t> objects, uint32_t lod) = 0;
    virtual ~Path() = default;
};

// ---- Classic ----

struct Classic final : Path {
    VkBuildAccelerationStructureFlagsKHR flags;
    const std::vector<Lod>& lods;
    std::vector<VkAccelerationStructureKHR> blas;
    Buffer scratch;
    uint64_t scratch_step{}, slot_bytes{};

    static VkAccelerationStructureGeometryKHR geometry(const Lod& l) {
        VkAccelerationStructureGeometryKHR g{.sType = VK_STRUCTURE_TYPE_ACCELERATION_STRUCTURE_GEOMETRY_KHR, .geometryType = VK_GEOMETRY_TYPE_TRIANGLES_KHR,
                                             .flags = VK_GEOMETRY_OPAQUE_BIT_KHR};
        auto& t = g.geometry.triangles;
        t = {.sType = VK_STRUCTURE_TYPE_ACCELERATION_STRUCTURE_GEOMETRY_TRIANGLES_DATA_KHR, .vertexFormat = VK_FORMAT_R32G32B32_SFLOAT,
             .vertexStride = 12, .maxVertex = l.clusters * PATCH_VERTICES - 1, .indexType = VK_INDEX_TYPE_UINT32};
        t.vertexData.deviceAddress = l.vertices.address;
        t.indexData.deviceAddress = l.indices32.address;
        return g;
    }
    Classic(const Gpu& g, const std::vector<Lod>& lods, VkBuildAccelerationStructureFlagsKHR flags) : flags(flags), lods(lods) {
        auto geo = geometry(lods[0]);
        VkAccelerationStructureBuildGeometryInfoKHR bi{.sType = VK_STRUCTURE_TYPE_ACCELERATION_STRUCTURE_BUILD_GEOMETRY_INFO_KHR,
            .type = VK_ACCELERATION_STRUCTURE_TYPE_BOTTOM_LEVEL_KHR, .flags = flags, .geometryCount = 1, .pGeometries = &geo};
        VkAccelerationStructureBuildSizesInfoKHR sizes{VK_STRUCTURE_TYPE_ACCELERATION_STRUCTURE_BUILD_SIZES_INFO_KHR};
        uint32_t tris = lods[0].triangles();
        vkGetAccelerationStructureBuildSizesKHR(g.device, VK_ACCELERATION_STRUCTURE_BUILD_TYPE_DEVICE_KHR, &bi, &tris, &sizes);
        slot_bytes = align_up(sizes.accelerationStructureSize, 256);
        std::vector<VkDeviceAddress> addresses(INSTANCES);
        for (uint32_t i = 0; i < INSTANCES; ++i)
            blas.push_back(g.structure(VK_ACCELERATION_STRUCTURE_TYPE_BOTTOM_LEVEL_KHR, slot_bytes, &addresses[i]));
        scratch_step = align_up(sizes.buildScratchSize, g.scratch_align);
        scratch = g.buffer(scratch_step * 96 + g.scratch_align, VK_BUFFER_USAGE_STORAGE_BUFFER_BIT, false);
        tlas.init(g, addresses);
    }
    void build(const Gpu& g, std::span<const uint32_t> objects, uint32_t lod) override {
        const Lod& l = lods[lod];
        auto geo = geometry(l);
        uint64_t step = std::min(align_up(scratch_step * l.triangles() / lods[0].triangles() + 65536, g.scratch_align), scratch_step);
        uint64_t base = align_up(scratch.address, g.scratch_align);
        VkAccelerationStructureBuildRangeInfoKHR range{.primitiveCount = l.triangles()};
        std::vector<VkAccelerationStructureBuildGeometryInfoKHR> infos;
        std::vector<const VkAccelerationStructureBuildRangeInfoKHR*> ranges(objects.size(), &range);
        for (size_t n = 0; n < objects.size(); ++n) {
            VkAccelerationStructureBuildGeometryInfoKHR bi{.sType = VK_STRUCTURE_TYPE_ACCELERATION_STRUCTURE_BUILD_GEOMETRY_INFO_KHR,
                .type = VK_ACCELERATION_STRUCTURE_TYPE_BOTTOM_LEVEL_KHR, .flags = flags, .mode = VK_BUILD_ACCELERATION_STRUCTURE_MODE_BUILD_KHR,
                .dstAccelerationStructure = blas[objects[n]], .geometryCount = 1, .pGeometries = &geo};
            bi.scratchData.deviceAddress = base + n * step;
            infos.push_back(bi);
        }
        vkCmdBuildAccelerationStructuresKHR(g.cmd, uint32_t(infos.size()), infos.data(), ranges.data());
    }
};

// ---- Clusters ----

static VkClusterAccelerationStructureTriangleClusterInputNV triangle_input(uint32_t clusters) {
    return {.sType = VK_STRUCTURE_TYPE_CLUSTER_ACCELERATION_STRUCTURE_TRIANGLE_CLUSTER_INPUT_NV, .vertexFormat = VK_FORMAT_R32G32B32_SFLOAT,
            .maxGeometryIndexValue = 0, .maxClusterUniqueGeometryCount = 1, .maxClusterTriangleCount = PATCH_TRIANGLES,
            .maxClusterVertexCount = PATCH_VERTICES, .maxTotalTriangleCount = clusters * PATCH_TRIANGLES, .maxTotalVertexCount = clusters * PATCH_VERTICES};
}
static VkClusterAccelerationStructureInputInfoNV cluster_input(VkClusterAccelerationStructureOpTypeNV type, VkClusterAccelerationStructureOpModeNV mode, uint32_t count) {
    return {.sType = VK_STRUCTURE_TYPE_CLUSTER_ACCELERATION_STRUCTURE_INPUT_INFO_NV, .maxAccelerationStructureCount = count,
            .flags = VK_BUILD_ACCELERATION_STRUCTURE_PREFER_FAST_TRACE_BIT_KHR, .opType = type, .opMode = mode};
}
static VkStridedDeviceAddressRegionKHR region(VkDeviceAddress a, uint64_t stride, uint64_t count) { return {a, stride, stride * count}; }

static VkClusterAccelerationStructureBuildTriangleClusterInfoNV cluster_info(const Lod& lod, uint32_t cluster) {
    VkClusterAccelerationStructureBuildTriangleClusterInfoNV i{};
    i.clusterID = cluster;
    i.triangleCount = PATCH_TRIANGLES;
    i.vertexCount = PATCH_VERTICES;
    i.indexType = VK_CLUSTER_ACCELERATION_STRUCTURE_INDEX_FORMAT_8BIT_NV;
    i.indexBufferStride = 1;
    i.vertexBufferStride = 12;
    i.indexBuffer = lod.indices8.address;
    i.vertexBuffer = lod.vertices.address + uint64_t(cluster % lod.clusters) * PATCH_VERTICES * 12;
    return i;
}

struct Cluster final : Path {
    std::array<uint32_t, 4> first{}, count{};
    Buffer clas_addresses, infos, destinations, counter, scratch, stream_infos, stream_data, stream_addresses, stream_scratch;
    std::vector<VkDeviceAddress> slots;
    uint64_t slot_bytes{}, clas_bytes{};
    static constexpr VkBufferUsageFlags STORE = VK_BUFFER_USAGE_ACCELERATION_STRUCTURE_STORAGE_BIT_KHR;
    static constexpr VkBufferUsageFlags INPUT = VK_BUFFER_USAGE_ACCELERATION_STRUCTURE_BUILD_INPUT_READ_ONLY_BIT_KHR | VK_BUFFER_USAGE_STORAGE_BUFFER_BIT;

    static VkAccelerationStructureBuildSizesInfoKHR sizes_of(const Gpu& g, const VkClusterAccelerationStructureInputInfoNV& info) {
        VkAccelerationStructureBuildSizesInfoKHR s{VK_STRUCTURE_TYPE_ACCELERATION_STRUCTURE_BUILD_SIZES_INFO_KHR};
        vkGetClusterAccelerationStructureBuildSizesNV(g.device, &info, &s);
        return s;
    }

    Cluster(const Gpu& g, const std::vector<Lod>& lods) {
        const auto& p = g.cluster;
        std::vector<VkClusterAccelerationStructureBuildTriangleClusterInfoNV> all;
        for (int l = 0; l < 4; ++l) {
            first[l] = uint32_t(all.size());
            count[l] = lods[l].clusters;
            for (uint32_t c = 0; c < lods[l].clusters; ++c) all.push_back(cluster_info(lods[l], c));
        }
        uint32_t total = uint32_t(all.size());
        auto tri = triangle_input(total);
        auto info = cluster_input(VK_CLUSTER_ACCELERATION_STRUCTURE_OP_TYPE_BUILD_TRIANGLE_CLUSTER_NV,
                                  VK_CLUSTER_ACCELERATION_STRUCTURE_OP_MODE_IMPLICIT_DESTINATIONS_NV, total);
        info.opInput.pTriangleClusters = &tri;
        auto sizes = sizes_of(g, info);
        clas_bytes = sizes.accelerationStructureSize;
        Buffer data = g.buffer(clas_bytes + p.clusterByteAlignment, STORE, false);
        Buffer scratch0 = g.buffer(sizes.buildScratchSize + p.clusterScratchByteAlignment, VK_BUFFER_USAGE_STORAGE_BUFFER_BIT, false);
        Buffer src = g.upload<VkClusterAccelerationStructureBuildTriangleClusterInfoNV>(all, INPUT);
        clas_addresses = g.buffer(total * 8ull, INPUT, false);
        Buffer n = g.upload<uint32_t>(std::span<const uint32_t>(&total, 1), INPUT);
        VkClusterAccelerationStructureCommandsInfoNV cmds{.sType = VK_STRUCTURE_TYPE_CLUSTER_ACCELERATION_STRUCTURE_COMMANDS_INFO_NV, .input = info,
            .dstImplicitData = align_up(data.address, p.clusterByteAlignment), .scratchData = align_up(scratch0.address, p.clusterScratchByteAlignment),
            .dstAddressesArray = region(clas_addresses.address, 8, total), .srcInfosArray = region(src.address, sizeof all[0], total),
            .srcInfosCount = n.address};
        g.submit([&] { vkCmdBuildClusterAccelerationStructureIndirectNV(g.cmd, &cmds); });

        VkClusterAccelerationStructureClustersBottomLevelInputNV bottom{.sType = VK_STRUCTURE_TYPE_CLUSTER_ACCELERATION_STRUCTURE_CLUSTERS_BOTTOM_LEVEL_INPUT_NV,
            .maxTotalClusterCount = count[0], .maxClusterCountPerAccelerationStructure = count[0]};
        auto one = cluster_input(VK_CLUSTER_ACCELERATION_STRUCTURE_OP_TYPE_BUILD_CLUSTERS_BOTTOM_LEVEL_NV,
                                 VK_CLUSTER_ACCELERATION_STRUCTURE_OP_MODE_EXPLICIT_DESTINATIONS_NV, 1);
        one.opInput.pClustersBottomLevel = &bottom;
        slot_bytes = align_up(sizes_of(g, one).accelerationStructureSize, std::max<uint32_t>(p.clusterBottomLevelByteAlignment, 256));
        Buffer slab = g.buffer(slot_bytes * INSTANCES + 4096, STORE, false);
        for (uint32_t i = 0; i < INSTANCES; ++i) slots.push_back(align_up(slab.address, 4096) + i * slot_bytes);

        bottom.maxTotalClusterCount = count[0] * INSTANCES;
        auto many = one;
        many.maxAccelerationStructureCount = INSTANCES;
        scratch = g.buffer(sizes_of(g, many).buildScratchSize + p.clusterScratchByteAlignment, VK_BUFFER_USAGE_STORAGE_BUFFER_BIT, false);
        infos = g.buffer(INSTANCES * 16ull, INPUT, true);
        destinations = g.buffer(INSTANCES * 8ull, INPUT, true);
        counter = g.buffer(4, INPUT, true);

        std::vector<VkClusterAccelerationStructureBuildTriangleClusterInfoNV> stream;
        for (uint32_t c = 0; c < STREAM_MAX; ++c) stream.push_back(cluster_info(lods[0], c));
        stream_infos = g.upload<VkClusterAccelerationStructureBuildTriangleClusterInfoNV>(stream, INPUT);
        auto stri = triangle_input(STREAM_MAX);
        auto sinfo = cluster_input(VK_CLUSTER_ACCELERATION_STRUCTURE_OP_TYPE_BUILD_TRIANGLE_CLUSTER_NV,
                                   VK_CLUSTER_ACCELERATION_STRUCTURE_OP_MODE_IMPLICIT_DESTINATIONS_NV, STREAM_MAX);
        sinfo.opInput.pTriangleClusters = &stri;
        auto ssizes = sizes_of(g, sinfo);
        stream_data = g.buffer(ssizes.accelerationStructureSize + p.clusterByteAlignment, STORE, false);
        stream_scratch = g.buffer(ssizes.buildScratchSize + p.clusterScratchByteAlignment, VK_BUFFER_USAGE_STORAGE_BUFFER_BIT, false);
        stream_addresses = g.buffer(STREAM_MAX * 8ull, INPUT, false);
        tlas.init(g, slots);
    }

    void stream(const Gpu& g, uint32_t n) const {
        const auto& p = g.cluster;
        auto tri = triangle_input(n);
        auto info = cluster_input(VK_CLUSTER_ACCELERATION_STRUCTURE_OP_TYPE_BUILD_TRIANGLE_CLUSTER_NV,
                                  VK_CLUSTER_ACCELERATION_STRUCTURE_OP_MODE_IMPLICIT_DESTINATIONS_NV, n);
        info.opInput.pTriangleClusters = &tri;
        std::memcpy(counter.ptr, &n, 4);
        VkClusterAccelerationStructureCommandsInfoNV cmds{.sType = VK_STRUCTURE_TYPE_CLUSTER_ACCELERATION_STRUCTURE_COMMANDS_INFO_NV, .input = info,
            .dstImplicitData = align_up(stream_data.address, p.clusterByteAlignment), .scratchData = align_up(stream_scratch.address, p.clusterScratchByteAlignment),
            .dstAddressesArray = region(stream_addresses.address, 8, n),
            .srcInfosArray = region(stream_infos.address, sizeof(VkClusterAccelerationStructureBuildTriangleClusterInfoNV), n), .srcInfosCount = counter.address};
        vkCmdBuildClusterAccelerationStructureIndirectNV(g.cmd, &cmds);
    }

    void build(const Gpu& g, std::span<const uint32_t> objects, uint32_t lod) override {
        uint32_t k = uint32_t(objects.size()), clusters = count[lod];
        for (uint32_t n = 0; n < k; ++n) {
            VkClusterAccelerationStructureBuildClustersBottomLevelInfoNV i{clusters, 8, clas_addresses.address + first[lod] * 8ull};
            std::memcpy(infos.ptr + n * sizeof i, &i, sizeof i);
            std::memcpy(destinations.ptr + n * 8, &slots[objects[n]], 8);
        }
        std::memcpy(counter.ptr, &k, 4);
        VkClusterAccelerationStructureClustersBottomLevelInputNV bottom{.sType = VK_STRUCTURE_TYPE_CLUSTER_ACCELERATION_STRUCTURE_CLUSTERS_BOTTOM_LEVEL_INPUT_NV,
            .maxTotalClusterCount = clusters * k, .maxClusterCountPerAccelerationStructure = clusters};
        auto info = cluster_input(VK_CLUSTER_ACCELERATION_STRUCTURE_OP_TYPE_BUILD_CLUSTERS_BOTTOM_LEVEL_NV,
                                  VK_CLUSTER_ACCELERATION_STRUCTURE_OP_MODE_EXPLICIT_DESTINATIONS_NV, k);
        info.opInput.pClustersBottomLevel = &bottom;
        VkClusterAccelerationStructureCommandsInfoNV cmds{.sType = VK_STRUCTURE_TYPE_CLUSTER_ACCELERATION_STRUCTURE_COMMANDS_INFO_NV, .input = info,
            .scratchData = align_up(scratch.address, g.cluster.clusterScratchByteAlignment), .dstAddressesArray = region(destinations.address, 8, k),
            .srcInfosArray = region(infos.address, 16, k), .srcInfosCount = counter.address};
        vkCmdBuildClusterAccelerationStructureIndirectNV(g.cmd, &cmds);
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
    VkPipeline pipeline{};
    VkPipelineLayout layout{};
    VkDescriptorSet set{};
    Buffer stats, readback;

    Tracer(const Gpu& g, const std::vector<uint32_t>& spirv) {
        VkShaderModuleCreateInfo smi{.sType = VK_STRUCTURE_TYPE_SHADER_MODULE_CREATE_INFO, .codeSize = spirv.size() * 4, .pCode = spirv.data()};
        VkShaderModule module;
        CHECK(vkCreateShaderModule(g.device, &smi, nullptr, &module));
        VkDescriptorSetLayoutBinding bindings[] = {{0, VK_DESCRIPTOR_TYPE_ACCELERATION_STRUCTURE_KHR, 1, VK_SHADER_STAGE_COMPUTE_BIT, nullptr},
                                                   {1, VK_DESCRIPTOR_TYPE_STORAGE_BUFFER, 1, VK_SHADER_STAGE_COMPUTE_BIT, nullptr}};
        VkDescriptorSetLayoutCreateInfo dli{.sType = VK_STRUCTURE_TYPE_DESCRIPTOR_SET_LAYOUT_CREATE_INFO, .bindingCount = 2, .pBindings = bindings};
        VkDescriptorSetLayout set_layout;
        CHECK(vkCreateDescriptorSetLayout(g.device, &dli, nullptr, &set_layout));
        VkPushConstantRange push{VK_SHADER_STAGE_COMPUTE_BIT, 0, sizeof(Camera)};
        VkPipelineLayoutCreateInfo pli{.sType = VK_STRUCTURE_TYPE_PIPELINE_LAYOUT_CREATE_INFO, .setLayoutCount = 1, .pSetLayouts = &set_layout,
                                       .pushConstantRangeCount = 1, .pPushConstantRanges = &push};
        CHECK(vkCreatePipelineLayout(g.device, &pli, nullptr, &layout));
        VkComputePipelineCreateInfo cpi{.sType = VK_STRUCTURE_TYPE_COMPUTE_PIPELINE_CREATE_INFO,
            .stage = {.sType = VK_STRUCTURE_TYPE_PIPELINE_SHADER_STAGE_CREATE_INFO, .stage = VK_SHADER_STAGE_COMPUTE_BIT, .module = module, .pName = "main"},
            .layout = layout};
        CHECK(vkCreateComputePipelines(g.device, VK_NULL_HANDLE, 1, &cpi, nullptr, &pipeline));
        VkDescriptorPoolSize sizes[] = {{VK_DESCRIPTOR_TYPE_ACCELERATION_STRUCTURE_KHR, 1}, {VK_DESCRIPTOR_TYPE_STORAGE_BUFFER, 1}};
        VkDescriptorPoolCreateInfo dpi{.sType = VK_STRUCTURE_TYPE_DESCRIPTOR_POOL_CREATE_INFO, .maxSets = 1, .poolSizeCount = 2, .pPoolSizes = sizes};
        VkDescriptorPool pool;
        CHECK(vkCreateDescriptorPool(g.device, &dpi, nullptr, &pool));
        VkDescriptorSetAllocateInfo dai{.sType = VK_STRUCTURE_TYPE_DESCRIPTOR_SET_ALLOCATE_INFO, .descriptorPool = pool, .descriptorSetCount = 1, .pSetLayouts = &set_layout};
        CHECK(vkAllocateDescriptorSets(g.device, &dai, &set));
        stats = g.buffer(16, VK_BUFFER_USAGE_STORAGE_BUFFER_BIT | VK_BUFFER_USAGE_TRANSFER_SRC_BIT | VK_BUFFER_USAGE_TRANSFER_DST_BIT, false);
        readback = g.buffer(16, VK_BUFFER_USAGE_TRANSFER_DST_BIT, true);
        VkDescriptorBufferInfo buffer{stats.handle, 0, VK_WHOLE_SIZE};
        VkWriteDescriptorSet write{.sType = VK_STRUCTURE_TYPE_WRITE_DESCRIPTOR_SET, .dstSet = set, .dstBinding = 1, .descriptorCount = 1,
                                   .descriptorType = VK_DESCRIPTOR_TYPE_STORAGE_BUFFER, .pBufferInfo = &buffer};
        vkUpdateDescriptorSets(g.device, 1, &write, 0, nullptr);
    }

    std::pair<double, std::array<uint32_t, 3>> trace(const Gpu& g, const Tlas& tlas) const {
        VkWriteDescriptorSetAccelerationStructureKHR accel{.sType = VK_STRUCTURE_TYPE_WRITE_DESCRIPTOR_SET_ACCELERATION_STRUCTURE_KHR,
            .accelerationStructureCount = 1, .pAccelerationStructures = &tlas.handle};
        VkWriteDescriptorSet write{.sType = VK_STRUCTURE_TYPE_WRITE_DESCRIPTOR_SET, .pNext = &accel, .dstSet = set, .dstBinding = 0,
                                   .descriptorCount = 1, .descriptorType = VK_DESCRIPTOR_TYPE_ACCELERATION_STRUCTURE_KHR};
        vkUpdateDescriptorSets(g.device, 1, &write, 0, nullptr);
        g.submit([&] { vkCmdFillBuffer(g.cmd, stats.handle, 0, 16, 0); });
        Camera cam = camera();
        auto t = g.timed([&](const auto& stamp) {
            vkCmdBindPipeline(g.cmd, VK_PIPELINE_BIND_POINT_COMPUTE, pipeline);
            vkCmdBindDescriptorSets(g.cmd, VK_PIPELINE_BIND_POINT_COMPUTE, layout, 0, 1, &set, 0, nullptr);
            vkCmdPushConstants(g.cmd, layout, VK_SHADER_STAGE_COMPUTE_BIT, 0, sizeof cam, &cam);
            stamp(0);
            vkCmdDispatch(g.cmd, (WIDTH + 7) / 8, (HEIGHT + 7) / 8, 1);
            stamp(1);
        });
        std::array<uint32_t, 3> s;
        g.submit([&] {
            VkBufferCopy copy{.size = 16};
            vkCmdCopyBuffer(g.cmd, stats.handle, readback.handle, 1, &copy);
        });
        std::memcpy(s.data(), readback.ptr, 12);
        return {t[1] - t[0], s};
    }
};

static double percentile(std::vector<double>& v, double p) {
    std::sort(v.begin(), v.end());
    return v[size_t(double(v.size() - 1) * p)];
}

int main(int argc, char** argv) {
    std::ifstream file(argc > 1 ? argv[1] : "../shaders/trace.spv", std::ios::binary | std::ios::ate);
    if (!file) return std::fprintf(stderr, "trace.spv not found\n"), 1;
    std::vector<uint32_t> spirv(size_t(file.tellg()) / 4);
    file.seekg(0);
    file.read(reinterpret_cast<char*>(spirv.data()), std::streamsize(spirv.size() * 4));

    Gpu g;
    std::printf("device: %s\n", g.name.c_str());
    std::vector<Lod> lods;
    for (uint32_t p : LOD_PATCHES) lods.push_back(make_lod(g, p));
    Tracer tracer(g, spirv);
    Classic fast_build(g, lods, VK_BUILD_ACCELERATION_STRUCTURE_PREFER_FAST_BUILD_BIT_KHR);
    Classic fast_trace(g, lods, VK_BUILD_ACCELERATION_STRUCTURE_PREFER_FAST_TRACE_BIT_KHR);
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
