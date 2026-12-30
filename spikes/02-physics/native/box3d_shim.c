#include "box3d/box3d.h"
#include "shim.h"

#include <stdlib.h>
#include <string.h>

typedef struct World {
    b3WorldId id;
    b3BodyId* bodies;
    int count;
    b3RecPlayer* player; // owns the world when it was restored from a snapshot
    b3Recording* recording;
    int saved_size;
    b3JointId* welds;
    int weld_count, weld_capacity;
} World;

void* b3s_create(const BodyDesc* descs, int count, const Params* params, int threads) {
    World* w = calloc(1, sizeof(World));
    b3WorldDef wd = b3DefaultWorldDef();
    wd.workerCount = (uint32_t)threads;
    wd.enableSleep = false;
    wd.gravity = (b3Vec3){params->gravity[0], params->gravity[1], params->gravity[2]};
    w->id = b3CreateWorld(&wd);
    w->count = count;
    w->bodies = calloc((size_t)count, sizeof(b3BodyId));
    for (int i = 0; i < count; ++i) {
        const BodyDesc* d = &descs[i];
        b3BodyDef bd = b3DefaultBodyDef();
        bd.type = d->motion == 0 ? b3_staticBody : d->motion == 1 ? b3_kinematicBody : b3_dynamicBody;
        bd.position = (b3Pos){d->pos[0], d->pos[1], d->pos[2]};
        bd.linearVelocity = (b3Vec3){d->vel[0], d->vel[1], d->vel[2]};
        bd.angularVelocity = (b3Vec3){d->angvel[0], d->angvel[1], d->angvel[2]};
        bd.linearDamping = 0.0f;
        bd.angularDamping = 0.0f;
        w->bodies[i] = b3CreateBody(w->id, &bd);
        b3ShapeDef sd = b3DefaultShapeDef();
        sd.density = 1000.0f;
        sd.baseMaterial.friction = params->friction;
        sd.baseMaterial.restitution = params->restitution;
        if (d->shape == 0) {
            b3BoxHull hull = b3MakeBoxHull(d->half[0], d->half[1], d->half[2]);
            b3CreateHullShape(w->bodies[i], &sd, &hull.base);
        } else if (d->shape == 1) {
            b3Sphere s = {{0.0f, 0.0f, 0.0f}, d->half[0]};
            b3CreateSphereShape(w->bodies[i], &sd, &s);
        } else {
            b3Capsule c = {{0.0f, -d->half[1], 0.0f}, {0.0f, d->half[1], 0.0f}, d->half[0]};
            b3CreateCapsuleShape(w->bodies[i], &sd, &c);
        }
        if (d->pinned) {
            b3BodyDef anchor = b3DefaultBodyDef();
            anchor.position = (b3Pos){d->pin[0], d->pin[1], d->pin[2]};
            b3SphericalJointDef j = b3DefaultSphericalJointDef();
            j.base.bodyIdA = b3CreateBody(w->id, &anchor);
            j.base.bodyIdB = w->bodies[i];
            j.base.localFrameA.q = b3Quat_identity;
            j.base.localFrameB.q = b3Quat_identity;
            j.base.localFrameB.p = (b3Vec3){d->pin[0] - d->pos[0], d->pin[1] - d->pos[1], d->pin[2] - d->pos[2]};
            b3CreateSphericalJoint(w->id, &j);
        }
    }
    return w;
}

void b3s_step(void* p, float dt) { b3World_Step(((World*)p)->id, dt, 4); }

void b3s_state(void* p, float* out) {
    World* w = p;
    for (int i = 0; i < w->count; ++i, out += 13) {
        b3Pos x = b3Body_GetPosition(w->bodies[i]);
        b3Quat q = b3Body_GetRotation(w->bodies[i]);
        b3Vec3 v = b3Body_GetLinearVelocity(w->bodies[i]);
        b3Vec3 a = b3Body_GetAngularVelocity(w->bodies[i]);
        float s[13] = {(float)x.x, (float)x.y, (float)x.z, q.v.x, q.v.y, q.v.z, q.s, v.x, v.y, v.z, a.x, a.y, a.z};
        memcpy(out, s, sizeof s);
    }
}

