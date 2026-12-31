# Looks: recipes for mood, light and framing

What we took from thirteen recent games, turned into recipes we can reuse. We studied
published screenshots and articles in December 2026, not moving gameplay, so anything about
motion, timing or camera feel comes from the articles and is the weaker part. We copy no
art, character, level or name. A recipe says how light, colour, camera and space work
together.

## Using them

Give a scene a mood by name, then change any value of it with `set`:

```json
{"op": "call", "name": "look", "args": {"recipe": "neon_rain"}}
```

The names are `torch_woods`, `grey_town`, `neon_rain`, `candle_house`, `raw_concrete`,
`golden_coast`, `ink_rain`, `painted_dream` and `smoke_front`, one for each recipe below, in
order. A recipe writes:

- the sky (`Daylight`), the grade that holds everywhere and the `Lens`, each as a whole, so that
  nothing of an earlier look stays. How long a day takes is kept. A `Grade` with a `reach` is
  left alone; if several grades hold everywhere, one is written and the others are taken away;
- the distance, height, pitch, shoulder, angle and widening with speed of every `FollowCamera`;
- the colour of each lamp named `key`, `fill` or `accent`, and of its own glow. Name your lamps
  so, and leave the others as they are.

It places no lamps, rain drops, smoke or props: those are the scene's, and the drops and smoke
wait for particles (M9-06). The values are in `crates/valk/src/looks.json`. They were set by eye
on one test scene, `tests/images/looks.valk`; they are starting points.

## What nearly all of them share

| Seen in the pictures | Why it works | Task |
|---|---|---|
| Lamps and sun show in hazy air | Depth, and the eye goes to the light | M6-16 |
| Wet ground mirrors the lamps | Twice the light and colour in the frame | M6-18 |
| Two colours against each other (warm lamp, cool shade) | Figures stand out | M6-19 |
| A light behind or beside the subject | A readable silhouette in the dark | M6-15 |
| Rain, snow, sparks, smoke | Scale and movement | M9-06 |
| Camera low, behind and to one side | The player is in the scene | M6-22 |
| One accent colour against a quiet palette | Says where to look | M6-19, M6-21 |

## The recipes

### 1. Torch in the woods

From Alan Wake 2.

- **Light:** almost black. One cone lamp carried by the player, one cold lamp far off as
  the goal. No fill light.
- **Air and ground:** medium fog that shows both beams, rain, standing water.
- **Colour:** olive and black. For danger, the whole place turns deep red.
- **Camera:** behind and to the side, wide, the figure small against tall trunks.
- **Space:** one lit landmark to walk to, and dark frames (branches) near the camera.

### 2. Grey town

From Silent Hill 2.

- **Light outside:** flat overcast, no hard shadows.
- **Light inside:** one ceiling panel every corridor length, the rest near black.
- **Air:** thick even fog that ends the view at 30 to 50 m.
- **Colour:** low saturation, grey-green with rust.
- **Camera:** over the shoulder, close, narrow view indoors.
- **Space:** wide empty streets against tight corridors. A threat stands in the one lit spot.

### 3. Neon rain

From Cyberpunk 2077: Phantom Liberty and the city scenes of Forza Horizon 6.

- **Light:** night, many small glowing signs, orange practical lamps at doors.
- **Air and ground:** light haze, wet road with puddles.
- **Colour:** magenta and cyan signs, amber work light, teal shadows. Strong bloom.
- **Camera:** low. For driving, chase with a view that widens with speed and blur at the edges.
- **Space:** tall narrow streets, signs stacked up the walls, a huge shape above.

### 4. Candle house

From Resident Evil Requiem.

- **Light:** very low. One warm soft lamp on the face, emergency red or police blue outside.
- **Air and ground:** dust indoors, rain and mist outdoors.
- **Colour:** warm brown on black inside, violet and red outside.
- **Lens:** shallow depth of field on faces, fine grain.
- **Camera:** close, steady.
- **Space:** ornate rooms with many small things that catch one light each.

### 5. Raw concrete

From Control Resonant.

