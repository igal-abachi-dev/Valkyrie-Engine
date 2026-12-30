// Mirrors src/desc.rs field for field.
#pragma once
#include <cstdint>

constexpr int MAX_WHEELS = 24, MAX_CURVE = 4;
constexpr int WHEELED = 0, MOTORCYCLE = 1, TRACKED = 2;
constexpr int CAST_RAY = 0, CAST_SPHERE = 1, CAST_CYLINDER = 2;

struct Curve { int32_t n; float points[MAX_CURVE][2]; };
struct WheelDesc {
    float position[3], suspension_direction[3], steering_axis[3];
    float radius, width, suspension_min, suspension_max, preload;
    int32_t spring_mode;
    float spring, damper, inertia, angular_damping, max_steer, brake_torque, handbrake_torque;
    Curve longitudinal, lateral;
    float track_longitudinal, track_lateral;
    float wheel_up[3], wheel_forward[3], force_point[3];
    int32_t use_force_point;
};
struct EngineDesc { float max_torque, min_rpm, max_rpm, inertia, angular_damping; Curve torque; };
struct TransmissionDesc {
    int32_t automatic, n_forward;
    float forward[8];
    int32_t n_reverse;
    float reverse[4];
    float switch_time, clutch_release_time, switch_latency, shift_up_rpm, shift_down_rpm, clutch_strength;
};
struct DifferentialDesc { int32_t left, right; float ratio, split, limited_slip, torque_ratio; };
struct AntiRollBarDesc { int32_t left, right; float stiffness; };
struct LeanDesc { float max_lean, spring, damping, integration, integration_decay, smoothing; };
struct TrackDesc { float inertia, angular_damping, brake_torque, ratio; int32_t driven_wheel, n_wheels, wheels[12]; };
struct VehicleDesc {
    int32_t kind;
    float mass, inertia[3], half[3], box_centre[3], max_pitch_roll;
    int32_t n_wheels;
    WheelDesc wheels[MAX_WHEELS];
    EngineDesc engine;
    TransmissionDesc transmission;
    int32_t n_differentials;
    DifferentialDesc differentials[4];
    float centre_limited_slip;
    int32_t n_anti_roll;
    AntiRollBarDesc anti_roll[4];
    LeanDesc lean;
    TrackDesc tracks[2];
    int32_t cast;
    float cast_radius;
};
struct Input { float forward, right, brake, handbrake, left_ratio, right_ratio; };
struct VehicleState {
    float position[3], rotation[4], velocity[3], angular_velocity[3];
    float rpm;
    int32_t gear, wheels_on_ground;
};