void b3s_set_velocity(void* p, int body, float x, float y, float z) {
    World* w = p;
    b3Body_SetLinearVelocity(w->bodies[body], (b3Vec3){x, y, z});
}

// A snapshot is the seed image Box3D writes when a recording starts.
int b3s_save(void* p, uint8_t* out, int capacity) {
    World* w = p;
    if (out == NULL) {
        if (w->recording == NULL) w->recording = b3CreateRecording(0);
        b3World_StartRecording(w->id, w->recording);
        b3World_StopRecording(w->id);
        w->saved_size = b3Recording_GetSize(w->recording);
        return w->saved_size;
    }
    if (capacity >= w->saved_size) memcpy(out, b3Recording_GetData(w->recording), (size_t)w->saved_size);
    return w->saved_size;
}

void* b3s_restore(const uint8_t* data, int size, const void* original, int threads) {
    const World* src = original;
    b3RecPlayer* player = b3RecPlayer_Create(data, size, threads);
    if (player == NULL || b3RecPlayer_GetBodyCount(player) != src->count) return NULL;
    World* w = calloc(1, sizeof(World));
    w->player = player;
    w->id = b3RecPlayer_GetWorldId(player);
    w->count = src->count;
    w->bodies = calloc((size_t)w->count, sizeof(b3BodyId));
    for (int i = 0; i < w->count; ++i) w->bodies[i] = b3RecPlayer_GetBodyId(player, i);
    return w;
}

void b3s_destroy(void* p) {
    World* w = p;
    if (w->recording) b3DestroyRecording(w->recording);
    if (w->player) b3RecPlayer_Destroy(w->player);
    else b3DestroyWorld(w->id);
    free(w->welds);
    free(w->bodies);
    free(w);
}

void b3s_weld(void* p, int a, int b) {
    World* w = p;
    b3Pos pa = b3Body_GetPosition(w->bodies[a]), pb = b3Body_GetPosition(w->bodies[b]);
    b3Vec3 half = {0.5f * (float)(pb.x - pa.x), 0.5f * (float)(pb.y - pa.y), 0.5f * (float)(pb.z - pa.z)};
    b3WeldJointDef j = b3DefaultWeldJointDef();
    j.base.bodyIdA = w->bodies[a];
    j.base.bodyIdB = w->bodies[b];
    j.base.localFrameA.p = half;
    j.base.localFrameA.q = b3Quat_identity;
    j.base.localFrameB.p = (b3Vec3){-half.x, -half.y, -half.z};
    j.base.localFrameB.q = b3Quat_identity;
    j.base.collideConnected = true; // as in Jolt and Rapier
    if (w->weld_count == w->weld_capacity) {
        w->weld_capacity = w->weld_capacity ? w->weld_capacity * 2 : 256;
        w->welds = realloc(w->welds, (size_t)w->weld_capacity * sizeof(b3JointId));
    }
    w->welds[w->weld_count++] = b3CreateWeldJoint(w->id, &j);
}

int b3s_break_welds(void* p, float max_force) {
    World* w = p;
    int broken = 0;
    for (int i = 0; i < w->weld_count; ++i) {
        if (B3_IS_NULL(w->welds[i])) continue;
        if (b3Length(b3Joint_GetConstraintForce(w->welds[i])) <= max_force) continue;
        b3DestroyJoint(w->welds[i], true);
        w->welds[i] = b3_nullJointId;
        ++broken;
    }
    return broken;
}

void b3s_wind(void* p, int body) {
    World* w = p;
    b3ShapeId shape;
    if (b3Body_GetShapes(w->bodies[body], &shape, 1) == 1)
        b3Shape_ApplyWind(shape, b3Vec3_zero, 1.0f, 0.0f, 1000.0f, true);
}
