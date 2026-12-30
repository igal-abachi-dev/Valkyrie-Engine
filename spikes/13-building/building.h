// A lived-in four-storey building as physics bodies: columns, floor slabs, outer walls with
// window openings, corridor and room walls with doors, offices below, homes above, and people.
// The same building is used by the test here and by the viewer of spike 9.
// Footprint 16 x 12 m around the origin, floors 3.2 m apart, ground at y = 0.
#pragma once
#include <cmath>
#include <utility>
#include <vector>

#include "../02-physics/native/shim.h"

enum class Part { Ground, Column, Slab, Wall, InnerWall, Desk, Chair, Shelf, Bed, Sofa, Table, Torso, Head, Leg, Arm, Car };

inline bool is_structure(Part p) { return p == Part::Column || p == Part::Slab || p == Part::Wall || p == Part::InnerWall; }
inline bool is_furniture(Part p) { return p >= Part::Desk && p <= Part::Table; }
inline bool is_person(Part p) { return p >= Part::Torso && p <= Part::Arm; }

struct Link {  // ball joint between two bodies at a world point
    int a, b;
    float at[3];
};

struct Building {
    std::vector<BodyDesc> bodies;
    std::vector<Part> parts;
    std::vector<std::pair<int, int>> welds;
    std::vector<Link> links;
    int car = -1;
    int people = 0;

    int add(Part part, int shape, int motion, float x, float y, float z, float hx, float hy, float hz) {
        BodyDesc b{};
        b.shape = shape;
        b.motion = motion;
        b.half[0] = hx;
        b.half[1] = hy;
        b.half[2] = hz;
        b.pos[0] = x;
        b.pos[1] = y;
        b.pos[2] = z;
        bodies.push_back(b);
        parts.push_back(part);
        return int(bodies.size()) - 1;
    }
};

