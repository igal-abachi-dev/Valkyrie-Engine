// Havok, through the free WebAssembly build (@babylonjs/havok, MIT), on the same tests as
// src/accuracy.rs and the wall in src/dynamics.rs. Single-threaded WebAssembly, so only
// its accuracy compares; its speed does not.
//   node havok.mjs <path to the package's lib/esm folder>
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { pathToFileURL } from "node:url";

const lib = process.argv[2];
const { default: HavokPhysics } = await import(pathToFileURL(join(lib, "HavokPhysics_es.js")));
const hk = await HavokPhysics({ wasmBinary: readFileSync(join(lib, "HavokPhysics.wasm")) });
const DT = 1 / 60;
const IDENTITY = [0, 0, 0, 1];

function ok(result) {
    const code = Array.isArray(result) ? result[0] : result;
    if (code !== hk.Result.RESULT_OK) throw new Error("Havok call failed");
    return Array.isArray(result) ? result[1] : undefined;
}

const box = (half, pos, extra = {}) => ({ half, pos, motion: 2, ...extra });
const ball = (radius, pos, extra = {}) => ({ radius, pos, motion: 2, ...extra });
const floor = () => box([500, 1, 500], [0, -1, 0], { motion: 0 });

class World {
    constructor(descs, { gravity = [0, -9.81, 0], friction = 0.5, restitution = 0 } = {}) {
        this.world = ok(hk.HP_World_Create());
        ok(hk.HP_World_SetGravity(this.world, gravity));
        ok(hk.HP_World_SetIdealStepTime(this.world, DT));
        ok(hk.HP_World_SetSpeedLimit(this.world, 1000, 1000));
        this.pos = descs.map((d) => d.pos);
        this.welds = [];
        const material = [friction, friction, restitution, hk.MaterialCombine.MAXIMUM, hk.MaterialCombine.MAXIMUM];
        this.bodies = descs.map((d) => {
            const shape = d.radius
                ? ok(hk.HP_Shape_CreateSphere([0, 0, 0], d.radius))
                : ok(hk.HP_Shape_CreateBox([0, 0, 0], IDENTITY, d.half.map((h) => 2 * h)));
            ok(hk.HP_Shape_SetMaterial(shape, material));
            ok(hk.HP_Shape_SetDensity(shape, 1000));
            const body = ok(hk.HP_Body_Create());
            ok(hk.HP_Body_SetShape(body, shape));
            ok(hk.HP_Body_SetMotionType(body, d.motion === 0 ? hk.MotionType.STATIC : hk.MotionType.DYNAMIC));
            ok(hk.HP_Body_SetQTransform(body, [d.pos, IDENTITY]));
            if (d.motion !== 0) {
                ok(hk.HP_Body_SetMassProperties(body, ok(hk.HP_Shape_BuildMassProperties(shape))));
                ok(hk.HP_Body_SetLinearDamping(body, 0));
                ok(hk.HP_Body_SetAngularDamping(body, 0));
                ok(hk.HP_Body_SetActivationControl(body, hk.ActivationControl.ALWAYS_ACTIVE));
                if (d.vel) ok(hk.HP_Body_SetLinearVelocity(body, d.vel));
            }
            ok(hk.HP_World_AddBody(this.world, body, false));
            return body;
        });
        descs.forEach((d, i) => {
            if (!d.pin) return;
            const anchor = ok(hk.HP_Body_Create());
            ok(hk.HP_Body_SetMotionType(anchor, hk.MotionType.STATIC));
            ok(hk.HP_Body_SetQTransform(anchor, [d.pin, IDENTITY]));
            ok(hk.HP_World_AddBody(this.world, anchor, false));
            this.joint(anchor, this.bodies[i], [0, 0, 0], d.pin.map((p, k) => p - d.pos[k]), false);
        });
    }
    joint(a, b, pivotA, pivotB, rigid) {
        const c = ok(hk.HP_Constraint_Create());
        ok(hk.HP_Constraint_SetParentBody(c, a));
        ok(hk.HP_Constraint_SetChildBody(c, b));
        ok(hk.HP_Constraint_SetAnchorInParent(c, pivotA, [1, 0, 0], [0, 1, 0]));
        ok(hk.HP_Constraint_SetAnchorInChild(c, pivotB, [1, 0, 0], [0, 1, 0]));
        const A = hk.ConstraintAxis;
        const axes = [A.LINEAR_X, A.LINEAR_Y, A.LINEAR_Z, ...(rigid ? [A.ANGULAR_X, A.ANGULAR_Y, A.ANGULAR_Z] : [])];
        for (const axis of axes) ok(hk.HP_Constraint_SetAxisMode(c, axis, hk.ConstraintAxisLimitMode.LOCKED));
        if (rigid) ok(hk.HP_Constraint_SetCollisionsEnabled(c, 1)); // as in Jolt and Rapier
        ok(hk.HP_Constraint_SetEnabled(c, 1));
        return c;
    }
    weld(a, b) {
        const half = this.pos[b].map((p, k) => (p - this.pos[a][k]) / 2);
        this.welds.push(this.joint(this.bodies[a], this.bodies[b], half, half.map((h) => -h), true));
    }
    breakWelds(maxForce) {
        let broken = 0;
        this.welds.forEach((c, i) => {
            if (!c) return;
            const [result, linear] = hk.HP_Constraint_GetAppliedImpulses(c);
            ok(result);
            if (Math.hypot(...linear) / DT <= maxForce) return;
            ok(hk.HP_Constraint_SetEnabled(c, 0));
            ok(hk.HP_Constraint_Release(c));
            this.welds[i] = null;
            ++broken;
        });
        return broken;
    }
    step(ticks = 1) {
        for (let i = 0; i < ticks; ++i) ok(hk.HP_World_Step(this.world, DT));
    }
    at(i) { return ok(hk.HP_Body_GetQTransform(this.bodies[i]))[0]; }
    velocity(i) { return ok(hk.HP_Body_GetLinearVelocity(this.bodies[i])); }
    setVelocity(i, v) { ok(hk.HP_Body_SetLinearVelocity(this.bodies[i], v)); }
}

