// C++23 twin of own-core: same storage design, same scheduling grain.
#include "sim.hpp"

#include <algorithm>
#include <atomic>
#include <chrono>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <functional>
#include <memory>
#include <string>
#include <thread>
#include <unordered_map>
#include <utility>

// Fixed pool: workers sleep on an atomic, then pull chunk indices.
class Pool {
    std::vector<std::jthread> workers;
    std::atomic<uint64_t> epoch{0};
    std::atomic<size_t> next{0}, busy{0};
    size_t count = 0;
    const std::function<void(size_t)>* job = nullptr;
    std::atomic<bool> quit{false};

    void drain() {
        for (size_t i; (i = next.fetch_add(1)) < count;) (*job)(i);
    }

public:
    explicit Pool(size_t threads) {
        for (size_t t = 1; t < threads; ++t)
            workers.emplace_back([this] {
                uint64_t seen = 0;
                for (;;) {
                    epoch.wait(seen);
                    seen = epoch.load();
                    if (quit) return;
                    drain();
                    if (busy.fetch_sub(1) == 1) busy.notify_one();
                }
            });
    }
    ~Pool() {
        quit = true;
        epoch++;
        epoch.notify_all();
    }
    void run(size_t n, const std::function<void(size_t)>& f) {
        if (n <= 1 || workers.empty()) {
            for (size_t i = 0; i < n; ++i) f(i);
            return;
        }
        job = &f;
        count = n;
        next = 0;
        busy = workers.size();
        epoch++;
        epoch.notify_all();
        drain();
        for (size_t b; (b = busy.load()) != 0;) busy.wait(b);
    }
};

struct Entity { uint32_t index, generation; };

struct Column {
    size_t size = 0;
    std::vector<std::max_align_t> data;
    void reserve_rows(size_t rows) {
        size_t words = (rows * size + sizeof(std::max_align_t) - 1) / sizeof(std::max_align_t);
        if (words > data.size()) data.resize(std::bit_ceil(words));
    }
    std::byte* ptr(size_t row) { return reinterpret_cast<std::byte*>(data.data()) + row * size; }
};

struct Archetype {
    uint64_t mask = 0;
    std::vector<Entity> entities;
    std::vector<Column> columns;
    size_t push(Entity e) {
        size_t row = entities.size();
        entities.push_back(e);
        for (Column& c : columns)
            if (c.size) c.reserve_rows(row + 1);
        return row;
    }
};

struct Location { uint32_t generation, archetype, row; };

struct World {
    std::vector<size_t> sizes;
    std::vector<std::unique_ptr<Archetype>> archetypes;
    std::unordered_map<uint64_t, size_t> by_mask;
    std::vector<Location> locations;
    std::vector<uint32_t> freelist;

