// Every car in spike 9 as a vehicle of the vehicle module (spikes/14-vehicle-module):
// traffic drivers that follow the street routes, and the vehicles you drive yourself.
// Included by main.cpp after Route.
#pragma once

struct VhHost;
struct VhState { float position[3], rotation[4], velocity[3], rpm; int gear, wheels_on_ground; };
struct VhWheel { float position[3], rotation[4]; };
extern "C" {
VhHost* vh_create(void* scene, int threads);
void vh_destroy(VhHost*);
void vh_add_box(VhHost*, const float* half, const float* position, const float* rotation, float friction);
int vh_add(VhHost*, int kind, const float* position, float yaw);
void vh_place(VhHost*, int car, const float* position, float yaw);
void vh_input(VhHost*, int car, float forward, float right, float brake, float handbrake);
void vh_solve(VhHost*, float dt);
void vh_state(const VhHost*, int car, float alpha, VhState* out);
int vh_wheels(const VhHost*, int car, float alpha, VhWheel* out, int most);
void* valk_newest_scene();
}

// ---- Boxes on the ground, seen from above ----

struct Obstacle { float x, z, c, s, half_length, half_width; int car; }; // car: its number, else below
static constexpr int LOOSE_THING = -2; // a crate or a ball lying about; -1 is a person, a bike or you

// Extent of one box along and across another one's heading.
static void extents(const Obstacle& me, const Obstacle& other, float& along, float& across) {
    float cosine = std::fabs(me.c * other.c + me.s * other.s), sine = std::fabs(me.c * other.s - me.s * other.c);
    along = me.half_length + other.half_length * cosine + other.half_width * sine;
    across = me.half_width + other.half_length * sine + other.half_width * cosine;
}
static bool in_front(const Obstacle& me, const Obstacle& other, float gap = 3.0f) {
    float dx = other.x - me.x, dz = other.z - me.z, forward = dx * me.c + dz * me.s, side = -dx * me.s + dz * me.c, along, across;
    extents(me, other, along, across);
    return forward > 0.1f && forward < along + gap && std::fabs(side) < across + 0.2f;
}
static bool overlaps(const Obstacle& a, const Obstacle& b) {
    float dx = b.x - a.x, dz = b.z - a.z, forward = dx * a.c + dz * a.s, side = -dx * a.s + dz * a.c, along, across;
    extents(a, b, along, across);
    return std::fabs(forward) < along && std::fabs(side) < across;
}
static Obstacle car_box(const std::array<float, 4>& p, int index) { return {p[0], p[1], p[2], p[3], 2.25f, 0.95f, index}; }

struct ObstacleGrid {
    static constexpr int CELLS = 144;
    std::vector<Obstacle> all;
    std::vector<std::vector<int>> cells;
    static int cell_of(float v) { return std::clamp(int((v + 1152.0f) / 16.0f), 0, CELLS - 1); }
    void clear() {
        all.clear();
        cells.resize(CELLS * CELLS);
        for (auto& c : cells) c.clear();
    }
    void add(const Obstacle& o) {
        cells[size_t(cell_of(o.z) * CELLS + cell_of(o.x))].push_back(int(all.size()));
        all.push_back(o);
    }
    // Calls fn for what is near, until it returns true.
    template <class F> bool around(const Obstacle& me, F&& fn) const {
        for (int z = std::max(cell_of(me.z) - 1, 0); z <= std::min(cell_of(me.z) + 1, CELLS - 1); ++z)
            for (int x = std::max(cell_of(me.x) - 1, 0); x <= std::min(cell_of(me.x) + 1, CELLS - 1); ++x)
                for (int k : cells[size_t(z * CELLS + x)])
                    if (fn(all[size_t(k)])) return true;
        return false;
    }
    bool clear_at(const Obstacle& me) const {
        return !around(me, [&](const Obstacle& o) { return (me.car < 0 || o.car != me.car) && overlaps(me, o); });
    }
};

// ---- The vehicles ----