const pct = (measured, truth) => ((measured - truth) / truth) * 100;
const signed = (v, digits) => (v >= 0 ? "+" : "") + v.toFixed(digits);
const report = (test, value) => console.log(`havok   ${test.padEnd(34)} ${value}`);
const g = 9.81;

{ // 1. free fall
    const w = new World([ball(0.5, [0, 100, 0])]);
    w.step(120);
    report("free fall 2 s, distance error", `${signed(pct(100 - w.at(0)[1], g * 2), 3)} %`);
}
for (const deg of [20, 35]) { // 2. slope
    const s = Math.sin((deg * Math.PI) / 180), c = Math.cos((deg * Math.PI) / 180);
    const w = new World([box([0.5, 0.25, 0.5], [0, 0.25, 0]), floor()], { gravity: [g * s, -g * c, 0] });
    w.step(120);
    const slid = w.at(0)[0];
    if (deg < 26.6) report("slope 20 deg, creep (truth 0 m)", `${slid.toFixed(4)} m`);
    else report("slope 35 deg, slide distance error", `${signed(pct(slid, 0.5 * g * (s - 0.5 * c) * 4), 2)} %`);
}
{ // 3. bounce
    const w = new World([ball(0.5, [0, 5.5, 0]), floor()], { restitution: 0.8 });
    let hit = false, peak = 0;
    for (let t = 0; t < 240; ++t) {
        w.step();
        hit ||= w.velocity(0)[1] > 0;
        if (hit) peak = Math.max(peak, w.at(0)[1] - 0.5);
    }
    report("bounce height e=0.8 error", `${signed(pct(peak, 3.2), 1)} %`);
}
{ // 4. pendulum
    const s = Math.sin(Math.PI / 18), c = Math.cos(Math.PI / 18);
    const w = new World([ball(0.1, [2 * s, 5 - 2 * c, 0], { pin: [0, 5, 0] })]);
    let lastX = w.at(0)[0], late = 0;
    const crossings = [];
    for (let t = 1; t <= 3600; ++t) {
        w.step();
        const x = w.at(0)[0];
        if (lastX > 0 && x <= 0) crossings.push((t - 1 + lastX / (lastX - x)) * DT);
        lastX = x;
        if (t > 3300) late = Math.max(late, Math.abs(x));
    }
    const period = (crossings.at(-1) - crossings[0]) / (crossings.length - 1);
    const truth = 2 * Math.PI * Math.sqrt(2 / g) * (1 + (Math.PI / 18) ** 2 / 16);
    report("pendulum period error", `${signed(pct(period, truth), 3)} %`);
    report("pendulum amplitude after 60 s", `${((late / (2 * s)) * 100).toFixed(1)} % of start`);
}
{ // 6. stack of 20
    const bodies = Array.from({ length: 20 }, (_, i) => box([0.5, 0.5, 0.5], [0, 0.5 + i, 0]));
    const w = new World([...bodies, floor()]);
    w.step(600);
    const top = w.at(19);
    report("stack of 20: top sag / drift", `${(19.5 - top[1]).toFixed(4)} m / ${Math.hypot(top[0], top[2]).toFixed(4)} m`);
}
{ // 7. 100:1 load
    const big = 0.2 * Math.cbrt(100);
    const w = new World([box([0.2, 0.2, 0.2], [0, 0.2, 0]), box([big, big, big], [0, 0.4 + big, 0]), floor()]);
    w.step(600);
    report("100:1 load, sink into light box", `${Math.max(0, 0.4 + big - w.at(1)[1]).toFixed(4)} m (box is 0.4 m)`);
}
for (const speed of [30, 100, 300]) { // 8. fast ball
    const w = new World([ball(0.1, [-10, 2, 0], { vel: [speed, 0, 0] }), box([0.05, 4, 4], [0, 2, 0], { motion: 0 })], { gravity: [0, 0, 0] });
    w.step(60);
    report(`ball at ${speed} m/s vs 10 cm wall`, w.at(0)[0] > 0 ? "PASSES THROUGH" : "stopped");
}
{ // 8b. dropped balls
    const balls = Array.from({ length: 8 }, (_, i) => ball(0.1, [i - 3.5, 210 + i * 0.065, 0]));
    const w = new World([...balls, box([8, 0.01, 4], [0, 10, 0], { motion: 0 })]);
    w.step(480);
    report("balls dropped 200 m onto 2 cm plate", `${balls.filter((_, i) => w.at(i)[1] < 10).length} of 8 pass through`);
}
{ // 8c. weld force reading
    const w = new World([box([0.5, 0.5, 0.5], [0, 10, 0], { motion: 0 }), box([0.5, 0.5, 0.5], [0, 8.5, 0])]);
    w.weld(0, 1);
    w.step(240);
    const reading = [4, 2, 1.2, 0.8, 0.5, 0.25].find((f) => w.breakWelds(9810 * f) > 0);
    report("weld holding 1,000 kg, reported force", reading ? `above ${reading} x the weight` : "below 0.25 x the weight");
}
{ // The wall from dynamics.rs.
    const SIDE = 12, HIGH = 15, ring = [];
    for (let x = 0; x < SIDE; ++x) ring.push([x, 0]);
    for (let z = 1; z < SIDE; ++z) ring.push([SIDE - 1, z]);
    for (let x = SIDE - 2; x >= 0; --x) ring.push([x, SIDE - 1]);
    for (let z = SIDE - 2; z >= 1; --z) ring.push([0, z]);
    const bodies = [];
    for (let y = 0; y < HIGH; ++y) for (const [x, z] of ring) bodies.push(box([0.5, 0.25, 0.5], [x, 0.25 + 0.5 * y, z]));
    const bricks = bodies.length;
    bodies.push(ball(2, [5.5, 2.1, -30]), box([100, 1, 100], [0, -1, 0], { motion: 0 }));
    const w = new World(bodies);
    const id = (k, y) => y * ring.length + k;
    let welds = 0;
    for (let y = 0; y < HIGH; ++y)
        for (let k = 0; k < ring.length; ++k) {
            w.weld(id(k, y), id((k + 1) % ring.length, y)), ++welds;
            if (y + 1 < HIGH) w.weld(id(k, y), id(k, y + 1)), ++welds;
        }
    let atRest = 0, broken = 0, ms = 0;
    for (let tick = 0; tick < 900; ++tick) {
        if (tick === 180) atRest = broken, w.setVelocity(bricks, [0, 2, 40]);
        if (tick < 180) w.setVelocity(bricks, [0, 0, 0]);
        const start = performance.now();
        w.step();
        if (tick >= 120) broken += w.breakWelds(60000);
        ms += performance.now() - start;
    }
    console.log(`havok destruction bricks=${bricks} welds=${welds} broken_before_hit=${atRest} broken=${broken} mean_ms=${(ms / 900).toFixed(3)}`);
}