    size_t add_component(size_t size) {
        sizes.push_back(size);
        return sizes.size() - 1;
    }
    size_t archetype(uint64_t mask) {
        if (auto it = by_mask.find(mask); it != by_mask.end()) return it->second;
        auto a = std::make_unique<Archetype>();
        a->mask = mask;
        a->columns.resize(sizes.size());
        for (size_t i = 0; i < sizes.size(); ++i)
            if (mask >> i & 1) a->columns[i].size = sizes[i];
        archetypes.push_back(std::move(a));
        return by_mask[mask] = archetypes.size() - 1;
    }
    std::pair<size_t, size_t> spawn(uint64_t mask) {
        size_t a = archetype(mask);
        uint32_t index;
        if (freelist.empty()) {
            locations.push_back({0, 0, 0});
            index = uint32_t(locations.size() - 1);
        } else {
            index = freelist.back();
            freelist.pop_back();
        }
        uint32_t generation = locations[index].generation;
        size_t row = archetypes[a]->push({index, generation});
        locations[index] = {generation, uint32_t(a), uint32_t(row)};
        return {a, row};
    }
    void remove_row(size_t a, size_t row) {
        Archetype& arch = *archetypes[a];
        size_t last = arch.entities.size() - 1;
        if (row != last) {
            for (Column& c : arch.columns)
                if (c.size) std::memcpy(c.ptr(row), c.ptr(last), c.size);
            locations[arch.entities[last].index].row = uint32_t(row);
            arch.entities[row] = arch.entities[last];
        }
        arch.entities.pop_back();
    }
    void despawn(Entity e) {
        Location l = locations[e.index];
        if (l.generation != e.generation) return;
        remove_row(l.archetype, l.row);
        locations[e.index].generation++;
        freelist.push_back(e.index);
    }
    void retag(Entity e, uint64_t add, uint64_t remove) {
        Location l = locations[e.index];
        if (l.generation != e.generation) return;
        uint64_t old = archetypes[l.archetype]->mask, mask = (old | add) & ~remove;
        if (mask == old) return;
        size_t to = archetype(mask);
        size_t row = archetypes[to]->push(e);
        for (size_t i = 0; i < sizes.size(); ++i)
            if ((old & mask) >> i & 1)
                std::memcpy(archetypes[to]->columns[i].ptr(row), archetypes[l.archetype]->columns[i].ptr(l.row), sizes[i]);
        remove_row(l.archetype, l.row);
        locations[e.index] = {e.generation, uint32_t(to), uint32_t(row)};
    }
    template <class T> T* column(size_t a, size_t id) { return reinterpret_cast<T*>(archetypes[a]->columns[id].ptr(0)); }
};

constexpr size_t CHUNK = 1024;
enum : size_t { ID, POS, VEL, HEALTH, LIFE, BURNING };