enum VehicleKind { CAR_KIND, MOTORCYCLE_KIND, TANK_KIND, VEHICLE_KINDS };
static constexpr int WHEEL_COUNT[VEHICLE_KINDS] = {4, 2, 18};
static constexpr float SPAWN_HEIGHT[VEHICLE_KINDS] = {0.54f, 0.75f, 1.0f};
static constexpr float BOX_LENGTH[VEHICLE_KINDS] = {2.25f, 0.95f, 3.3f}, BOX_WIDTH[VEHICLE_KINDS] = {0.95f, 0.35f, 2.0f};

struct Wall { float half[3], position[3], rotation[4]; };
struct Keys { bool forward, back, left, right, handbrake; };

static Float3 vehicle_forward(const float* q) {
    return {2 * (q[0] * q[2] + q[1] * q[3]), 0, 1 - 2 * (q[0] * q[0] + q[1] * q[1])};
}

struct Fleet {
    struct Driver { int vehicle = -1, lap = 0; float s = 0, waited = 0, lost = 0, held = 0, around = 0; VhState state{}; };
    struct Tally {
        int route_end = 0, stuck = 0, tipped = 0, strayed = 0;
        double speed = 0, error = 0, worst_error = 0;
        long samples = 0, stopped = 0;
    };
    VhHost* host = nullptr;
    std::vector<Driver> drivers;
    ObstacleGrid grid;
    Tally tally;
    int mine[VEHICLE_KINDS] = {-1, -1, -1};
    int kind = CAR_KIND;
    bool driving = false;
    float steer = 0, command[4] = {0, 0, 0, 1};

    // `starts` are the distances along the routes where the traffic begins.
    void create(void* scene, const std::vector<Wall>& walls, const std::vector<Route>& routes, const std::vector<float>& starts) {
        const char* threads = std::getenv("VALK_VEHICLE_THREADS");
        host = vh_create(scene, threads ? std::atoi(threads) : 8);
        for (const Wall& w : walls) vh_add_box(host, w.half, w.position, w.rotation, 0.6f);
        drivers.assign(routes.size(), {});
        for (size_t i = 0; i < routes.size(); ++i) {
            drivers[i].s = starts[i];
            drivers[i].lap = int(starts[i] / std::max(routes[i].at.back(), 1.0f));
        }
        for (int& m : mine) m = -1;
        driving = false;
    }
    void destroy() {
        if (host) vh_destroy(host);
        host = nullptr;
    }

    static float yaw_of(const std::array<float, 4>& p) { return std::atan2(p[2], p[3]); }
    bool place_at(Driver& d, int index, const Route& r, float s) {
        const auto p = r.sample(s);
        if (!grid.clear_at(car_box(p, index))) return false;
        const float at[3] = {p[0], SPAWN_HEIGHT[CAR_KIND], p[1]};
        if (d.vehicle < 0) d.vehicle = vh_add(host, CAR_KIND, at, yaw_of(p));
        else vh_place(host, d.vehicle, at, yaw_of(p));
        vh_state(host, d.vehicle, 1.0f, &d.state);
        d.s = s;
        d.lap = int(s / std::max(r.at.back(), 1.0f));
        d.waited = d.lost = d.held = d.around = 0;
        grid.add(car_box(p, index));
        return true;
    }

    // Reads where everything is and decides what each driver does next. The scene must be at rest.
    void think(float dt, const std::vector<Route>& routes, const std::vector<Obstacle>& others) {
        grid.clear();
        for (const Obstacle& o : others) grid.add(o);
        for (size_t i = 0; i < drivers.size(); ++i) {
            Driver& d = drivers[i];
            if (d.vehicle < 0) continue;
            vh_state(host, d.vehicle, 1.0f, &d.state);
            const Float3 f = normalize(vehicle_forward(d.state.rotation));
            grid.add(car_box({d.state.position[0], d.state.position[2], f.x, f.z}, int(i)));
        }
        for (int k = 0; k < VEHICLE_KINDS; ++k) {
            if (mine[k] < 0) continue;
            VhState s;
            vh_state(host, mine[k], 1.0f, &s);
            const Float3 f = normalize(vehicle_forward(s.rotation));
            grid.add({s.position[0], s.position[2], f.x, f.z, BOX_LENGTH[k], BOX_WIDTH[k], -1});
            if (driving && k == kind) vh_input(host, mine[k], command[0], command[1], command[2], command[3]);
            else vh_input(host, mine[k], 0, 0, 0, 1);
        }
        for (size_t i = 0; i < drivers.size(); ++i) drive_one(int(i), dt, routes[i]);
    }