- **Light:** hard white light from behind, haze.
- **Colour:** greys, with red used for one thing only: the thing that is wrong.
- **Effects:** debris hanging or flying, bending space, glowing tears.
- **Camera:** low behind a leaping figure, pulled back to show the scale.
- **Space:** repeated blocks, impossible floating masses, a city folded on itself.

### 6. Golden coast

From Grand Theft Auto VI, and the open country of Final Fantasy VII Rebirth.

- **Light:** low sun, long shadows, bright bounce. At dusk a violet sky over thousands of
  warm windows.
- **Air:** humid haze that fades the far distance.
- **Colour:** saturated, warm light against teal shade.
- **Camera:** eye height, or high over the city.
- **Space:** dense small clutter close up (signs, cables, cars, people), one unmistakable
  landmark on the horizon.

### 7. Ink and rain

From Phantom Blade Zero and Onimusha: Way of the Sword.

- **Light:** overcast, soft, a few warm paper lanterns.
- **Air:** rain mist in layers, splashes.
- **Colour:** nearly grey. Red and gold only for blood, sparks and spirits.
- **Effects:** sparks in the direction of the blow, glowing trails, falling paper and leaves.
- **Camera:** side or low, both fighters in frame, a short kick on each clash.
- **Space:** an open court or yard with roofs and walls as a backdrop.

### 8. Painted dream

From Clair Obscur: Expedition 33.

- **Light:** large soft sky, glowing distance, little hard shadow.
- **Air:** strong depth haze, petals and motes drifting.
- **Colour:** one hue per region (deep blue, then pale gold, then rose).
- **Camera:** low behind the group in the field, cinematic angles in a fight.
- **Space:** flowers or grass in front, figures in the middle, a giant broken shape far off.

### 9. Smoke front

From Battlefield 6 and Call of Duty: Black Ops 6.

- **Light:** hard sun or golden hour, fire and flares as second sources.
- **Air:** tall smoke columns, dust, snow in a winter variant.
- **Colour:** warm dust against blue sky, red flares.
- **Effects:** tracers, explosions, shell bursts high up.
- **Camera:** shoulder height, shake and tilt on dives and blasts.
- **Space:** three lanes with side routes, each part of a map with its own colour or
  landmark so players can call it out. Rubble is cover.

## Rules an agent follows when it builds a scene

1. Pick the recipe first, then place lamps. Every lamp has a source you can see.
2. Give the player one bright goal and keep the rest quieter.
3. Put something dark or detailed close to the camera for depth.
4. Keep one accent colour and spend it on what matters.
5. Check readability: the player and the threat must stand out from what is behind them.
6. Mix narrow and wide spaces; a corridor feels tighter after a square.

## Sources

Screenshots: the games' Steam store pages, alanwake.com and rockstargames.com. They were
studied only and are not stored in the repository.

Articles:

- [Remedy: how Northlight makes Alan Wake 2 shine](https://remedygames.com/article/how-northlight-makes-alan-wake-2-shine)
- [GamingBolt: Silent Hill 2 graphics analysis](https://gamingbolt.com/silent-hill-2-remake-graphics-analysis-pushing-unreal-engine-5-to-its-limits)
- [PlayStation Blog: art design of Control Resonant](https://blog.playstation.com/2026/09/29/how-control-resonants-art-design-and-tech-shaped-its-bosses-paranaturally-twisted-manhattan-and-more/)
- [NVIDIA: path tracing in Resident Evil Requiem and Pragmata](https://developer.nvidia.com/blog/qa-how-capcom-brought-path-tracing-to-re-engine-across-pragmata-and-resident-evil-requiem/)
- [Forza: ray tracing in Forza Horizon 6](https://forza.net/news/forza-horizon-6-pc-experience)
- [PlayStation Blog: Phantom Blade Zero](https://blog.playstation.com/2023/05/24/phantom-blade-zero-a-new-beginning-in-a-long-journey/)
- [EA: destruction in Battlefield 6](https://www.ea.com/en/news/how-battlefield-6-redefined-destruction)