int main(int argc, char** argv) {
    size_t threads = 16;
    uint64_t ticks = 1000;
    for (int i = 1; i + 1 < argc; ++i) {
        if (!std::strcmp(argv[i], "--threads")) threads = std::strtoull(argv[i + 1], nullptr, 10);
        if (!std::strcmp(argv[i], "--ticks")) ticks = std::strtoull(argv[i + 1], nullptr, 10);
    }
    Pool pool(threads);
    World w;
    for (size_t s : {sizeof(uint64_t), sizeof(Vec3), sizeof(Vec3), sizeof(float), sizeof(uint32_t), size_t(1)}) w.add_component(s);
    const uint64_t core = 0b11111, burning = 1ull << BURNING;

    auto spawn = [&](uint64_t id) {
        Spawn s = spawn_values(id);
        auto [a, row] = w.spawn(core);
        w.column<uint64_t>(a, ID)[row] = id;
        w.column<Vec3>(a, POS)[row] = s.pos;
        w.column<Vec3>(a, VEL)[row] = s.vel;
        w.column<float>(a, HEALTH)[row] = s.health;
        w.column<uint32_t>(a, LIFE)[row] = s.life;
    };
    for (uint64_t id = 0; id < TARGET; ++id) spawn(id);

    auto chunked = [&](size_t n, auto&& f) {
        pool.run((n + CHUNK - 1) / CHUNK, [&](size_t c) { f(c, c * CHUNK, std::min(n, (c + 1) * CHUNK)); });
    };

    uint64_t next_id = TARGET;
    Grid grid;
    std::vector<Vec3> points;
    std::vector<double> ms;
    for (uint64_t tick = 0; tick < ticks; ++tick) {
        auto t0 = std::chrono::steady_clock::now();
        std::vector<size_t> matching;
        for (size_t a = 0; a < w.archetypes.size(); ++a)
            if ((w.archetypes[a]->mask & core) == core) matching.push_back(a);

        for (size_t a : matching) {
            auto ids = w.column<uint64_t>(a, ID);
            auto pos = w.column<Vec3>(a, POS), vel = w.column<Vec3>(a, VEL);
            chunked(w.archetypes[a]->entities.size(), [&](size_t, size_t b, size_t e) {
                for (size_t i = b; i < e; ++i) steer(ids[i], tick, pos[i], vel[i]);
            });
        }
        points.clear();
        for (size_t a : matching) {
            auto pos = w.column<Vec3>(a, POS);
            points.insert(points.end(), pos, pos + w.archetypes[a]->entities.size());
        }
        grid.build(points);
        for (size_t a : matching) {
            size_t n = w.archetypes[a]->entities.size();
            auto pos = w.column<Vec3>(a, POS), vel = w.column<Vec3>(a, VEL);
            chunked(n, [&](size_t, size_t b, size_t e) {
                for (size_t i = b; i < e; ++i) grid.separate(pos[i], vel[i]);
            });
            chunked(n, [&](size_t, size_t b, size_t e) {
                for (size_t i = b; i < e; ++i) integrate(pos[i], vel[i]);
            });
            if (w.archetypes[a]->mask & burning) {
                auto hp = w.column<float>(a, HEALTH);
                chunked(n, [&](size_t, size_t b, size_t e) {
                    for (size_t i = b; i < e; ++i) hp[i] -= 1.0f;
                });
            }
        }

        std::vector<Entity> dead;
        std::vector<std::pair<Entity, bool>> flip;
        for (size_t a : matching) {
            bool is_burning = w.archetypes[a]->mask & burning;
            auto ids = w.column<uint64_t>(a, ID);
            auto hp = w.column<float>(a, HEALTH);
            auto life = w.column<uint32_t>(a, LIFE);
            const Entity* ents = w.archetypes[a]->entities.data();
            size_t n = w.archetypes[a]->entities.size();
            std::vector<std::pair<std::vector<Entity>, std::vector<std::pair<Entity, bool>>>> parts((n + CHUNK - 1) / CHUNK);
            chunked(n, [&](size_t c, size_t b, size_t e) {
                for (size_t i = b; i < e; ++i) {
                    life[i] -= life[i] > 0;
                    if (life[i] == 0 || hp[i] <= 0.0f) parts[c].first.push_back(ents[i]);
                    else if (toggles_burning(ids[i], tick)) parts[c].second.push_back({ents[i], is_burning});
                }
            });
            for (auto& [d, f] : parts) {
                dead.insert(dead.end(), d.begin(), d.end());
                flip.insert(flip.end(), f.begin(), f.end());
            }
        }
        size_t missing = dead.size();
        for (Entity e : dead) w.despawn(e);
        for (auto [e, on] : flip) w.retag(e, on ? 0 : burning, on ? burning : 0);
        for (uint64_t id = next_id; id < next_id + missing; ++id) spawn(id);
        next_id += missing;
        ms.push_back(std::chrono::duration<double, std::milli>(std::chrono::steady_clock::now() - t0).count());
    }

    uint64_t hash = 0;
    size_t alive = 0;
    for (size_t a = 0; a < w.archetypes.size(); ++a) {
        if ((w.archetypes[a]->mask & core) != core) continue;
        bool b = w.archetypes[a]->mask & burning;
        for (size_t i = 0; i < w.archetypes[a]->entities.size(); ++i, ++alive)
            hash += entity_hash(w.column<uint64_t>(a, ID)[i], w.column<Vec3>(a, POS)[i], w.column<Vec3>(a, VEL)[i],
                                w.column<float>(a, HEALTH)[i], w.column<uint32_t>(a, LIFE)[i], b);
    }
    ms.erase(ms.begin(), ms.begin() + std::min<size_t>(100, ms.size() / 2));
    std::sort(ms.begin(), ms.end());
    double sum = 0;
    for (double v : ms) sum += v;
    auto pct = [&](double p) { return ms[size_t(double(ms.size() - 1) * p)]; };
    std::printf("own-core-cpp threads=%zu ordered=false alive=%zu mean_ms=%.3f p50_ms=%.3f p99_ms=%.3f max_ms=%.3f hash=%016llx\n",
                threads, alive, sum / double(ms.size()), pct(0.5), pct(0.99), pct(1.0), (unsigned long long)hash);
}
