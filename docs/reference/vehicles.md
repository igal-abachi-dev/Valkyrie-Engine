# Vehicles

Written by the test `valkyrie-vehicle/tests/presets.rs`: the figures are measured on a flat floor with grip 1.

## Making and driving one

`edit` with `{"op": "call", "name": "vehicle", "args": {"kind": "car", "x": 0, "y": 0.7, "z": 0,
"heading": 0}}` makes a vehicle. It needs ground under it: an entity with `Transform` and `BoxShape`. `query` with
`Vehicle` finds it. It drives when you set fields of `VehicleInput` on it and `step`.

- Cars and motorcycles: `throttle`, `brake`, `steer` (right is positive), `handbrake` (the cars' rear wheels, both of the motorcycle's).
- Backwards: `reverse` true, then `throttle`. Braking never selects reverse.
- Tanks: `left_track` and `right_track`, -1 to 1, and `brake`. Opposite signs turn on the spot.
- Every value stays until you change it. All zero rolls freely: set `brake` to 1 to park.

## Which to use

`hot_hatch` (front driven, 8 gears), `sport_coupe` (rear driven, the one that drifts) and
`electric_sedan` (all wheel driven, one gear, the quickest) are built from the published figures of real cars:
a game about driving should start from one of them. `car` and the others follow the samples the driving
model came with.

Every vehicle carries a `Handling` component. In the three it is set; in the others it is all zero, and
you can change it: braking
and cornering share the tyre's grip (`combined`), a loaded tyre grips less for its load
(`load_sensitivity`), air and road slow it (`drag_area`, `rolling`), air presses it down
(`downforce_area`), the wheels turn less at speed (`steer_fade`) and follow a slide (`self_steer`), the
gearbox listens to the pedal (`by_pedal`), and sliding tyres leave marks (`skid_marks`), darker the harder they slide.

The driving helps are in it too, each switchable at any time: `abs`, `traction` (0 to 1) and `stability`
(0 to 1; the handbrake switches it off). The handling is meant to sit between an arcade racer and a
simulator: for a drifting game lower `stability` and `traction`, for an easy one raise them.

## Limits worth knowing

- There is no tyre or brake temperature, tyre wear or damage yet.
- Rain that is only drawn takes no grip: set a `RoadWetness` as well. At 1 a tyre keeps 0.7 of its grip.
- The cars and the motorcycle brake less hard from low speeds, in low gears, than from high ones.
- The motorcycle falls when braked fully while it steers at speed: ease `brake`, or steer straight first.
- With anti-roll bars the car leans less, and slides out at full steer and full throttle at speed.
- A wheel needs ground: a vehicle with `y` far above it falls.

## `hot_hatch`

- Top speed: 250 km/h.
- From rest to 100 km/h: 5.9 s.
- Stops from 36 km/h in 4.6 m.
- Stops from 72 km/h in 18.5 m.
- Stops from 108 km/h in 41.1 m.

| `steer` 1 at | Turning radius | Speed it holds | Lean or roll |
|---|---|---|---|
| 3 m/s | 5.3 m | 2.9 m/s | 0 deg |
| 10 m/s | 9.7 m | 9.2 m/s | 0 deg |
| 20 m/s | 38.3 m | 18.6 m/s | 0 deg |

## `sport_coupe`

- Top speed: 246 km/h.
- From rest to 100 km/h: 6.6 s.
- Stops from 36 km/h in 4.8 m.
- Stops from 72 km/h in 19.6 m.
- Stops from 108 km/h in 43.6 m.

| `steer` 1 at | Turning radius | Speed it holds | Lean or roll |
|---|---|---|---|
| 3 m/s | 5.1 m | 2.8 m/s | 0 deg |
| 10 m/s | slides out | 5.5 m/s | 0 deg |
| 20 m/s | slides out | 5.4 m/s | 0 deg |

## `electric_sedan`

- Top speed: 266 km/h.
- From rest to 100 km/h: 3.1 s.
- Stops from 36 km/h in 4.7 m.
- Stops from 72 km/h in 18.7 m.
- Stops from 108 km/h in 41.4 m.

| `steer` 1 at | Turning radius | Speed it holds | Lean or roll |
|---|---|---|---|
| 3 m/s | 5.7 m | 2.9 m/s | 0 deg |
| 10 m/s | 9.7 m | 9.5 m/s | 0 deg |
| 20 m/s | 38.3 m | 19.4 m/s | 0 deg |

## `car`

- Top speed: 184 km/h.
- From rest to 100 km/h: 10.3 s.
- Stops from 36 km/h in 8.1 m.
- Stops from 72 km/h in 26.4 m.
- Stops from 108 km/h in 55.7 m.

| `steer` 1 at | Turning radius | Speed it holds | Lean or roll |
|---|---|---|---|
| 3 m/s | 5.7 m | 2.8 m/s | 1 deg |
| 10 m/s | 9.4 m | 8.7 m/s | 7 deg |
| 20 m/s | 25.2 m | 14.4 m/s | 8 deg |

## `car_with_anti_roll_bars`

- Top speed: 184 km/h.
- From rest to 100 km/h: 10.3 s.
- Stops from 36 km/h in 8.1 m.
- Stops from 72 km/h in 26.4 m.
- Stops from 108 km/h in 55.7 m.

| `steer` 1 at | Turning radius | Speed it holds | Lean or roll |
|---|---|---|---|
| 3 m/s | 5.7 m | 2.8 m/s | 1 deg |
| 10 m/s | 8.4 m | 8.7 m/s | 1 deg |
| 20 m/s | slides out | 8.7 m/s | 1 deg |

## `motorcycle`

- Top speed: 263 km/h.
- From rest to 100 km/h: 7.5 s.
- Stops from 36 km/h in 10.8 m.
- Stops from 72 km/h in 40.1 m.
- Stops from 108 km/h in 68.8 m.

| `steer` 1 at | Turning radius | Speed it holds | Lean or roll |
|---|---|---|---|
| 3 m/s | 2.8 m | 3.6 m/s | 18 deg |
| 10 m/s | 5.1 m | 9.2 m/s | 40 deg |
| 20 m/s | 22.9 m | 18.4 m/s | 41 deg |

## `tank`

- Top speed: 76 km/h.
- Stops from 18 km/h in 0.8 m.
- Stops from 36 km/h in 3.0 m.
- Turning on the spot (`1`, `-1`): 177 deg/s, radius 0.0 m.
- Turning gently (`1`, `0.5`): 85 deg/s, radius 5.1 m.
- Standing, it turns only with opposite values of 0.6 or more: smaller ones do nothing.
- Standing, one track alone does not move it: use opposite values.