    void drive_one(int i, float dt, const Route& r) {
        Driver& d = drivers[size_t(i)];
        const float total = std::max(r.at.back(), 1.0f);
        if (d.vehicle < 0) { // waits until its starting place is clear
            if (!place_at(d, i, r, d.s) && (d.waited += dt) > 1.5f) { d.s += 9; d.waited = 0; }
            return;
        }
        const float x = d.state.position[0], z = d.state.position[2];
        const float speed = std::hypot(d.state.velocity[0], d.state.velocity[2]);
        const Float3 f = normalize(vehicle_forward(d.state.rotation));
        // The point being steered for stays a little ahead of the car.
        const float reach = std::clamp(0.8f * speed, 4.5f, 10.0f);
        const float keep = d.around > 0 ? -1.8f : 1.8f; // the other lane, while going round something
        auto target = r.sample(d.s, keep);
        for (int n = 0; n < 40 && std::hypot(target[0] - x, target[1] - z) < reach; ++n) target = r.sample(d.s += 0.5f, keep);
        const float distance = std::hypot(target[0] - x, target[1] - z);
        if (int(d.s / total) != d.lap) { // end of the street: start back in the other lane
            if (place_at(d, i, r, d.s)) ++tally.route_end;
            else vh_input(host, d.vehicle, 0, 0, 1, 0);
            return;
        }

        const float side = (target[0] - x) * -f.z + (target[1] - z) * f.x; // + is to the right
        const float ahead = (target[0] - x) * f.x + (target[1] - z) * f.z;
        const float angle = std::atan2(side, ahead);
        const float turn = std::atan2(2 * 2.9f * std::sin(angle), std::max(distance, 1.0f)) / 0.5236f;
        const auto further = r.sample(d.s + 8, keep);
        const float bend = std::acos(std::clamp(further[2] * target[2] + further[3] * target[3], -1.0f, 1.0f));
        float want = std::max(r.speed / (1 + 2.5f * std::max(bend, std::fabs(angle))), 2.5f);

        const Obstacle me = car_box({x, z, f.x, f.z}, i);
        const float gap = 3.0f + speed * speed / 10.0f; // room to stop
        bool loose = false;
        const bool blocked = grid.around(me, [&](const Obstacle& o) {
            if (o.car == i || (o.car == LOOSE_THING && d.around > 0)) return false;
            // Two cars facing each other's path: the lower number goes first.
            if (!in_front(me, o, gap) || (o.car > i && in_front(o, me, gap))) return false;
            loose = o.car == LOOSE_THING;
            return true;
        });
        // Held up by something lying in the road: go round it after a moment.
        d.held = blocked && loose ? d.held + dt : 0;
        d.around = std::max(d.around - dt, 0.0f);
        if (d.held > 2) { d.around = 6; d.held = 0; }
        if (d.around > 0) want = std::min(want, 4.0f);
        if (blocked) want = 0;

        float forward = 0, brake = 0;
        if (want == 0) brake = 1;
        else if (speed > want + 0.7f) brake = std::min(0.25f * (speed - want), 1.0f);
        else forward = std::clamp(0.25f * (want - speed) + 0.1f, 0.0f, 0.7f);
        vh_input(host, d.vehicle, forward, std::clamp(turn, -1.0f, 1.0f), brake, 0);

        const float* q = d.state.rotation;
        const bool tipped = 1 - 2 * (q[0] * q[0] + q[2] * q[2]) < 0.5f, strayed = distance > reach + 9;
        d.lost = tipped || strayed || (want > 0 && speed < 0.5f) ? d.lost + dt : 0;
        d.waited = blocked ? d.waited + dt : 0;
        if (d.lost > 5 || d.waited > 12) { // back onto the street, at the first free place further on
            for (float skip = 14; skip < 200; skip += 14)
                if (place_at(d, i, r, d.s + skip)) {
                    ++(tipped ? tally.tipped : strayed ? tally.strayed : tally.stuck);
                    return;
                }
        }

        // How far from its lane: the nearest of the last few points it has passed.
        float error = 1e9f;
        for (float back = 0; back < 14; back += 0.5f) {
            const auto p = r.sample(d.s - back);
            error = std::min(error, std::hypot(p[0] - x, p[1] - z));
        }
        tally.speed += speed;
        tally.error += error;
        tally.worst_error = std::max(tally.worst_error, double(error));
        tally.stopped += speed < 0.3f;
        ++tally.samples;
    }