// held = true: the building and its contents start as kinematic bodies that stay put until
// released, as a game would do. false: they are free bodies from the start. People are always
// held, standing for an animated character, until something reaches them.
// The vehicle waits in front of the window of the second bay, facing the building.
inline Building make_building(bool held, bool truck = false) {
    Building b;
    const int motion = held ? 1 : 2;
    const int ground = b.add(Part::Ground, 0, 0, 0, -1.0f, 0, 80, 1, 80);
    auto box = [&](Part p, float x, float y, float z, float hx, float hy, float hz) { return b.add(p, 0, motion, x, y, z, hx, hy, hz); };
    auto weld = [&](int first, int second) {
        if (first >= 0 && second >= 0) b.welds.emplace_back(first, second);
    };
    auto person = [&](float x, float floor, float z) {
        const int torso = b.add(Part::Torso, 0, 1, x, floor + 1.125f, z, 0.17f, 0.29f, 0.11f);
        const int head = b.add(Part::Head, 1, 1, x, floor + 1.545f, z, 0.12f, 0, 0);
        b.links.push_back({torso, head, {x, floor + 1.42f, z}});
        for (float side : {-1.0f, 1.0f}) {
            const int leg = b.add(Part::Leg, 2, 1, x + side * 0.1f, floor + 0.415f, z, 0.08f, 0.33f, 0);
            const int arm = b.add(Part::Arm, 2, 1, x + side * 0.23f, floor + 1.08f, z, 0.05f, 0.26f, 0);
            b.links.push_back({torso, leg, {x + side * 0.1f, floor + 0.83f, z}});
            b.links.push_back({torso, arm, {x + side * 0.2f, floor + 1.36f, z}});
        }
        ++b.people;
    };

    int slab_below[4][3];
    for (auto& row : slab_below)
        for (int& s : row) s = ground;

    for (int storey = 0; storey < 4; ++storey) {
        const float y = 3.2f * float(storey);
        int column[5][4], slab[4][3];
        for (int i = 0; i < 5; ++i)
            for (int j = 0; j < 4; ++j) column[i][j] = box(Part::Column, -8.0f + 4 * i, y + 1.474f, -6.0f + 4 * j, 0.175f, 1.473f, 0.175f);
        for (int i = 0; i < 4; ++i)
            for (int j = 0; j < 3; ++j) slab[i][j] = box(Part::Slab, -6.0f + 4 * i, y + 3.075f, -4.0f + 4 * j, 1.995f, 0.124f, 1.995f);
        for (int i = 0; i < 4; ++i)
            for (int j = 0; j < 3; ++j) {
                for (int di = 0; di < 2; ++di)
                    for (int dj = 0; dj < 2; ++dj) {
                        weld(column[i + di][j + dj], slab[i][j]);
                        weld(slab_below[i][j], column[i + di][j + dj]);
                    }
            }
        for (int i = 0; i < 4; ++i)
            for (int j = 0; j < 3; ++j) {
                if (i < 3) weld(slab[i][j], slab[i + 1][j]);
                if (j < 2) weld(slab[i][j], slab[i][j + 1]);
            }

        // Outer walls: in each bay a pier, a window with sill and lintel, a pier.
        auto outer = [&](bool along_x, float start, float line, int column_a, int column_b, int below, int above) {
            auto piece = [&](float centre, float half, float cy, float hy) {
                const int id = along_x ? box(Part::Wall, start + centre, y + cy, line, half, hy, 0.1f)
                                       : box(Part::Wall, line, y + cy, start + centre, 0.1f, hy, half);
                weld(below, id);
                return id;
            };
            const int left = piece(0.63f, 0.448f, 1.474f, 1.472f), right = piece(3.37f, 0.448f, 1.474f, 1.472f);
            const int sill = piece(2.0f, 0.918f, 0.451f, 0.449f);
            const int lintel = along_x ? box(Part::Wall, start + 2.0f, y + 2.647f, line, 0.918f, 0.299f, 0.1f)
                                       : box(Part::Wall, line, y + 2.647f, start + 2.0f, 0.1f, 0.299f, 0.918f);
            weld(column_a, left);
            weld(column_b, right);
            weld(left, above);
            weld(right, above);
            weld(left, sill);
            weld(right, sill);
            weld(left, lintel);
            weld(right, lintel);
            weld(lintel, above);
        };
        for (int i = 0; i < 4; ++i) {
            outer(true, -8.0f + 4 * i, 6.0f, column[i][3], column[i + 1][3], slab_below[i][2], slab[i][2]);
            outer(true, -8.0f + 4 * i, -6.0f, column[i][0], column[i + 1][0], slab_below[i][0], slab[i][0]);
        }
        for (int j = 0; j < 3; ++j) {
            outer(false, -6.0f + 4 * j, -8.0f, column[0][j], column[0][j + 1], slab_below[0][j], slab[0][j]);
            outer(false, -6.0f + 4 * j, 8.0f, column[4][j], column[4][j + 1], slab_below[3][j], slab[3][j]);
        }

        // Corridor walls with a door in each bay, and walls between the rooms.
        for (int i = 0; i < 4; ++i)
            for (int side = 0; side < 2; ++side) {
                const float x = -8.0f + 4 * i, z = side ? 2.0f : -2.0f;
                const int c = side ? 2 : 1, below = slab_below[i][1], above = slab[i][1];
                const int wide = box(Part::InnerWall, x + 0.93f, y + 1.474f, z, 0.748f, 1.472f, 0.05f);
                const int narrow = box(Part::InnerWall, x + 3.25f, y + 1.474f, z, 0.568f, 1.472f, 0.05f);
                weld(column[i][c], wide);
                weld(column[i + 1][c], narrow);
                for (int id : {wide, narrow}) {
                    weld(below, id);
                    weld(id, above);
                }
            }
        for (int i = 1; i < 4; ++i)
            for (int side = 0; side < 2; ++side) {
                const float z = side ? 4.0f : -4.0f;
                const int id = box(Part::InnerWall, -8.0f + 4 * i, y + 1.474f, z, 0.05f, 1.472f, 1.818f);
                weld(column[i][side ? 2 : 0], id);
                weld(column[i][side ? 3 : 1], id);
                weld(slab_below[i][side ? 2 : 0], id);
                weld(id, slab[i][side ? 2 : 0]);
            }

        // Rooms: offices on the lower two floors, homes above.
        for (int i = 0; i < 4; ++i)
            for (int side = 0; side < 2; ++side) {
                const float s = side ? 1.0f : -1.0f, cx = -6.0f + 4 * i, cz = 4.0f * s;
                auto put = [&](Part p, float dx, float dz, float hx, float hy, float hz) { box(p, cx + dx, y + hy + 0.001f, cz + s * dz, hx, hy, hz); };
                put(Part::Shelf, 1.7f, 0.0f, 0.17f, 0.9f, 0.5f);
                if (storey < 2) {
                    for (float dx : {-0.8f, 0.8f}) {
                        put(Part::Desk, dx, 0.5f, 0.68f, 0.375f, 0.35f);
                        put(Part::Chair, dx, -0.25f, 0.25f, 0.25f, 0.25f);
                        person(cx + dx, y, cz + s * -1.2f);
                    }
                } else {
                    put(Part::Bed, -0.8f, 0.9f, 1.0f, 0.25f, 0.75f);
                    put(Part::Sofa, -0.8f, -1.35f, 0.9f, 0.4f, 0.4f);
                    put(Part::Table, 0.7f, -0.2f, 0.6f, 0.375f, 0.4f);
                    put(Part::Chair, 0.7f, -0.9f, 0.23f, 0.25f, 0.23f);
                    put(Part::Chair, 0.7f, 0.5f, 0.23f, 0.25f, 0.23f);
                    person(cx - 0.5f, y, cz + s * -0.4f);
                    person(cx + 0.7f, y, cz + s * 1.3f);
                }
            }
        person(-3.0f, y, 0.0f);
        person(3.0f, y, 0.5f);

        for (int i = 0; i < 4; ++i)
            for (int j = 0; j < 3; ++j) slab_below[i][j] = slab[i][j];
    }

    // A 2.4 t car-sized block, or a 16 t truck-sized one, 4.7 m short of the wall.
    if (truck)
        b.car = b.add(Part::Car, 0, 2, -2.0f, 0.91f, 12.9f, 1.1f, 0.9f, 2.0f);
    else
        b.car = b.add(Part::Car, 0, 2, -2.0f, 0.46f, 12.0f, 0.6f, 0.45f, 1.1f);
    return b;
}
