// C++23 twins of kernels.rs, using std::span the way modern code would.
#include "../own-core-cpp/sim.hpp"
#include <span>

extern "C" void k_steer(std::span<const uint64_t> ids, uint64_t tick, std::span<const Vec3> pos, std::span<Vec3> vel) {
    for (size_t i = 0; i < ids.size(); ++i) steer(ids[i], tick, pos[i], vel[i]);
}
extern "C" void k_integrate(std::span<Vec3> pos, std::span<Vec3> vel) {
    size_t n = std::min(pos.size(), vel.size());
    for (size_t i = 0; i < n; ++i) integrate(pos[i], vel[i]);
}
extern "C" void k_separate(const Grid& grid, std::span<const Vec3> pos, std::span<Vec3> vel) {
    size_t n = std::min(pos.size(), vel.size());
    for (size_t i = 0; i < n; ++i) grid.separate(pos[i], vel[i]);
}
extern "C" void k_burn(std::span<float> hp) {
    for (float& h : hp) h -= 1.0f;
}
extern "C" uint64_t k_hash(uint64_t id, const Vec3& pos, const Vec3& vel, float health, uint32_t life) {
    return entity_hash(id, pos, vel, health, life, false);
}