    // ---- Your own vehicles ----

    // Puts the chosen vehicle on the road nearest to (x, z).
    void take(const Route& road, float x, float z) {
        float best = 0, nearest = 1e18f;
        for (float s = 0; s < road.at.back(); s += 2) {
            const auto p = road.sample(s);
            const float d = (p[0] - x) * (p[0] - x) + (p[1] - z) * (p[1] - z);
            if (d < nearest) { nearest = d; best = s; }
        }
        auto room = [&](float s) { // free here and for some way ahead
            for (float on = 0; on <= 30; on += 4) {
                const auto p = road.sample(s + on);
                if (!grid.clear_at({p[0], p[1], p[2], p[3], BOX_LENGTH[kind], BOX_WIDTH[kind], -1})) return false;
            }
            return true;
        };
        for (float s = best; s < best + 600; s += 6) {
            const auto p = road.sample(s);
            if (!room(s)) continue;
            const float at[3] = {p[0], SPAWN_HEIGHT[kind], p[1]};
            if (mine[kind] < 0) mine[kind] = vh_add(host, kind, at, yaw_of(p));
            else vh_place(host, mine[kind], at, yaw_of(p));
            driving = true;
            steer = 0;
            command[0] = command[1] = command[2] = 0;
            command[3] = 1;
            return;
        }
    }
    bool mine_state(float alpha, VhState& out) const {
        if (!driving || mine[kind] < 0) return false;
        vh_state(host, mine[kind], alpha, &out);
        return true;
    }
    // The next kind of vehicle takes this one's place; this one goes to a corner of the map.
    void next_kind() {
        VhState s;
        if (!mine_state(1.0f, s)) return;
        const Float3 f = vehicle_forward(s.rotation);
        const float yaw = std::atan2(f.x, f.z);
        const float garage[3] = {1150, SPAWN_HEIGHT[kind], 1100.0f + 12.0f * float(kind)};
        vh_place(host, mine[kind], garage, 0);
        kind = (kind + 1) % VEHICLE_KINDS;
        const float at[3] = {s.position[0], SPAWN_HEIGHT[kind], s.position[2]};
        if (mine[kind] < 0) mine[kind] = vh_add(host, kind, at, yaw);
        else vh_place(host, mine[kind], at, yaw);
        steer = 0;
    }
    void upright() {
        VhState s;
        if (!mine_state(1.0f, s)) return;
        const Float3 f = vehicle_forward(s.rotation);
        const float at[3] = {s.position[0], SPAWN_HEIGHT[kind] + 0.8f, s.position[2]};
        vh_place(host, mine[kind], at, std::atan2(f.x, f.z));
    }
    // Keys to pedals and wheel. Back brakes, then reverses; forward the other way round.
    void control(const Keys& keys, float dt) {
        VhState s;
        if (!mine_state(1.0f, s)) return;
        const Float3 f = normalize(vehicle_forward(s.rotation));
        const float rolling = s.velocity[0] * f.x + s.velocity[2] * f.z;
        float forward = 0, brake = 0;
        if (keys.forward) (rolling < -1 ? brake : forward) = 1;
        else if (keys.back) {
            if (rolling > 1) brake = 1;
            else forward = -1;
        }
        const float to = float(keys.right) - float(keys.left);
        const float rate = (to == 0 ? 5.0f : 3.0f) * dt;
        steer += std::clamp(to - steer, -rate, rate);
        command[0] = forward;
        command[1] = kind == TANK_KIND ? to : steer / (kind == CAR_KIND ? 1 + std::fabs(rolling) / 25 : 1.0f);
        command[2] = brake;
        command[3] = keys.handbrake ? 1.0f : 0.0f;
    }
};
