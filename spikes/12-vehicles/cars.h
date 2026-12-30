// One car, built on each engine's own vehicle code. The numbers are those of PhysX's
// four-wheel-drive example (snippets/media/vehicledata): 2,014 kg, 500 Nm, 5 gears.
// Axes: y up, z forward, x sideways. Ground friction and tyre friction are both 1.0.
#pragma once
#include <cstdint>

struct CarState {
    float pos[3];       // centre of mass
    float speed;        // along the car's forward axis, m/s
    float velocity[3];
    float yaw_rate;     // about the world's up axis, rad/s
    float up_y;         // 1 = upright, below 0 = on its roof
};

struct Cars {
    virtual ~Cars() = default;
    // throttle and brake 0..1, steer -1..1 (1 = the full 30 degrees).
    virtual void input(int car, float throttle, float steer, float brake) = 0;
    virtual void step() = 0;  // 1/60 s
    virtual CarState state(int car) const = 0;
};

// Cars stand on flat ground in a grid, 20 to a row, 8 m apart sideways and 12 m in z.
// A slope is made by tilting gravity: the cars face uphill.
Cars* make_jolt(int count, float slope_degrees, int threads);
Cars* make_physx(int count, float slope_degrees, int threads);
// The PhysX example pushes on the body 29 cm above the road; this variant pushes at road level, as Jolt does.
Cars* make_physx_road(int count, float slope_degrees, int threads);
