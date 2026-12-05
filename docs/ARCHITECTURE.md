# Offramp — how it is built

Offramp is an endless runner on Stick Shift Engine. It depends only on the engine's public crates
(pinned in [`Cargo.toml`](../Cargo.toml)): it implements one trait, receives one context type, and
reaches every engine service through that context. Nothing in it reaches past the public API.

This document walks through how it is built, with a pointer into the real code for each claim.
To **start your own** game rather than read this one, see
[GETTING_STARTED.md](https://github.com/parsabee/StickShiftEngine/blob/v0.2.2/docs/GETTING_STARTED.md). For the constraints behind these seams see
[ARCHITECTURE.md](https://github.com/parsabee/StickShiftEngine/blob/v0.2.2/docs/ARCHITECTURE.md); for the diagrams see [DESIGN.md](https://github.com/parsabee/StickShiftEngine/blob/v0.2.2/docs/DESIGN.md).

> Scope: the demo as built on the engine's `main` branch: v0.2.2 and its GPU particles, the first
> of v0.3 (links into the engine point at v0.2.2 where nothing has changed since). Everything
> described here exists in the code today. Where the demo deliberately *doesn't* use an engine
> facility (`EngineCtx::alpha`, a non-default streaming axis), that is called out rather than
> glossed over.

---

## 1. The `Game` / `EngineCtx` boundary

The engine owns the loop. A game is any type implementing
[`stickshift_core::Game`](https://github.com/parsabee/StickShiftEngine/blob/v0.2.2/crates/stickshift-core/src/game.rs#L96) — three hooks, no more:

| Hook | Called | The demo's implementation |
|---|---|---|
| `init(&mut EngineCtx)` | exactly once, before the first `update` | [game.rs:2191](../src/game.rs#L2191) |
| `update(&mut EngineCtx, dt)` | 0..N times per frame, `dt` always `FIXED_DT` | [game.rs:2333](../src/game.rs#L2333) |
| `render(&mut EngineCtx)` | exactly once per frame, after that frame's updates | [game.rs:2471](../src/game.rs#L2471) → [render.rs:55](../src/render.rs#L55) |

[`EngineCtx`](https://github.com/parsabee/StickShiftEngine/blob/v0.2.2/crates/stickshift-core/src/context.rs#L89) is the only channel into the engine. It
is built fresh by the driver for each hook call and dropped immediately after, so a game cannot
stash it across frames. Its whole surface is: the [`Scene`](https://github.com/parsabee/StickShiftEngine/blob/v0.2.2/crates/stickshift-scene/src/lib.rs#L167)
(`scene`/`scene_mut`), the ECS world (`world`/`world_mut`, delegating to the scene), the render
seam (`renderer`), the [`Camera`](https://github.com/parsabee/StickShiftEngine/blob/v0.2.2/crates/stickshift-camera/src/camera.rs) (`camera`/`camera_mut`),
the read-only `InputState` (`input`), the [`Audio`](https://github.com/parsabee/StickShiftEngine/blob/v0.2.2/crates/stickshift-audio/src/mixer.rs) layer
(`audio`), a `PerfSnapshot` (`perf`), and the fixed-timestep interpolation factor (`alpha`). There
is no accessor for a window, a platform handle, a Metal device, or game state — by design.

**What the engine owns.** The event loop and the clock; the `Scene` (ECS `World` + streaming
bookkeeping); the `Camera`; input collection; the render backend; the frame cadence.
The demo's own struct holds none of these — see the field list on
[`CarRunner`](../src/game.rs#L77): it holds the car's state, how far along the road it is and
the road itself, score, best, PRNG,
game state, and the resource *handles* it created in `init`. That is all.

**What the game owns.** Its rules and its vocabulary. Lanes, obstacles, score, the state machine,
the car's handling, the traffic's driving, the collision test, the difficulty ramp, and the game-side ECS components
([components.rs](../src/components.rs)) all live in the game crate. See
[§7](#7-the-boundary-and-what-enforces-it) for why they cannot live anywhere else.

**Backend injection.** `stickshift-core` must not depend on `metal`, so it does not construct the
renderer. The *game binary* does: `main.rs` calls
[`run_with_backend`](https://github.com/parsabee/StickShiftEngine/blob/v0.2.2/crates/stickshift-core/src/app.rs#L158) with a factory closure that builds a
`stickshift_render::MetalRenderer` and boxes it as `dyn Renderer`
([main.rs:200](../src/main.rs#L200)). `metal` therefore reaches the process
through `stickshift-render` and the game binary only, never through `stickshift-core` (ARCHITECTURE §2).
The `stickshift-render` dependency is even `cfg`-gated to macOS in
[Cargo.toml](../Cargo.toml#L36).

---

## 2. The fixed-timestep loop

`FIXED_DT` is `1.0 / 60.0` and lives in exactly one place:
[timestep.rs:50](https://github.com/parsabee/StickShiftEngine/blob/v0.2.2/crates/stickshift-core/src/timestep.rs#L50). `Game::update` is *always* called
with that constant — never a measured wall-clock delta.

Each display frame, the driver banks the real elapsed time in the
[`Accumulator`](https://github.com/parsabee/StickShiftEngine/blob/v0.2.2/crates/stickshift-core/src/timestep.rs#L77), which returns the whole number of
fixed steps to run and keeps the sub-step remainder. Both drivers then run the same
[`drive_frame`](https://github.com/parsabee/StickShiftEngine/blob/v0.2.2/crates/stickshift-core/src/driver.rs#L226): `update × k`, then `render` once.
`k` may be 0 (a display faster than the sim rate) or several (a slow frame catching up), capped
at [`MAX_STEPS_PER_FRAME = 5`](https://github.com/parsabee/StickShiftEngine/blob/v0.2.2/crates/stickshift-core/src/timestep.rs#L68) so a stall slows the
simulation instead of wedging the loop.

**Why `update` and `render` are separate hooks.** Because they run at different rates. `update`
is the only place game state advances, so the amount of simulation per second of game time is
independent of how fast the display is. `render` is the only place draws are recorded, so it can
run once per *displayed* frame regardless of how many steps preceded it. The demo respects the
split strictly: `update` moves the car, streams, and resolves collisions and records nothing;
[render.rs](../src/render.rs) reads state and records draws and mutates
nothing. (`EngineCtx::alpha`, the interpolation factor for lerping between fixed states inside
`render`, exists and is wired through; the demo does not use it — at 60 Hz fixed and a 60 Hz
display there is nothing visible to gain, and ignoring it keeps the render pass a pure read.)

**Two clocks, one loop.** The headless driver
([headless.rs](https://github.com/parsabee/StickShiftEngine/blob/v0.2.2/crates/stickshift-core/src/headless.rs)) advances a **synthetic** clock by exactly
one `FIXED_DT` per frame, so every frame runs exactly one `update` and one `render` — it never
reads wall time. The windowed entry reads a real monotonic clock. Only the clock source differs;
the accumulator and `drive_frame` are shared.

**Why runs are deterministic.** Under the headless driver, nothing that affects simulation is
allowed to vary: the timestep is constant, the clock is synthetic, streaming decisions are a pure
function of the focus position and the `StreamingConfig`
([stickshift-scene](https://github.com/parsabee/StickShiftEngine/blob/v0.2.2/crates/stickshift-scene/src/lib.rs#L37)), every random choice the demo makes
comes from a seeded PRNG ([§6](#6-determinism-and-testing)), and the time of day advances by the
same fixed `dt` ([§5](#the-time-of-day-a-demo-decision)). Same seed and same inputs ⇒ the
same frames, on any machine, with or without a GPU.

### Driving the car

Each `Playing` step, `update` reads the steering keys **held**, not pressed
([`steering`](../src/game.rs#L769): `Left` is `-1`, `Right` is `1`, both or neither `0`), and advances
the car one fixed step through [`CarState::step`](../src/vehicle.rs#L123). That is a kinematic
bicycle model in game code ([vehicle.rs](../src/vehicle.rs)): the car goes where its front wheels
point. Turned by `δ`, the wheels turn the car at `v · tan δ / L`, and its heading splits the speed
into progress down the road and drift across it. Three limits make it handle like a car:

- the wheels turn to full lock over `STEER_RAMP_SECONDS` (0.12 s), not at once;
- grip caps the lock ([`lock`](../src/vehicle.rs#L98)), so the sideways acceleration never passes
  `GRIP`. Full lock narrows as the car speeds up, and crossing a lane takes about half a second at
  any speed;
- with no key held, an assist steers the car back to pointing down the road over about
  `STRAIGHTEN_SECONDS`, through the same wheels and limits, the way a driver counter-steers. In a
  curve it also turns the car with the road as the road turns under it, so letting go lines the
  car up with the curve and carries it round.

The speed is the run's ramp, and `Up`, held, accelerates on top of it
([`accelerating`](../src/game.rs#L777)): `boost` builds from `0` to `1` over `BOOST_UP_SECONDS` and
drains over `BOOST_DOWN_SECONDS` once let go, and [`current_speed`](../src/game.rs#L714) is the
run's speed ([`run_speed`](../src/game.rs#L723)) times up to `BOOST_MAX`. Everything the car does
reads the boosted speed: how far it goes, how much it can steer, how hard it hits. Traffic cruises
at its share of the run's speed alone, passed to [`traffic::drive`](../src/traffic.rs#L485) as its
`pace`, so flooring it does not speed the traffic up. A bump knocks the boost out. The body rocks
with it ([`squat`](../src/game.rs#L798)): its nose `pitch` rides a damped spring (`SQUAT_HZ`,
`SQUAT_DAMPING`) pulled toward `SQUAT_DEG` of lift while the boost builds, `SQUAT_DIP_DEG` of dip
while it drains, and level otherwise, so pressing `Up` kicks the nose up past where it holds and it
settles level at full speed. The drawn car tips about the axle at the road it rocks on (the rear
one nose up, the front one nose down), so its wheels stay down ([`rocked`](../src/game.rs#L818)), and
a crash starts from the body as it was rocked. Otherwise the
car only chooses its direction. Its state is relative to
the road (offset across it, heading against the road's direction where the car is), and the step
takes the road's curvature `κ` there ([§3](#the-road)): driving `ds` along the road turns the road
under the car by `κ ds`, and a car on the inside of a curve covers more road per unit it drives
(`ds = v cos θ / (1 − κ · offset)`). On a straight both terms vanish and the step is the plain
model. The player is placed and turned through the road every step; nothing in the engine's
physics drives it. The guardrails hold the car's body at a rail's inner face, and for the player,
touching one is a hit: a bump early on, a crash at speed ([below](#crashes)).

A hit is when the car bodies touch, and how hard it is decides between a bump and a crash
([below](#crashes)): [`hits`](../src/game.rs#L847) builds each car's
[`Footprint`](../src/vehicle.rs#L203), a box the size of its model turned with its heading, in the
road's frame measured from the player, and [`overlaps`](../src/vehicle.rs#L241) tests the pair on
their four axes (the separating axis theorem). The road's frame bends with a curve, which moves a
car's corners by `κ ℓ² / 2` for a car of length `ℓ`: under a centimetre on the tightest curve.

### Traffic

Traffic drives on the same car model as the player ([traffic.rs](../src/traffic.rs)). Each traffic
car carries a [`Driver`](../src/traffic.rs#L110) component: its car's state, its speed, its cruising
speed as a share of the player's (40–80%, so it speeds up with the run but the player always gains
on it), the lane it is in or moving to, its place across a lane, whether it signals, its own
random sequence, and how far along the road it is. Every driver comes from its lot's hash,
independent of the lane PRNG.
Traffic works in the road's frame, measured from the player, so lanes, gaps and footprints mean
the same in a curve as on a straight; in a curve each car also turns its wheels by the angle that
holds the curve (`tan δ = κ L`), on top of steering for its lane.

Each `Playing` step, after the player has moved and the crash test has run (and each step a crash
plays out, [below](#crashes)), [`drive_traffic`](../src/game.rs#L875) hands every car to [`traffic::drive`](../src/traffic.rs#L485),
which drives them front to back, each against where the others stand by then:

- **Places in the lane.** Drivers do not all keep to the middle of their lane: each keeps a place
  of its own across it ([`lane_line`](../src/traffic.rs#L327)), from hugging its left edge to hugging
  its right, and keeps the same place in every lane it moves to. Toward a lane line a car comes no
  nearer than `TRAFFIC_LINE_ROOM`, which leaves two cars hugging the same line from either side out
  of each other's way; outward from an outer lane its room runs right up to the yellow edge line,
  which its body reaches but never crosses. A car out there still overlaps a player hugging the
  rail, whose body reaches in over the edge line. So nowhere across the road (hugging a rail, astride a
  lane line) is out of traffic's way. A car follows any car in its lane, whatever their places, so
  two never pass side by side inside one lane.
- **Speed** comes from the intelligent driver model ([`idm`](../src/traffic.rs#L370)): speed up toward
  the cruising speed on an open road, brake as the gap to the car ahead shrinks below a safe time
  headway, the harder the faster it is closing. No car behind the player is ever faster than it,
  so none catches it up, even as it brakes, while a car ahead keeps its own speed; a replay,
  which drops the player back to the base speed, slows traffic with it.
- **Lane changes.** A car stuck behind a slower one moves over when a lane beside it would let it
  go faster, and now and then a car changes lanes on a whim. Either way it moves only into a safe
  gap ([`safe`](../src/traffic.rs#L449)): it would not have to brake hard for the car ahead there,
  and the car behind there would not have to brake hard for it. It steers there through the vehicle
  model, turned up to about 14° toward the new lane (further when slow), so it visibly steers over
  rather than sliding: about a second to a lane, a little longer when slow. Three drivers in four signal first: blinker on, and
  the move a second later if the gap is still there.
- **Never into the player.** A car does not move over while the player is in or steering into the
  band it would sweep across on its way, and could come up on it during the move
  ([`player_leaves`](../src/traffic.rs#L425)): with cars keeping to places across their lanes, the
  player can drive beside one in its own lane, so the way over matters as much as where it ends.
  It goes back if the player closes in while it is still on its own side of the line, or a car in
  no lane of its own (a chasing cop, the rival) comes up behind it there so fast it would have to
  brake hard (`chaser_coming`). Underneath that is a hard rule: a car whose
  [`step`](../src/traffic.rs#L582) would touch the player or another car stays where it is. Because
  the crash test runs before traffic moves, every crash is the player driving into traffic. Over a
  20 000-frame drive the hard rule never fires; the gap rules keep everyone clear.

**Taking an exit.** A traffic car in an exit's lane as its ramp leaves the road, from the split
(where the ramp starts leaving and the lane's yellow lines part in a V) to its gore's nose, where
the crash cushion's barrels stand (`lanes::nearing_exit`, and `oncoming_nearing_exit` for the other
carriageway), is given a `hurry` for the step: how far it has left to the nose. It cruises at the
run's own speed and speeds up as hard as it takes to be at it by the nose, up to `RAMP_PACE_ACCEL`,
unless the car ahead says otherwise (the hurry only adds to a speeding up the intelligent driver
model allows), and follows only the car ahead in its own lane: not one in a lane it is still moving
over from, as a car that moved into the exit's lane late is all the way to the gore, the lane
bending off from under it. Before the split it keeps its own speed. Past the nose, as a `RampRider`, it
holds the run's speed for the first `RAMP_PACE_DISTANCE` (100 feet) of its ramp, then eases off
along it as before. So a car taking an exit never holds up a player following it off.

**Long vehicles.** About one traffic car in seven (`LONG_VEHICLE_CHANCE`, by a hash of the lot
of its own, so the lane sequence is unchanged) is a bus or a truck, one of
`LONG_VEHICLE_ASSETS`, the traffic's models from `FIRST_LONG_VEHICLE` on. Its driver
(`Driver::long_vehicle`) cruises at a share of the player's speed below any other car's
(`LONG_VEHICLE_SHARE`, 30–38%), in the middle of the rightmost lane it may join, which is its
`home`; and it never takes an exit (`Driver::exits` false). While its lane is exit-only (not
`joinable`) it moves into the lane beside it (`decide`), signalling as it would, and once that
lane is bending onto the ramp, or is about to (`Car::closing`: within `TRAFFIC_CLOSING_LOOK` of its
driving), at once, signalling or not, at any gap the traffic leaves if the player is not in the
way, so it is never in the lane as the ramp takes it; `take_exits` and
`oncoming_take_exits` pass over any driver that does not exit. The ambulance's driver does not exit
either. The other carriageway of a two-way road draws its long vehicles the same way, from its own
key, on its own right. They are built at their world size (`LONG_VEHICLE_WIDTH` wide, front
`+Z`) and drawn as they are (`as_built_fit`), so their footprints are their own lengths, and a
lot spawns one only with as much room bumper to bumper (`spawn_gap`) as two cars get.

### Cops

Every police car is a cop ([cops.rs](../src/cops.rs) holds the rules, free of the world;
[game.rs](../src/game.rs) plays them out). None is ever picked for random traffic
(`rng::civilian_for_slot`); a cop comes on its own schedule instead. A countdown of driving time
(`cop_due`, a gap of `--cop-every` seconds give or take half, drawn from the seed) runs down,
and once it has, and fewer than `--cops` are on the road, the next traffic car to spawn at the
streaming edge is a police car with the `Cop` component, cruising at a steady 45% of the run's
speed so the player comes up on it. It spawns in an edge lane, open there, and keeps to it: its
driver's `home` lane, which it never leaves to pass or on a whim. While that lane is exit-only
(not `joinable`) it moves into the one beside it, and back once it may; `take_exits` never sends a
cop down a ramp.

**Sight.** Each step a cop that has not given up looks ahead of its nose, in a cone 25° either
side and 40 long, measured in the road's frame like everything traffic does, and no further
across than the lane beside its own (`cops::sees`). The player always passes cops, so once any
of its car is in front of one and in its sight, the chase is on: the cop gets the `Chasing`
component, and a `Pursuit` starts. In an edge lane of three a cop cannot see the far lane, so
the player can slip past there; once it is further ahead of the cop than it sees
(`cops::past_sight`), unseen, it is paid for it, once (`Cop::passed`).

**The chase.** The pursuit keeps two counts. The first cop's closing (0 to 1) rises only while
the player is off `Up` and the cop has an opening on its side (`cops::opening`: its place against
the player's rear quarter on the road, and no car on that line or within a car's width of it from
where the cop is to 25 ahead of the player, which the player reaches as it comes up), over 1.6 s;
otherwise it falls, all the way in 0.8 s. There is no deadline: the cop waits for its moment and
never forces it. The escape count rises a second a second with `Up`, to 10, and falls twice as
fast without it. A full escape count ends the chase (as does taking an exit, before the traffic is
handed over to the road left behind); full closing, with the first cop in place, ends the run.

While it chases, the game drives a cop, not its `Driver`: `drive_traffic` skips it, and hands it
to `traffic::drive` as an obstacle, so the traffic keeps clear of it as of a wreck. Each chasing
cop holds a place in a formation around the player (`cops::formation`): the first right behind,
the rest in line behind it. As it closes the first moves out to a side with an opening
(`cops::pit_side`, chosen while it is still behind) and comes up level with the player's rear
quarter, so that fully closed its nose overlaps the player's car there; backing off, it goes back
the way it came, keeping to that line. Its place across the road is measured from the
player's **wake**, where the player drove at the cop's own place along the road: at chase
speeds that is a fraction of a second earlier, so the traffic has barely moved and the cop
threads it where the player did. Where a car is in its way anyway, `cops::plan` takes whichever
way gets it furthest: its place on the other side, right behind the player, or a lane over. It
never touches the player before it comes up to catch it. It eases there along the road and
across it with a critically damped follow that matches its place's speed (`cops::Follow`), so
it neither overshoots nor trails a moving place, held to about a g of acceleration and a lane
change's sideways speed: as hard as a car can. Where it can be seen, that is all it has, so a
car it cannot get round it hits (`cops::hits`), and crashes. Further back than the chase camera
shows the road it is out of view: well back it drives straight for its place, which means it is
always back in time, and nearer it plans its way round the traffic and is kept out of any car
(`cops::held_back`), so it never comes into view inside one.

**Making a cop crash.** A cop that hits a car is out of the chase for good (`lost`). The two cars
play out a crash of their own while the run goes on, a `Wreck` like the player's, in
`side_wrecks`, stepped each frame and putting its cars where it has them until they come to
rest. It is as hard as the player's crash would be: its magnitude is the cop's speed weighted by
how squarely it hit (`crash::magnitude`), the excess its punch, taken by the cop's first impact
(`Wreck::struck_by`, where the player's crash has the player's car take it), and the tier picks
the sound and the steam, black smoke or flames under the cop's bonnet, from a few spare sets made
in `init` (`cop_fx`), which follow the wreck and go out once it leaves the road. Every wrecked car is in the traffic's way (`wrecked_bodies`).
The cop and the car it hit are `Harmless`: the player's crash test and near misses leave them
out, so its car drives through them, and their wreck plays on by itself through the player's own
crash, never joining it. Threading a near miss with a
cop on its tail (in view, within a lane of the player's line, short of the gap) squeezes the cop
(`Chasing::squeezed`): it cannot fit through after the player, so it steers into the nearer car
of the two, whatever way it had begun to take, and crashes. Each crash pays a bonus.

**The PIT.** Fully closed, with the first cop in place, the run ends in an ordinary
crash between the two cars (`crash`, with no punch), and the player's car is given a spin toward
the cop's side and a shove away from it, enough to turn it about half way round before the wreck's
spin dies away.

**Taking an exit** loses them too. A chasing cop on the player's tail into the exit's lane, past
the gore's split, does not turn off: handed over to the road left with the rest of the traffic
(a `Ghost`), it swerves for that road too late and hits the crash cushion at the gore head on. It
becomes a wreck on that road (`old_wrecks`, stepped against the road left): bounced off the
cushion as off a guardrail and punched as a square hit at its speed would be
(`Wrecked::crash_into`), with the sound and fire to match, for the crash bonus.

**Begun in a chase** (`--chase`, `CarRunner::with_chase`). As each run starts (the first, as the
player takes the car from the title's drive-in, and every replay), the game sends a cop after the player
(`send_a_cop_after_the_player`): a police car `COP_TRAIL_GAP` behind it in its line, at its speed,
whose next step's look ([`spot`](../src/game.rs#L4266)) sees it and starts the chase. The stream never
spawned it, so the scene doesn't free it: the game does, once it is out of the chase and
`DESPAWN_BEHIND` back (`retire_chase_cop`), or when the next run starts. Until then it is one of
the cops `--cops` counts. Once it gives up it keeps to the edge lane on the player's side.

**Giving up.** The chasing cops lose the `Chasing` component and are marked `lost`, so they never
chase again; each settles into the lane it is nearest and drives on as traffic, and the player
gets a bonus like a near miss's. A chasing cop's roof bar flashes (render reads `Pursuit::time`),
at night lighting the road around it, and the siren is a looped layer whose level rises as the
first cop closes. When a cop leaves the chase the rest are numbered afresh, nearest first, so the
next comes up.

### The rival

The rival ([rival.rs](../src/rival.rs) holds the rules, free of the world; [game.rs](../src/game.rs)
plays them out, with the cops' machinery) is the player's own car turned inside out. Its model is
the player's, loaded again with two cells of its colour atlas swapped before the texture is
uploaded (`assets::load_recoloured_model`, `RIVAL_SWAP_CELLS`): the bodywork's yellow and the
stripes' black. It shares the player's meshes and has a texture of its own, and it is a traffic
model like any other, at index `RIVAL_CAR` after `TRAFFIC_CAR_ASSETS`, never picked for random
traffic, so everything that handles a traffic car by its variant (collision, lamps, headlights,
wrecks) handles it. While the player drives the rival's own paint (`RIVAL_PAINT`), it is drawn
the other way about, as the player's car in its own paint (`CarRunner::rival_turned`,
`traffic_model`, which the renderer and the headlight beams draw traffic models through).

**Coming.** A countdown of its own (`rival_due`, `--rival-every` seconds give or take half) runs
down as the cops' does. Once it has, and no cop is about (on the road or chasing), the next
traffic car to spawn is the rival, with the `Rival` component, at `RIVAL_SHARE` of the run's
speed: faster than any traffic, slower than the player. Nor does a cop come while it is about.
Until it chases, it drives as traffic does, and may even take an exit.

**The chase.** Once the player's car is wholly past it (`spot_rival`), it gets the cops'
`Chasing` component, so the traffic keeps clear of it and leaves its driving to the game, and a
`Rage` starts. `drive_rival` runs each step after the cops: the rage's next move
(`Rage::step`, from what the rival sees: how far behind it is, whether it has an opening, whether
it is lined up), then its place for that move, eased into along the road and across it as a
chasing cop's is (`cops::Follow`), but quicker (`RIVAL_RESPONSE`, `RIVAL_ACCEL`,
`RIVAL_CLOSING_SPEED`, `RIVAL_SIDE_SPEED`):

Its lines are kept between the road's rails where it is and `RIVAL_RAILS_LOOK` seconds on,
the nearer of each (`rails_ahead_of`), so it is out of a lane that ends (an exit's, at its gore)
before it ends, and never runs on past the gore beside the ramp.

- **Tail:** in the player's wake, or a lane or two either way of it round the traffic
  (`rival::clear_line`). After `RIVAL_WAIT_SECONDS`, with the player keeping to its line
  (`RIVAL_STEADY`), it takes the first side with an opening (`rival::opening`): its passing line,
  a lane over from the player, clear of the traffic for the whole pass (each car swept back by how
  far the player gains on it over `RIVAL_PASS_SECONDS`), and the player's own line clear where it
  cuts in for a moment (`RIVAL_CUT_IN_SECONDS`): a car further ahead in it the player has to get
  round anyway, and the rival, in front by then, follows it round.
- **Pass:** to `cut_ahead` in front of the player on its passing line. A car about to come into
  its way before it is level with the player sends it back to the tail, to try again after
  `RIVAL_RETRY_SECONDS`; once level, it carries on.
- **Ahead:** in the player's line, or the nearest line it would not come up on a car in for
  `RIVAL_LOOK_SECONDS` (`rival::clear_line`), at `cut_ahead`: the cars' half lengths and
  `RIVAL_HEADWAY` seconds of the speed between them, so the brake check is as fair at any speed.
  Lined up there (in the line, and at the place) for `RIVAL_SETTLE_SECONDS`
  (`RIVAL_AGAIN_SECONDS` after a brake check), it brakes; and if the player gets past it, it goes
  back on the tail.
- **Brake:** off its `Follow` along the road: its own speed (`rival::brake_speed`) down to
  `RIVAL_BRAKE_TO` of what it was over `RIVAL_BRAKE_DOWN`, held `RIVAL_BRAKE_HOLD`, back over
  `RIVAL_BRAKE_UP`, in the line it braked in. Its brake lights are held on (`Driver::hold_brakes`)
  and its horn sounds once. The figures are chosen so that a player who does nothing drives into
  it, and one who taps the brakes (most of the `BRAKE_LIMIT` they allow) within about 0.6 s, or
  moves over, does not (`rival`'s tests run the two speeds against each other at 14, 25 and 45).

**Keeping off the traffic.** Unlike a cop, it never drives into a car it can see. Each step,
before it moves, `rival::keep` reads the traffic around it, and the player's car but as it brakes
(`Keep`): along the road, for each car in its line (or coming into it within
`RIVAL_ACROSS_LOOK`, either moving over), the slowest it may drop back from the player and still
stop short of it braking at `RIVAL_TRAFFIC_BRAKE` (a step at a time); across it, how far it may
go before it touches a car beside it (`side`), and how far it may set out for, short of the line
of any car it could not stop for there (`reach`, which `clear_line` keeps to, so it never stops
half way between lanes, and which every line it heads for is held to, `Keep::reaching`, its
passing line too). Setting out to come past, it counts a car moving over into its passing lane
within `RIVAL_MERGE_LOOK` as in it. After its step, `Keep::along` holds it to that, its own speed changing
no faster than `RIVAL_HARDEST_BRAKE` (allowing for the player's speeding up or slowing down,
which it is reckoned against), and lights its brake lights while it brakes harder than it meant
to; `Keep::across` stops it at a car beside it. So it brakes for a slow car in its way, and only
a car cutting in nearer than it can stop for is hit.

As a cop does it keeps off the player's car, from behind or in front, but not as it brakes, nor
while the car ahead of it holds it back (`Along::held`): then the player can drive into it. The
player's crash test (`touches`) leaves out chasing cars, but not the rival, so driving into it is
an ordinary crash. In view it hits a car it has not got round (`cops::hits`), and a near miss
with it on the tail squeezes it into one side of the gap, as a cop. Its crash is a cop's
(`crash_cop`): `Harmless`, played out on the road, as hard as the player's would be, and it ends
the rage, for `RIVAL_CRASH_POINTS`. Nothing else does: there is no lost count, and holding `Up`
does nothing to it. Taking an exit dooms it wherever it is: like a cop on the player's tail in
the exit's lane, it drives on as a `Ghost` into the crash cushion at the gore
(`crash_into_cushion`), for the same bonus. In front of the player, already past the gore, it
swerves for the exit too late and hits the barrier on that side where it is (`Ghost::beside`): its
crash plays out on the road left from there, between its rails. A replay takes it off the road; `--road-rage` sends a
new one after the player as each run starts, as `--chase` does a cop (`send_after_the_player`).

### Crashes

**How hard a hit is.** Every step the player's car touches a car or a guardrail is a hit, and its
[`magnitude`](../src/crash.rs#L142) is the run's speed weighted by what was hit and how squarely: a
car's [`touch`](../src/crash.rs#L171) is `1` nose to tail with the bodies overlapping all the way
across, less for a corner's worth of bumper, and `0` side to side, and it counts the speed from
`CRASH_GLANCE_SHARE` (glancing) up to all of it (square); a guardrail counts `CRASH_RAIL_SHARE`.
At `CRASH_MAGNITUDE` or over the hit is a crash. With the run starting at speed 14 and the
threshold at 12, a square hit crashes from the start, a glancing one from speed 20 (about 19
seconds in), a rail from about 34 (47 seconds), and at the top speed of 45 everything does.

**A bump** is a softer hit, and the run goes on ([`bump`](../src/game.rs#L1807)). The two cars come
apart, half each across the road and the car ahead on along it, with room for the corners their
turns swing out; each is turned away from the other by up to `CRASH_BUMP_TURN_DEG` (all of it for a
side-to-side hit); and the car ahead is shoved on by its share of the closing speed. A traffic car
is only moved into room it has: one the bump would push into another stays put, and the player's
car takes the whole push. Off a rail, the car turns back off it. A bump costs the run
`CRASH_BUMP_SLOWDOWN` seconds of its speed-up (never below its starting speed) and plays a bump's
thud, at most once every `CRASH_BUMP_COOLDOWN`, so grinding along a rail costs speed twice a
second rather than every step. Every bump throws sparks from where the cars touch (`Touch::point`),
or from the car's side against the rail ([below](#sparks)).

**A crash plays out** ([crash.rs](../src/crash.rs)). The cars drive on the game's own model, which
knows nothing of mass, so at the impact [`crash`](../src/game.rs#L1171) hands the player's car and
the cars it touched over to a small rigid-body simulation, the `Wreck`: each car becomes a box with
mass, moments of inertia, a velocity, a spin, a height and a tilt, carrying on exactly as it was
moving at the start of that step, before it moved into the other (so the crash never begins with
the boxes inside each other). The game enters `Crashing`.

- **Impacts** push two boxes apart along the contact normal, by the separating axis theorem's
  least-overlap axis at the corner that went in. The impulse comes from how fast the two were
  closing at that point, with `CRASH_RESTITUTION` bounced back, shared by their masses and their
  levers about each centre: momentum is kept, a car hit square on is shoved, and one hit off its
  centre spins. Sliding contacts rub with `CRASH_CONTACT_FRICTION`.
- **The punch.** The harder the crash, the harder its first impact: a crash's punch is how far its
  magnitude went over `CRASH_MAGNITUDE`, and the first impact involving the player's car adds
  `CRASH_PUNCH` of shove along the contact and `CRASH_LIFT` of lift for each unit of it, at the point
  of contact. So a crash at speed throws the cars apart faster than they met and up off the road,
  and since a lift anywhere but under a car's centre tips it, a car hit in the back goes end over
  end and one hit in the side rolls (up to `CRASH_TUMBLE_MAX`). A crash only just hard enough to be
  one stays on the ground.
- **In the air** a car falls under `CRASH_GRAVITY`, tumbling as it was thrown; its lowest corner
  stands on the road, so a car rolling over an edge rises and falls as a box does, and it bounces
  with `CRASH_GROUND_BOUNCE` as it lands. On the road its tumbling dies away (`CRASH_TUMBLE_DECEL`),
  and once slow it falls flat onto its wheels, a side or its roof, whichever it is nearest
  (`CRASH_SETTLE_SECONDS`), never its nose or tail. Cars in the air pass over cars they are clear
  above. Its transform tips about the body's middle, half the model's height
  (`Model::half_height`) above its underside.
- **The guardrails** are walls along the road's edges, following its curves: each corner is located
  on the road ([`Road::locate`](../src/road.rs#L401)), and one past a rail's face is pushed back
  square to the rail there.
- **Tyres** let a car on its wheels roll along its length far more easily than slide across it
  (`CRASH_ROLL_DECEL`, the driver on the brakes, against `CRASH_SLIDE_DECEL`), so a car knocked
  sideways skids to a stop and one spun round slides on the way it now points. On its side or roof
  it scrapes to a stop at `CRASH_SLIDE_DECEL` every way; in the air nothing slows it.
- **Stepping**: `CRASH_SUBSTEPS` substeps per fixed step, so at top speed a car moves a fraction of a
  body width between contact tests. Plain arithmetic on the fixed timestep, so a crash is as
  deterministic as the rest of the game.
- **Sparks** are reported, not drawn: the wreck lists a `Spark` (where, how high, how fast what
  threw it was moving, how many) for every impact, `SPARKS_PER_SPEED` per unit of the speed the cars
  met at (with the punch on the first), and for every car scraping along a guardrail or along the
  road on its side or roof, `SPARKS_PER_SCRAPE` a second per unit of its speed, a fraction carried
  from substep to substep. A car on its wheels throws none. The game drains the list each step
  ([below](#sparks)).

While it plays, every car in the wreck is put back on the road for the rest of the game to read
(the player's `s`, offset and heading; every car's transform, thrown up and tipped over), a traffic
car the wreck reaches joins it, and the rest of the traffic drives on with the wreck among its obstacles, braking for it
like any car stopped ahead. The chase camera stops following: it drifts on with the speed it had,
slowing over `CRASH_CAMERA_HALF_LIFE`, and keeps looking at the car, up in the air too. The world
is streamed from the wreck, so as the two come apart, what the camera still sees is kept: each step
`lag_of_camera` works out how much further back than usual (`CarRunner::camera_lag`) the stream's
`despawn_behind`, the terrain and the road are kept. Left behind as the wreck slides on, the usual
margin is kept behind the camera rather than the car; carried past a wreck that stopped dead, and
turned to look back at it, everything as far back as its view reaches (the stream's reach, into the
fog). A new run, or a revive, puts the usual margins back. The road itself is always kept past
whatever the stream keeps (`prepare_road`): the stream measures "behind" along its axis, and where
the road heads as far off it as it ever does (`CURVE_HEADING_LIMIT_DEG`), a thing that far behind
along the axis is twice as far along the road, and a traffic car kept there still asks where the
road is. A beat
(`CRASH_HOLD_SECONDS`) after every car has come to rest, or at `CRASH_SECONDS` at the most, the run
is over and the game-over screen comes up; `Space` skips there sooner. The score stands where it was
at the impact.

Driving traffic stays in view far longer than standing traffic did, so fewer cars spawn: a traffic
lot draws its lane from the PRNG as before, then spawns a car only by chance
(`TRAFFIC_SPAWN_CHANCE`) and only where its lane has room. That keeps about as many cars alive as
before, around 17. The road primed in `init` gets a car at every traffic lot instead, about the
density it settles to, so a session starts busy. Each car's transform is put back into the world
through the road every step, turned with the road and its own heading against it, and its physics
body follows. The cars carry no `DynamicTag`: with one, the engine's physics step would copy each
body's pose back over the transform, and a body only ever moves by translation, so every car would
face down the world's `-Z` whatever the road was doing.

---


**Spare lives.** Every crash ends through `CarRunner::crash_over`: the crash played out, the
camera's run into the car played out, or either skipped with the start key. With a spare life
(`CarRunner::lives`, `--extra-life` for every run) it is `revive` instead of the game-over screen:
the life is spent, the player's car leaves its `Wreck` (the traffic in it plays on as a side wreck,
`side_wrecks`), and the car is back in the open lane nearest where it came to rest, straight, at the
run's speed, with its score, distance and run clock its own still, the camera straight back behind
it and any chase over. For `REVIVE_SECONDS` (`CarRunner::revived`) the traffic passes through it:
`touches` is empty, so there is no crash, bump or near miss, and no PIT; the guardrails still hold
it. Meanwhile the render pass draws it only on alternate `REVIVE_FLICKER`s
(`CarRunner::player_shown`).

**Ambulances.** Every `AMBULANCE_EVERY` seconds of driving (`CarRunner::ambulance_due`, counted
across runs and regardless of cops, the rival or a chase) the next traffic car to spawn is an
ambulance (`Ambulance`, drawn as `AMBULANCE_CAR`), unless a cop or the rival takes that car, in
which case the next one. It drives as traffic does, except that it never takes an exit
(`Driver::exits`), as the long vehicles do not. The near-miss pass that makes a car honk
(`NEAR_MISS_GAP`) makes it hand over its spare life instead (`pick_up_life`), once
(`Ambulance::given`), and only if the player holds none: the player carries one at most. The round
blue cross sign rises over the car, as a bonus does (`Bonus::life`).
### Scoring

The score is its own count (`points`), no longer the distance driven
([`score`](../src/game.rs#L758)). Each `Playing` step adds the run's speed (`run_speed`: the ramp,
less bumps, not the boost) times the step, times `SCORE_BOOST` (2) while `Up` is held. So it climbs
as the run speeds up, and the ×2 is exactly ×2: the boost's own extra speed does not count a second
time. `doubled` says whether it is counting double, which the HUD shows as a white regulatory sign
under the score plate on the right, its "×" a shape in the sign kit (`times_points`), since the font
atlas is ASCII. Every bonus is paid through `CarRunner::pay` with a `BonusKind` (`Needle` for a near
miss, `Evaded` for slipping past a cop or losing a chase, `CopCrash`, `RivalCrash`; `Life` for a
spare life, which pays nothing), and its sign over the car pictures the kind: a sign kit
`Picture` (a needle and thread, a car side on with its stripe, a beacon, a burst, a curved arrow),
each a signed-distance shape of its own, laid over one another in their colours.

**Near misses** ([`near_misses`](../src/game.rs#L2033)) pay for threading between two obstacles side
by side. Each clean step (no bump, no crash), the traffic cars beside the player's car (bodies
overlapping along the road) are sorted by side, and on each side the nearest obstacle counts: the
nearest car, or the guardrail if it is nearer. When both sides' gaps (body to body across the road)
are within `NEAR_MISS_GAP`, the pair pays `NEAR_MISS_POINTS` times how far the run has sped up
(`run_speed / SPEED`), times `SCORE_BOOST` while `Up` is held. A pair pays once: it is remembered
while either of its cars is still beside the player's car. The bonus shows over the car
([`Bonus`](../src/game.rs#L462)), placed through the camera's view-projection, which the render pass
hands the HUD, rising by `HUD_BONUS_RISE` and fading over `HUD_BONUS_SECONDS`.

### Sparks

Sparks are the engine's GPU particles (its `ParticleSystem`, part of the render seam since engine
v0.3): the demo never touches a particle. `init` creates one emitter (`spark_params`): additive,
hot yellow cooling to a fading orange, drawn as streaks along their motion (`SPARK_STRETCH`), thrown
up within `SPARK_SPREAD_DEG` of straight up at `SPARK_SPEED` on top of the speed of the car they
came off (they inherit all of it), slowed by `SPARK_DRAG` so a fast car leaves them trailing,
falling under `SPARK_GRAVITY`, and bouncing off a floor at the road's surface. To throw sparks, the
demo places that one emitter where they come from, with the velocity of what threw them, and fires
a burst ([`throw_sparks`](../src/game.rs#L2141)): `SPARKS_PER_SPEED` per unit of a bump's magnitude
from where the cars touched, or from the car's side against a rail, and whatever the wreck reports
each step of a crash. The engine moves and draws them, depth-tested against the scene and fogged
like it, and keeps them moving on simulated time, so they land and fade under the game-over screen
too. Headless, the `NullRenderer` records every burst with where it was fired from, which is what
the spark tests check.

### Tyre smoke and tyre marks

Each rear tyre has two more emitters, placed at the tyre every step
([`tyre_effects`](../src/game.rs#L1957), at the rear axle `TYRE_INSET` in from the car's sides):

- **Smoke** as the car accelerates (`smoke_params`): pale grey alpha puffs leaving back and up,
  inheriting only `SMOKE_INHERIT` of the car's speed so they hang back as it pulls away, rising and
  billowing as they thin. Pressing `Up` fires a puff of `SMOKE_PUFF` off each tyre (fewer the
  further into accelerating the car already is), and while the boost builds each emits
  `SMOKE_WISPS` a second, thinning to none at full speed.
- **Marks** as it steers hard (`mark_params`): dark rubber, alpha, lying flat on the road (the
  engine's `ParticleFacing::Flat`, turned along the car), laid `SKID_HEIGHT` above it, staying where
  they are laid and fading over `SKID_LIFETIME`. Steering hard is a key held at full lock, or the
  wheels swinging over from the other lock (a flick); once it has lasted `SKID_AFTER` the emitters'
  rate is set so their particles land `SKID_SPACING` apart along the road, from the lighter spacing
  to the closer, darker one by `SKID_FULL`. A mark's look cannot change once laid (an emitter's
  params apply to all its particles), so darkness comes from how closely they overlap. Time not
  steering hard drains the count at `SKID_EASE`, and the marks stop the moment the steering does.

Rates are set only when they change. A crash stops both, and the tyres keep their particles moving
on simulated time like the sparks.

### Wreck effects

How hard a crash was sets its tier ([`CrashTier`](../src/game.rs#L415)): its magnitude against
`CRASH_TIERS`. `init` makes three more emitters ([`WreckFx`](../src/game.rs#L441)), all off, and
a crash turns on the ones its tier calls for ([`ignite_wreck`](../src/game.rs#L1057)):

- **Low**: steam, pale alpha wisps rising and thinning (`steam_params`).
- **Medium**: black smoke, thick alpha puffs billowing up (`wreck_smoke_params`). Its colour is
  very dark because the frame's tone curve lifts it; much above that it reads grey on the asphalt.
- **High**: the smoke, and flames under it (`flame_params`): additive orange tongues licking up as
  streaks, each dim, since they add up where they overlap. Alpha particles are drawn after additive
  ones, so smoke among the flames would hide them; over a fire the smoke starts
  `WRECK_SMOKE_OVER_FLAMES` higher.

They come from under the bonnet of the player's car (`WRECK_BONNET`) and move with it as the wreck
plays out ([`place_wreck_fx`](../src/game.rs#L1106)), always rising straight up. A car on its side
or roof has its bonnet down by the road inside the body, so there the emitters rise to sit as far
under the body's top as the bonnet sits under the roof of a car on its wheels. They burn on under
the game-over screen. A replay (or QUIT) puts them out, and the cops' too, with the smoke and flames
already in the air ([`snuff_wreck_fx`](../src/game.rs)): an emitter's particles live out their lives
whatever it is set to after, even destroyed, but take its looks as it changes. So each is set clear
and nothing across, so they are drawn as nothing at once, then destroyed (its slot freed once they
have died, within `WRECK_SMOKE_LIFETIME`), and a fresh emitter, unlit, takes its place: the next run
never starts in the last one's smoke.

## 3. Scene streaming and the floating-origin rebase

### The road

The road curves ([road.rs](../src/road.rs)). Its centreline runs in straights and curves, each
curve turning left or right by an angle of its own and easing in and out: its curvature ramps up
along a spiral, holds along an arc and ramps back down, the way real freeways are laid out, so the
steering a curve asks for builds and fades. The road is laid ahead of the player as it goes, one
section (a straight and the curve after it) at a time, each drawn from its own generator seeded
from `config::SEED` and the section's index, so the same seed lays the same road.

A session starts with long straights and curves of about 10°; over its first
`CURVE_RAMP_SECONDS` (600) of driving the curves come more often and turn further, up to 60°. The
ramp runs on driving time across the session, crashes and replays included, like the day clock.
Every curve is at least `v² / a` wide, for top speed and half the tyres' grip
(`CURVE_GRIP_SHARE`), 169 units: the car has no brake, so there is never a curve it cannot take,
and half its grip is left for traffic. And the road's heading never strays more than
`CURVE_HEADING_LIMIT_DEG` (60°) from the world's `-Z`: a curve that would take it further turns
the other way, and the further it already points off the likelier the next bends it back. So the
road wanders but always makes headway along `-Z`, at least half a unit per unit of road, which is
what lets the engine's streaming, slotted along that axis, carry on unchanged.

The road is laid out in its own plane, in `f64`: `x` across, `d` along `-Z`, from where the session
began, sampled every half unit with each step integrated exactly along the pieces' headings.
Positions along it are its arc length `s`, also `f64`, which the player and every traffic car
carry. World positions add the floating-origin rebase's running shift, so the road never needs
rebasing itself ([below](#the-rebase-and-what-the-game-must-carry-through-it)).

### Streaming the road in lots

The world is endless, so the demo never builds it — it streams it. The engine half is
[`Scene::stream`](https://github.com/parsabee/StickShiftEngine/blob/v0.2.2/crates/stickshift-scene/src/lib.rs#L494): the *game* supplies a **focus point**
and a **spawn callback**; the scene owns the bookkeeping (which slots ahead are filled, which
streamed entities have fallen behind).

The engine's slots are spaced along its axis, `-Z`; the road is not. So the game streams the road
in **lots**: lot `n` is the stretch of road `spawn_interval` (6) long centred `6n` along it, and
each lot streams with the slot its middle's distance along `-Z` falls in
([`lot_slot`](../src/game.rs#L553)). Where the road runs at an angle a slot takes up to two lots,
so the road, its buildings and its traffic stay as dense along the road as on a straight; on a
straight lot and slot coincide, and the layout is the one a straight road always had.

The demo's focus is the player's position
([`player_position`](../src/game.rs#L601)), and [`stream_road`](../src/game.rs#L1673) calls the
scene's `stream` each step from `update` and once in `init`, spawning every lot whose slot the
scene fills with [`spawn_lot`](../src/game.rs#L1474). Per lot that is its road deck and guardrails,
a traffic car on a cadence (with a physics body and a box collider), the buildings, yard props or
street trees of a plot that begins there on either side ([`city::roadside`](../src/city.rs)) and,
on its own cadence, a streetlight, all placed through the road at the lot's middle and turned
with it, and each reported via
[`SpawnCtx::spawned`](https://github.com/parsabee/StickShiftEngine/blob/v0.2.2/crates/stickshift-scene/src/lib.rs#L667) so the scene despawns it, physics body and all, once it
falls behind ([`Scene::despawn`](https://github.com/parsabee/StickShiftEngine/blob/v0.2.2/crates/stickshift-scene/src/lib.rs#L434)).

**Each lot has meshes of its own.** The deck and the guardrails bend with the road, so every lot's
are built along its stretch of centreline ([scenery.rs](../src/scenery.rs)): the deck as the old
tile's textured quad bent in one-unit rows, with its markings running on unbroken from one lot to
the next, and the rails in one-unit straight pieces with a post every two units of road. The
spawn callback cannot reach the renderer (the scene is borrowed while it runs), so
[`prepare_road`](../src/game.rs#L1600) builds the meshes of every lot the stream could reach this
step before it is called, and once a lot's deck entity has been despawned its meshes are freed
through `destroy_mesh`. About one lot in five also gets a worn piece of asphalt laid on its deck
(below), with a mesh and an entity of its own. The terrain is streamed the same way, render-only: chunks of
`TERRAIN_CHUNK` (24) along the road, each the valley floor and hills bent along it, from just
behind the camera to past the far city band. A chunk is a sheet of rows every `TERRAIN_ROW` (2)
along the road, each 192 columns across, with the road asked where it is once a row. Its vertex
colours carry the ground: each district's green, the forest floor at an interchange, and dirt
round the city's buildings ([`city::Dirt`](../src/city.rs)), worked out from the same plots
the buildings stand on, so the dirt is always under them.

**The asphalt.** The deck's texture is one tile of asphalt, two units square, repeated across the
road and along it, so anything in it repeats every two units down the whole road. `gen_asphalt`
bakes it from the CC0 asphalt photo with the photo's cracks erased: it finds them as long runs of
dark pixels (stones are too short), fills each from clean asphalt beside it in the same photo, and
evens out the photo's large-scale shading so the repeat doesn't show as a checkerboard. The
occasional crack or patch is laid on top instead, where it won't repeat. The wear atlas holds four
worn pieces, each clean asphalt worn only in its middle (the photo's own cracks, laid along the
road, across it and sealed with tar, and a patch of newer asphalt).
[`wear_spot`](../src/scenery.rs#L323) puts one on about a fifth of lots, from a seed per
lot, on the tile grid and only where the deck is wide enough, and
[`wear_geometry`](../src/scenery.rs#L350) bends it along the road like the deck, a hair
above it and under the markings' paint. Laid on the grid, a piece meets the same asphalt at its
edges, so no edge shows; a test checks every edge pixel of every piece against the road texture.

The loop creates the scene with the **engine-default** `StreamingConfig`
([stickshift-scene:109](https://github.com/parsabee/StickShiftEngine/blob/v0.2.2/crates/stickshift-scene/src/lib.rs#L109)) — axis `-Z`, `spawn_interval` 6,
`spawn_ahead` 60, `despawn_behind` 12, `rebase_threshold` 1000. The demo keeps the axis, spacing
and rebase threshold and, in `init`, sets only its reach with `Scene::set_config`: `spawn_ahead`
**180** (`config::SPAWN_AHEAD`, three times the default) and `despawn_behind` **57**
(`config::DESPAWN_BEHIND`). Both are measured along `-Z`, so where the road runs at an angle the
stream reaches further along it. Because traffic and buildings are placed per lot, traffic per unit
of road is unchanged; only how far out it exists grows. At steady state on a straight that is ~220
streamed entities.

The reach behind is not just past the camera, which trails 12 behind: an entity out of view can
still reach into it, and despawning it then makes what it reaches vanish on screen. A traffic car
behind the camera lights the road ahead of it with its beam, and with the sun or moon behind the
car a building behind the camera throws its shadow forward over the road. So an entity stays until
neither can reach the bottom of the view.
`nothing_is_despawned_while_its_light_or_shadow_can_still_reach_the_view` works that distance out
from the camera, the day's sun path, the tallest building and the beam's reach (34.4 today, the
moon's shadow of the tallest skyscraper being the worst case). The engine measures "behind" from
each entity's own position along `-Z`, and where the road runs at an angle a building beside it is
that much nearer or further along the axis than the road beside it, so `DESPAWN_BEHIND` carries
the furthest building's reach across the road times the sine of the heading limit on top.

The chase camera's clip range is set to match (`config::CAMERA_NEAR` 0.3 / `CAMERA_FAR` 520,
from the engine's 0.1 / 100): the far plane clears the far city band (below) and the ground under
it, and the near plane rose from 0.1 so the depth buffer stays precise out there (a few
centimetres at 450). The camera trails the car down the road: it looks along the road's
direction where the car is ([`follow_camera`](../src/game.rs#L1756)), never the car's own heading, so
through a curve the view turns with the road, and a lane change turns the car in the frame and
leaves the view where it was.

### The far city band: nothing pops into view

At road level, the renderer's distance fog (clear to 105 view-depth units, ~98% opaque at 165)
dissolves the streaming edge into the horizon. But that fog hugs the ground: it thins above
2 units and is nearly gone by 20, while the tallest buildings stand 22 above the deck. So a tall
building streaming in at 180 would show its upper floors appearing out of nothing. Open-world
cities never let a building appear from nothing: a cheaper stand-in is always there first (GTA's
LOD and "SLOD" models, say).

Here the city is generated per lot from a hash, so the building any lot will have is known long
before it streams in. [city.rs](../src/city.rs) places a lot's buildings with one pure function,
`roadside`, which `spawn_lot` uses too, and the **far city band** draws those buildings
for every lot beyond the streamed edge, out to `config::FAR_CITY_AHEAD` (450) along the road: the
real models at their real placements, render-only, with no entities or physics. When a lot streams in, its
entities draw exactly what the band drew, so the hand-over changes nothing on screen.

- **The band starts where the stream has got to.** It starts at the first lot not yet streamed,
  so it can't drift a lot from the stream, and it follows the Graphics menu's draw distance, which
  scales the streaming reach; its own reach scales with it. It is placed through the road, which
  carries the rebase, so it stays aligned across one.
- **Its far end rises.** Buildings first come into view at the band's far end, so there they rise
  out of the ground over the last `FAR_CITY_RISE` (70) units instead of appearing at full height.
  That far out a building is small, and it reads as the skyline coming up over the horizon.
- **What pins it.** `the_far_city_hands_each_building_over_exactly_as_it_streams_in` checks over
  a hundred hand-overs, through a rebase, against the streamed entity's placement, prefab and
  window light. `no_building_ever_appears_at_full_height` checks that every building drawn either
  was drawn the frame before or comes in under 5% of its height; with the band switched off, it
  fails.

The band replaces a skyline billboard that used to stand 159 ahead to hide the streaming edge.
Without it the view runs on into the haze, where the engine's sky, graded by elevation, meets the
fogged ground without a seam.

### The rebase, and what the game must carry through it

[`Scene::maybe_rebase`](https://github.com/parsabee/StickShiftEngine/blob/v0.2.2/crates/stickshift-scene/src/lib.rs#L598) keeps world coordinates out of
float-precision trouble: once the focus is more than `rebase_threshold` from the origin, **every**
`TransformComponent` is shifted by one offset back toward the origin, and the offset actually
applied is returned. Relative positions are preserved exactly, so gameplay is unaffected. The
same call shifts every physics body by the same offset, so an obstacle's body stays with its
transform; the loop rebases between physics steps, never inside one.

The catch, and the single most important thing to copy from this demo: **anything the game holds
in world space is not in the ECS, so the rebase does not move it. The game must move it.** The
demo holds three such things.

1. **The road's world placement.** The road is laid out in its own plane, and world positions
   are the plane plus a running shift; the demo adds the offset to that shift
   (`self.road.rebase(offset)`). The player, every traffic car's transform, the terrain's chunks
   and the far city band are all put into the world through the road, so they move with it, while
   how far along the road anything is (`s`) is a plain distance no rebase touches.
2. **The sparks.** Particles live on the GPU in world coordinates too, so the demo passes the same
   offset to the engine's `shift_particles`; a test checks the sparks move exactly as far as the
   world did.
3. **The camera.** The engine owns the `Camera`, but its position and target are world
   coordinates, so a rebase strands it a full threshold away. The demo translates both by the
   same offset, which carries a worked comment on exactly this. Note *why* it translates rather
   than re-deriving the pose from the car: a smoothed follow always trails its desired pose
   slightly, and snapping to the desired pose would erase that lag in one frame — a visible jolt.
   Shifting preserves the lag exactly, so the rebase is invisible.

The demo's ordering within `update` is: **move the car → rebase → write the player transform →
follow the camera → stream → collision → traffic**. Everything downstream of the rebase therefore
sees one consistent coordinate space for the whole step.

**Across the axis too.** The road winds up to 60° either side of the streaming axis, so over a
long session it wanders thousands of units sideways. The engine used to shift only along its axis,
so the world drifted out that way for as long as the session ran: past 10,000 units in a long
one. Positions that far out are still exact to about a millimetre, but each draw's
model-view-projection matrix is built in `f32`, and the error in its depth, magnified by the
perspective divide with a 0.3 near plane, moved whole objects by tenths of a unit at ordinary
distances. Close surfaces drew through each other, more and more as the session went on: the
ground through the road, trees through buildings, cars through the deck. The engine now rebases
across its axis too, by whole thresholds of the focus's offset from it (StickShiftEngine#120).
The offset it returns is then sideways as well as along, and the three things above carry any
offset alike, so the game needed no change.

Two headless tests pin all of this: `a_run_only_ends_on_an_actual_collision`
([game.rs:3872](../src/game.rs#L3872)) drives far enough to cross the rebase
threshold, steering around traffic and replaying after any crash, and checks every crash against
the cars' bodies where they stand, and
`the_camera_stays_with_the_car_across_a_rebase`
([game.rs:3885](../src/game.rs#L3885)) asserts the camera's pose *relative to
the car* changes no more on a rebase step than on an ordinary one. Both fail if the rebase
bookkeeping above is dropped. A third,
`a_long_drive_keeps_the_world_near_the_origin_across_the_road_too`, drives a road that wanders
well over a threshold sideways, at top speed for a minute, and checks the car never gets more
than a threshold from the origin either way, and the camera comes across with it; it fails on an
engine that rebases only along its axis.

---

## 4. Asset loading

Every model the demo draws is a committed glTF file imported exactly once through
`stickshift-assets` and thereafter referenced by handle. The two load paths are in
[assets.rs](../src/assets.rs):

- [`load_model`](../src/assets.rs#L153) — a multi-part model. Returns a `Model`: one
  `ModelPart` (fitted transform, `MeshHandle`, `Option<TextureHandle>`, `Glow`) per mesh-bearing
  node, plus where the model's headlamps are. Parts whose material carries a base-color image get
  a texture and draw on the textured pipeline; parts without one draw on the Phong pipeline with
  the material color the importer packed as vertex color. Each part's material *name*, which the
  importer passes through as `MeshAsset::material_name`, decides what it glows as after dark
  ([§5](#night-lights)) and how strongly it is clear-coated. `load_painted_model` loads a
  traffic car with its `Paint`: its bodywork is uploaded once in each of the paint's colours as
  well (`ModelPart::paints`).
- [`load_textured_mesh`](../src/assets.rs#L728) — a single always-textured
  mesh (the road tile and the wear atlas, for their textures; the deck and the worn pieces on it
  are built per lot, bent along the road).

Both go through the game's own [`AssetCache::load`](../src/files.rs), which dedups by path so
one file is parsed and uploaded once (the engine's "upload once, reference by handle" rule). It
is the engine's `stickshift_assets::AssetCache` read through the game's files
([`files.rs`](../src/files.rs)): each file's bytes are imported (`stickshift_assets::import_slice`)
and uploaded (`upload_scene`), so every model, the font atlas, the logo and (when they are heard)
the sounds (`Audio::load_bytes`) load from bytes. Natively the bytes come from disk; in a web page,
which has no filesystem, from the files the page fetched before the game started
([§8](#the-web-build)). A `.gltf` must therefore carry its buffers and images inside it. The *fit*
functions turn a model's authored bounds into a placement transform:
[`fit_transform`](../src/assets.rs#L700) scales a car so its longer horizontal
extent is `CAR_LEN`, yaws it to face `-Z`, and lifts its underside to the road;
[`city_fit`](../src/assets.rs#L650) scales every City Kit model by the one `CITY_KIT_SCALE`
(6.4), so a house, a factory and a tower keep their sizes against each other, with its base
centred at the model origin. Both work from baked world-space bounds, so they are robust to
whatever orientation a model was authored at.

**The city's models** ([`load_city_model`](../src/assets.rs#L208)) share each kit's colour map.
Every model file carries a 1-pixel placeholder in its place, and the kit's own colour map, and
each of its colourways, is a quad of its own (`colormap.glb`, `colourway-*.glb`), decoded and
uploaded once for the kit; a model draws with the kit's texture, and each of its colourways is a
copy of it with that texture swapped, sharing its meshes. Embedding the 512² map in all 70 files
had a boot decode it 70 times, which took a second. The kits give their glass no material of its
own, so it is found by colour: the light-blue texels of the colour map
([`is_glass`](../src/assets.rs#L267)), each textured mesh split into its glass and the rest by the
texel under each triangle's middle. The glass is a part of its own that glows as a window.

### Committed assets

All of these live in [`assets/`](../assets) and are
committed, so a clean checkout runs with no asset build step. `config.rs` names them relative to
an asset root that [`asset_root.rs`](../src/asset_root.rs) resolves once at
startup (`$OFFRAMP_ASSETS`, an installed `share/offramp/assets` beside the binary, or this
directory for `cargo run`), so the paths hold regardless of the process working directory or where
the binary is installed.

| Asset | Role | Provenance |
|---|---|---|
| `sports_car.glb` | the player's car (the showroom's muscle car), and recoloured, the rival's | Quaternius, CC0 |
| `car.glb`, `car2.glb`, `police_car.glb`, `suv.glb`, `sports_car2.glb`, `taxi.glb` | traffic cars (the police car is every cop) | Quaternius, CC0 |
| `long/bus.glb`, `long/school_bus.glb`, `long/box_truck.glb`, `long/truck_trailer.glb`, `long/semi.glb` | the long vehicles, after the ambulance among the traffic's models (`FIRST_LONG_VEHICLE`): a city bus, a school bus, a box truck, the truck towing a box trailer, and its cab as a semi's tractor; built `LONG_VEHICLE_WIDTH` wide at their own lengths, front `+Z`, drawn as built (`as_built_fit`) | Quaternius Truck (Poly Pizza), CC0: the trailers built in its colours, and the buses built from its cab and box in the colours of his LowPoly Public Transport buses |
| `ambulance.glb` | the ambulances that carry spare lives, after the rival among the traffic's models (`AMBULANCE_CAR`), fitted to `AMBULANCE_LEN`; its roof lamps `RedLights` and `WhiteLights`, flashing always | Quaternius LowPoly Public Transport, CC0, converted from OBJ |
| `city/commercial/*.glb` | downtown's and the city's buildings: 14 blocks, 5 skyscrapers, and the kit's colour map and 2 colourways | Kenney City Kit (Commercial) 2.1, CC0 |
| `city/suburban/*.glb` | the suburbs' 21 houses and 2 street trees, and the kit's colour map and 3 colourways | Kenney City Kit (Suburban) 2.0, CC0 |
| `city/industrial/*.glb` | the industrial district's 20 factories and warehouses, its yards' props (2 chimneys, 2 tanks, a water tower, 3 shipping containers) and its field's (a solar array, a wind turbine), and the kit's colour map and 3 colourways | Kenney City Kit (Industrial) 2.0, CC0 |
| `city/retro/*.glb` | what lies about in the factories' field: a lorry, a pallet, planks, bricks, a concrete block, a girder, a skip, a barrier, each with its own textures (the kit shares no colour map) | Kenney Retro Urban Kit 2.0, CC0 |
| `walls/*.glb` | the walls along a road on the ground: yard fences by the suburbs (the fence and the low fence, in the kit's terracotta; the low fence one of its two runs, turned to run along the road), iron by the factories (a fence, and a pair of grates); the Retro Urban kit's see-through iron bars built as real bars, since the renderer draws no see-through textures | Kenney City Kit (Suburban) 2.0 and Retro Urban Kit 2.0, CC0 |
| `road.gltf` | the road's asphalt texture: clean asphalt, one tile two units square repeated across the road (the markings are geometry) | baked by `gen_asphalt` from `asphalt_src.jpg` (Poly Haven `asphalt_02`, CC0) |
| `road_wear.gltf` | the wear atlas: four worn pieces of asphalt (a crack along the road, one across it, a patch, a sealed crack) laid here and there on the road | baked by `gen_asphalt` from `asphalt_src.jpg` |
| `font.bin` | SDF font atlas for the HUD | baked by `gen_font` from `font.ttf` (Overpass ExtraBold, SIL OFL 1.1 — licence text in `assets/font-OFL.txt`) |
| `runner_loop.wav` | the looping driving music | generated with Claude for this project, CC0 (16-bit stereo PCM, ~27 s) |
| `showroom_jazz.wav` | the showroom's music, looped on a layer: the driving theme as smooth jazz (A minor, 96 BPM, 16 bars) | generated with Claude for this project, synthesised note by note, CC0 (16-bit stereo PCM, 40 s, seamless) |
| `traffic_ambience.wav` | the freeway's traffic, layered under the music | recorded from an overpass by msx2plus (Freesound), CC0 (16-bit mono PCM, 30 s loop) |
| `engine_hum.wav`, `engine_roar.wav` | the engine at medium and high revs, layered while the car drives | the same rally car by Pól (Freesound), CC0 (16-bit mono PCM, 7.2 s loops) |
| `tyre_chirp_{1,2,3}.wav` | a chirp as `Up` is pressed, in turn | therisingorder, audible-edge (Freesound), CC0 (16-bit mono PCM, ~0.5 s) |
| `tyre_skid_{1,2,3}.wav` | a skid as the tyre marks begin, in turn | Dorian CLAIR (BigSoundBank), CC0 (16-bit mono PCM, ~1.9 s) |
| `horn_{1,2,3}.wav` | a traffic car's horn at a close pass, in turn | Julien_Matthey, MicktheMicGuy (Freesound), Joseph SARDIN (BigSoundBank), CC0 (16-bit mono PCM, ~0.6 s) |
| `bump.wav` | a bump's thud | mickyman5000 (Freesound), CC0 (16-bit stereo PCM, 0.35 s) |
| `crash_low.wav`, `crash_high.wav` | a low crash's crunch; a medium or high one's smash | CogFireStudios, squareal (Freesound), CC0 (16-bit stereo PCM, 2.4 s and 3.3 s) |
| `siren.wav` | a chasing cop's siren, looped | an American police wail by Jefflix (Freesound), CC0 (16-bit mono PCM, a seamless 15.1 s loop of three cycles) |

### Derived assets are baked by `examples/`, not at runtime

Three assets are *derived* — two PNG-carrying glTFs and a font atlas — from two one-shot
generators under [`examples/`](../examples):

```sh
cargo run -p offramp --example gen_asphalt   # → assets/road.gltf, assets/road_wear.gltf
cargo run -p offramp --example gen_font      # → assets/font.bin
```

The deliverable is the committed output, not the tool: a normal build never runs these. That is
the point of shipping them as examples — `image` and `fontdue` stay **dev-dependencies**
([Cargo.toml:41](../Cargo.toml#L41)), so the shipped binary gains neither an
image codec nor a font parser. At runtime the embedded road PNG is decoded by
`stickshift-assets`, and `font.bin` is a self-contained `KFNT` blob of metrics plus a single-channel
distance field that [`load_font`](../src/hud.rs#L196) parses by hand.

The HUD's other shapes (its sign plates, key caps and arrows) are not baked at all: they are
analytic, so [signs.rs](../src/signs.rs) computes their distance fields at startup (see [The
HUD](#the-hud)).

One more baker writes brand images rather than game assets: `gen_brand` renders the app icon
(`docs/brand/icon.png` and `AppIcon.icns`) and the social banner (`docs/images/banner.png`) on the
CPU, from the same font and the same arrow outline the HUD draws. The engine has no app-icon hook
and the game ships no `.app` bundle yet, so the `.icns` waits in `docs/brand/` for one.

---

## 5. The render seam and the HUD

### Recording a frame

The seam is two traits in `stickshift-render-api`, bundled for the game as one
`&mut dyn Renderer` ([context.rs:48](https://github.com/parsabee/StickShiftEngine/blob/v0.2.2/crates/stickshift-core/src/context.rs#L48)):

- [`RenderDevice`](https://github.com/parsabee/StickShiftEngine/blob/v0.2.2/crates/stickshift-render-api/src/device.rs#L100) — load-time resource ownership:
  `create_mesh` / `create_texture` / `create_pipeline` (and their `destroy_*`), plus
  `surface_size` and `safe_area_insets`. Every call returns an **opaque handle** — a newtype over
  an id. No GPU type crosses the seam in either direction.
- [`FrameRecorder`](https://github.com/parsabee/StickShiftEngine/blob/v0.2.2/crates/stickshift-render-api/src/recorder.rs#L68) — per-frame recording:
  `begin_frame` → `set_pipeline` / `bind_texture` / `draw_mesh` / `draw_overlay_quad` → `submit`.
  (`set_view_projection` is also on this trait, but the *driver* calls it, pushing the engine
  camera's matrix across the seam before `Game::render` runs — the game never does.)

The demo creates everything in `init`: two pipelines (`vertex_main`/`fragment_main` on the
`[pos,normal,color]` layout, `textured_vertex_main`/`textured_fragment_main` on
`[pos,normal,uv]`), the imported meshes and textures, the streetlight's pole and lamp head, and
the font atlas — [game.rs:2191](../src/game.rs#L2191). The road deck, the guardrails and the
terrain follow the road's curves, so their meshes are built per stretch of road as it streams in
and freed when it falls behind ([§3](#streaming-the-road-in-lots)). It keeps only the handles.

[`render_frame`](../src/render.rs#L55) then records a frame with **no
allocation of GPU resources and no pipeline thrash**: it first gathers this frame's transforms out
of the ECS world by role (road decks, guardrails, streetlights, model placements), pushes the time
of day's sun and adds the night lights, then draws them grouped so each pipeline switch and texture
bind happens once per group:

1. the road decks, then every textured model part,
2. the ground terrain, the guardrails and streetlights, then every untextured model part (Phong
   pipeline),
3. the HUD.

The model parts include the far city band's buildings beyond the streamed edge.

Role is read off the entity, not tracked separately: the player is `self.player`, an obstacle is
any entity with the demo's `Obstacle` marker, a building carries `BuildingVariant`, a lot's deck
`RoadTag` and its guardrails `GuardrailTag` (each with its own `LotMesh`), and a streetlight
`StreetlightTag`. The terrain's chunks are not entities: the game holds them, each anchored on the
road.

### The time of day (a demo decision)

The engine has no idea what time of day it is. It accepts a
[`SunSky`](https://github.com/parsabee/StickShiftEngine/blob/v0.2.2/crates/stickshift-render-api/src/sun.rs) — sun **elevation and azimuth in degrees**,
colour, intensity, an ambient sky-fill level, and the sky gradient's zenith/horizon colours — and
derives the light direction from the angles. Choosing *which* sun is the game's job, and in the
demo the answer moves.

**Six looks.** [daytime.rs](../src/daytime.rs) divides the day into six
[`Phase`](../src/daytime.rs#L61)s (dawn, morning, noon, afternoon, dusk, night), and
[config.rs](../src/config.rs) gives each a `Look`: a `SunSky`, which body stands in the sun slot,
and a `night` level, `0` by day and `1` at night, that the night lights scale by. Azimuths follow
the seam's convention (`-Z` north, `+X` east). The car drives north, so the summer sun rises off its
right flank, passes behind it at noon and sets off its left. The afternoon look is the demo's
original one: about 4pm, 32° above the horizon at a bearing of 284°. The day's three looks are a
warm, golden white, least at noon and most in the afternoon on its way to dusk's orange
(`1.0, 0.84, 0.62` at 4pm), over a warm haze: a near-white sun under a grey-blue haze read as
bland. The afternoon's sky fill of `0.19` against a sun of `1.2` leaves a face the sun misses at
about 16% of a lit one, so the day has some contrast. Every look's horizon colour is
load-bearing beyond the sky: the ground-hugging distance fog blends toward it, so it is also what
the streaming spawn edge and the far end of the ground dissolve into, and at night they dissolve
into the dark. The engine makes the sky that colour at the horizon and below, so the two meet
without a seam.

**The clock.** A [`DayClock`](../src/daytime.rs#L277) holds each look's colours, sky and night
level for 60 seconds, then blends them into the next look's over 20, so a day takes eight minutes.
It counts **driving** time: `update`
advances it from the `Playing` branch only ([game.rs:2369](../src/game.rs#L2369)), so it stands
still on the title and game-over screens and while a crash plays out, and carries on across a
replay. Runs are
short, and this is what lets a session see the whole day. A session opens on the afternoon;
`--time-of-day <phase>` holds one look instead. The clock moves only by the fixed `dt`, so the sky
is as deterministic as everything else.

**The sun keeps moving.** A look's angles are where the sun stands as its phase begins, and
through the whole phase, hold and blend alike, the sun travels toward where the next phase begins
along the great circle between them, at a constant angular speed
([`sun_path`](../src/daytime.rs#L234)). Crossing from one look's angles to the next in the 20-second
blend alone swung it 50° to 66°, and every shadow raced round its building like a time-lapse;
spread over the phase it never moves faster than about 0.8° a second, which a test pins. Two
engine fixes keep that motion smooth on screen: the shadow map carries its orientation from frame
to frame, so a moving sun turns it without rolling it (a roll re-rasterised every shadow edge each
frame), and the sun's highlights scale with its intensity. A little shimmer is left while the sun
crosses high (parsabee/StickShiftEngine#107).

**Sun and moon.** At night the moon stands in the engine's one sun slot. Dusk and night hold their
bodies still, and a blend between a sun look and the moon's does not swing the light across the
sky ([`Look::blend`](../src/daytime.rs#L150)): the outgoing body fades to nothing at the blend's
midpoint, the direction switches there while nothing is lit by it, and the incoming body fades up.
The light's *colour* moves straight across the whole blend instead, because the renderer tints the
sky fill with it and the fill is never dark: a colour switched at the midpoint flipped the whole
scene's ambient light in one frame. A test walks the whole day at the fixed timestep and checks
that no step changes the light, the sky fill as the renderer tints it, the sky or the night level
by more than a hundredth.

**Pushed every frame.** The sun is sticky across the seam, so a fixed sun could be pushed once; a
moving one is pushed by `render_frame` before the frame's first draw
([render.rs:157](../src/render.rs#L157)), because whatever is in effect then lights the frame, sky
pass and shadow fit included. `init` also pushes the opening look, so it is in effect before
anything is drawn.

That same sun casts the demo's **shadows** — there is no separate shadow light. In the afternoon,
at 32° from the west-northwest, shadows fall east and a little toward the camera: the roadside
buildings on the left throw long bands across the road, the guardrail posts stripe the asphalt
beside them, and the cars shade the road to their right and their own bodywork. In the morning the
buildings on the right throw them; at noon they shrink under everything. The demo does nothing to
get this: every mesh it draws is a caster and every lit surface a receiver, and the renderer fits
its single shadow map to everything the chase camera can see before the fog closes in, out to 165
units, the same draw distance as the fog. Shadows fade out inside the fog over the last 33 units,
so distant traffic and buildings cast shadows too. The 4096² map gives ~6.9 cm shadow texels over
that range. A shadow is sunlight that does not arrive, so shadows fade with the sun through each
twilight blend, and the moon's are faint. A shorter, sharper shadow range is available below the
seam through `MetalRenderer::set_shadow_distance(Some(d))`, the hook a future Graphics menu will
use.

The sun *disc* the sky pass draws is not visible in the demo: the chase camera pitches down to
frame the road, so the visible sky stops a couple of degrees above the horizon, and the low dawn
and dusk suns stand far off to the side of the view. Turning the sun into view (or raising the
camera) brings both the disc and the shading round together, since the two share one direction
vector.

### The weather

[weather.rs](../src/weather.rs) holds the weather as a `WeatherClock`, advanced on driving time
from the `Playing` branch like the day clock, drawn from the session's seed. It is a chain of
spells: clear (`CLEAR_SECONDS`, five to seven minutes), then cloudy (`CLOUDY_SECONDS`, one to
five), then rain (`RAIN_SECONDS`, two to three) with `RAIN_CHANCE` or clear again, rain always
clearing. Every run begins with `begin_run`: a clear spell, the weather clearing to it over
`RUN_CLEARS_SECONDS` from wherever the last run left it (`--weather` begins in a given weather,
already set in, instead). A revive carries the weather on.

The spells only set targets. Three levels move toward them at steady paces: `cloud`
(`CLOUD_ROLL_SECONDS`), `rain` (`RAIN_BUILD_SECONDS`, and only from a fully grey sky, while the
sky clears only once the rain has stopped) and the road's `wet` (`ROAD_WETS_SECONDS` up,
`ROAD_DRIES_SECONDS` down), each eased where it is read. `CarRunner::look` is the day clock's look
under the weather (`WeatherClock::look`): cloud greys and flattens the sky toward its horizon's
brightness, dims the sun and raises the fill; rain darkens it all and raises the night-lights level
(`RAIN_LIGHTS`), so headlights, lamps and windows come up on a dark wet day; a lightning flash adds
to the sky colours and the fill. `CarRunner::atmosphere` is the rest, pushed with
`set_atmosphere`: a shorter visibility under cloud and rain, the rainbow and the bolt.

**Lightning** strikes only in hard rain at night, every `LIGHTNING_EVERY`, within
`LIGHTNING_SPREAD_DEG` of where the camera looks, its brightness the `LIGHTNING_FLICKER` table's.
The chase camera sees only a few degrees of sky, so it is the flash over the whole scene that tells
of it most; the bolt shows where the sky does. **The rainbow** stands after rain, once it has
stopped and while the sun is out, for `RAINBOW_SECONDS`: its centre on the bearing the camera looked
along when it first showed, and as far below the horizon as the sun is above it, but always with its
top within `RAINBOW_TOP_DEG` of the horizon, so it is a low arc over the road ahead. (A real rainbow
stands opposite the sun; one there would mostly stand off to the side of the chase camera's view.)

**The wet road**: the asphalt is drawn darker (`WET_ROAD_DARKEN`) with a clear coat
(`WET_ROAD_COAT`) that mirrors the sky; the rain is one alpha emitter of streaks
(`rain_params`), placed ahead of and above the camera facing down the road, the drops leaning back
at it the faster the car goes against the run's speed (`RAIN_SLANTS`: a little standing still, more
cruising, most accelerating flat out); two more throw spray off the rear tyres as the road is wet and the car fast (`spray_params`);
and a wet road takes no tyre marks and the tyres do not squeal. On a wet road the car slides
(`vehicle.rs`): its `slide` is how far the way it goes is turned from the way it points. It opens as
the car turns and closes over a time constant growing with the wetness and the square of the speed
(`WET_SLIDE_SECONDS`, to `WET_SLIDE_MAX_SECONDS`), the tail swinging the car further by a share of
the closing past a speed (`WET_SWING`, `WET_SWING_SPEEDS`), always below one so it settles; the wet
front tyres also narrow full lock (`WET_LOCK_LOSS`). Puddles every `PUDDLE_EVERY`, hashed from
where they lie, nudge the slide (`PUDDLE_KICK_DEG`). A dry road is the plain model, bit for bit.

### Night lights

Everything below is scaled by the look's `night` level, so the lights come up through dusk and go
out in the blend from night into dawn (dawn itself is daylight); by day there are none.

**Lights.** The engine's point and spot lights are added to the open frame with `add_light` and
last that frame only, so [`night_lights`](../src/lighting.rs#L61) rebuilds them every frame from the
game's state: the player's two headlight beams, from where its headlamps are in the model, aimed
ahead and 4° down; a streetlight every 12 units, alternating sides, shining straight down; and one
beam for each traffic car. No kind of light is capped at a count: a cap would switch a car's beam on
in view the moment it became one of the counted few, so instead every light comes up through the
far fade below, which measures "ahead" along the car's own forward. The streetlights are streamed
by lot like the guardrails, without the lane PRNG, so the obstacle world is unchanged by them.

**The light budget.** The Metal backend bins lights into screen clusters and caps how many
cluster entries a frame may use; a light whose reach takes in the camera covers the whole screen and
costs as much as dozens of small ones, and a light that does not fit is dropped whole. So the
lights are added in priority order (the player's beams, then the streetlights nearest first, then
the traffic nearest first), and each reaches only as far as it has to: 11 units for a streetlight,
24 for a traffic beam, with one beam standing in for a traffic car's two lamps. A light wholly
behind the camera costs nothing (the backend skips it), so keeping entities 40 units behind the
car adds no load. `record_demo` reports any light the backend could not draw; at every time of day
it draws them all.

**Fading out far ahead.** Far ahead, the lights fade out by how far ahead of the car their reach
ends, from full strength at `NIGHT_LIGHT_FADE_START` (125) to none at `NIGHT_LIGHT_FADE_END` (150),
and a light faded out entirely is not added at all. The fade ends short of the streaming edge,
so a streetlight or a traffic car that streams in starts unlit and comes up gradually as it
approaches, instead of switching on at full strength in view. Out there the fog is most of the way
to opaque at road level, so the fade itself is never seen; `night_lights_come_up_gradually_far_ahead`
and `no_traffic_beam_ever_switches_on_at_strength` pin it.

**Glow.** Parts that give off light without lighting anything around them (car headlamps and tail
lights, building windows, streetlight lamp heads) are drawn with an emissive `MaterialParams`
colour, which costs nothing per light. Parts are picked out by their material names
([`GLOW_MATERIALS`](../src/config.rs#L1085)): the Quaternius cars name theirs `Headlights`,
`TailLights` and `BrakeLight`. A test pins the committed models' names to that table. The City
Kit's models have one material each, so their glass is found by its colour instead (§4). Each building lights its windows at its own brightness, or
not at all for about one in four, picked per lot from the cosmetic hash. A building's windows are
one part, so they light together; per-window masks would need textures. A lamp mesh is split into
its corners, front and rear on each side, and what lies between (`lamp_pieces`): the corners flash
with a blinker, and the sports car's headlamp material also covers its white reverse lights, which,
seen from behind by the chase camera, would read as tail lights. So its rear corners stay unlit,
and its front ones glow (and place its beams).

**Paint and clear coat.** The hatchback, saloon, SUV and coupé come in five colours each
([`TRAFFIC_CAR_PAINTS`](../src/config.rs)): the material their bodywork is drawn in, and the
colours, the model's own first. The untextured pipeline takes its colour from the vertices and
ignores `MaterialParams::base_color`, so a colour can't be passed per draw; instead the bodywork
is uploaded once per colour at load, recoloured as the tail-light lenses are, and each car draws
the copy its `CarPaint` (picked per lot, apart from its model) names. The police car and taxi
keep their own colours. The traffic's paint and glass are drawn with a clear coat
(`MaterialParams::clearcoat`, [`CLEARCOAT_MATERIALS`](../src/config.rs)) that mirrors the sky,
most where a panel is seen edge-on, so a dark car keeps its shape in a shadow, where it would
otherwise shade almost flat black. Paint gets half a coat, as a full one washed colours out to
pastels in the shade. The player's car gets the same on its body: its body, wheels and all draw
from one colour atlas, so the body has its own copy of the material (`Body`), coated, and the
wheels' (`Atlas`) stays matt; its stripes, glass and trim are in the body's texture, so they are
coated with it, as a real car's stripes are under its clear coat (and so the rival's, the same
car).

**Blinkers and brake lights.** A traffic car's lamps signal what its driver does, day or night. A
lamp at the car's front or rear is split at load time into one part per corner
([`lamp_pieces`](../src/assets.rs#L583)), so a blinker turns the corner lamps on its side amber and
flashes them; lamps in between never blink. Those are the police car's roof bar: its blue and
white lamps (`BlueLights`, `WhiteLights`) and its red one (the piece of its tail-light material
left between the corners) are `Glow::Beacon`s, dark until it chases the player, then flashing red,
then blue, the white strobing as they change. Braking turns the tail lights
a deeper red. The colours are picked for how they come out of the tonemap, which pales a strong red
toward salmon: the brake red is moderate so it reads redder than the tail lights' night glow, and
the amber is clearly yellower than both.

### The HUD

[hud.rs](../src/hud.rs) is the worked example of a game drawing its UI
through the engine. It owns no game logic — it reads `CarRunner`'s state and turns it into
overlay quads.

The seam is the **2D overlay**
([overlay.rs](https://github.com/parsabee/StickShiftEngine/blob/v0.2.2/crates/stickshift-render-api/src/overlay.rs)): a game records
[`OverlayQuad`](https://github.com/parsabee/StickShiftEngine/blob/v0.2.2/crates/stickshift-render-api/src/overlay.rs#L71)s during its frame with
`draw_overlay_quad`, and the backend batches them and flushes them at `submit` in its own
orthographic, depth-disabled, alpha-blended pass **after** every 3D draw. So the HUD composites
on top of the scene regardless of when it is recorded — which is why
[`draw_hud`](../src/hud.rs#L742) can simply be the last thing
`render_frame` records. Among themselves, overlay quads blend source-over **in record order**, so
the HUD records back to front. Coordinates are pixels with the origin top-left. A quad's fill is
`Solid`, `Textured`, or `Sdf`; the overlay's colours are display-referred (it draws after the
scene's tonemap), so the HUD's colours are the brand's sRGB hex values divided by 255.

**It looks like freeway signage.** Each screen is a few signs: on `Ready` the logo (a green guide
sign reading OFF-RAMP with an exit arrow) over the black title screen, a "PRESS [SPACE] TO START"
prompt with the key drawn as a key cap, and a "← → STEER  ↑ ACCELERATE" hint (opening on the
title, [below](#the-title), the engine's logo first, then the sign high over the drone's view and the
main menu's buttons low, no hint, each at the opacity the title gives it); while `Playing`, and while a crash
plays out, the score on a green plate in the top-left corner, like a mile marker (under it, two
squares side by side, each in a place of its own: a round blue motorist-services sign with a white cross (a plate whose corners' radius is half its side)
while the player holds a spare life, easing in over `HUD_LIFE_IN` and out over `HUD_LIFE_OUT`
(`CarRunner::life_sign`), and a white regulatory "×2" sign while the score counts double, the plate
and the two a square; and over the car, each bonus on a sign picturing what it was for, rising and
fading: [below](#scoring)), and while cops chase the
player, a yellow POLICE PURSUIT plaque in the top-right corner, under the pause button and the
square beside it (the top right the score's square's mirror: two squares over a plaque as wide as
the two, the same size, `TopRects`; in that square, while it rains past `HUD_WET_AT`, the slippery
road sign, a yellow warning diamond with a car skidding on it, easing in over `HUD_WET_IN` and out
over `HUD_WET_OUT`, `CarRunner::wet_sign`), as tall as the score plate and lettered
as it is, with a red and a blue beacon on its top edge that flash with the chasing cop's roof bar
(`cops::flash`) and glow as they do. It eases in over `HUD_CHASE_IN`, rising into place, and fades
over `HUD_CHASE_OUT` once the chase is over (`CarRunner::chase_sign`). While the rival chases, a
ROAD RAGE plaque stands there instead, the same sign turned inside out (black, with a yellow
border and lettering, and no beacons), coming and going the same way (`CarRunner::rage_sign`);
both are drawn by `alert_sign`; on `GameOver`, a yellow GAME OVER
warning plaque over a green board listing the score and the session best, and under it a wheel of
RESTART and QUIT (`game_over_layout`). When
the run beat an earlier run's best ([`beats_best`](../src/game.rs#L577): the session's first run
never counts), a yellow NEW BEST strip runs along the board's foot, like a guide sign's EXIT ONLY
panel. Every size, colour and spacing is a `HUD_*` constant in [config.rs](../src/config.rs).

**Text is `Sdf` against the font atlas.** [`FontAtlas`](https://github.com/parsabee/StickShiftEngine/blob/v0.2.2/crates/stickshift-render-api/src/overlay.rs#L126)
is plain data — glyph metrics in em units plus the uploaded atlas texture handle; the backend
never parses a font. [`FontAtlas::layout`](https://github.com/parsabee/StickShiftEngine/blob/v0.2.2/crates/stickshift-render-api/src/overlay.rs#L180) walks a
`&str` and hands one `OverlayQuad` per visible glyph to a callback, and
[`measure`](https://github.com/parsabee/StickShiftEngine/blob/v0.2.2/crates/stickshift-render-api/src/overlay.rs#L158) returns a string's pixel width for
centering. Because the metrics are in em units, one atlas serves any pixel size — the HUD draws
12-point labels and the 96-point wordmark from the same texture. The face is Overpass ExtraBold,
the open-source descendant of Highway Gothic. `layout` has no letter-spacing, so the HUD lays text
out a glyph at a time ([`glyphs`](../src/hud.rs#L394)) and tracks short legends out the way signs
space them. Every legend is capitals, so lines are placed by the font's cap height, measured from
the atlas's `H` at load, rather than by its line box. `gen_font` bakes the digits tabular, so the
score plate holds still as the score counts up.

**Shapes are `Sdf` too, generated at startup.** The overlay draws only axis-aligned quads, so the
rounded plates, key caps and arrows come from the sign kit ([signs.rs](../src/signs.rs)): a small
distance-field atlas (a disc, a ring, three arrows) that the game computes when it starts, since
every shape is analytic, and samples in the same SDF mode as the text, with the same crisp edge at
any size. A rounded rectangle of any size and corner radius is **nine quads** over the disc
([`nine_slice`](../src/signs.rs#L527)): the corners sample its quadrants, scaled so its radius is the
corner radius; the edges sample its centre column or row, where the field varies only across the
edge, exactly as a straight edge's does; the middle samples its centre. The overlay's SDF mode
derives its antialiasing from the field's screen-space gradient, so the slices meet without seams.
A sign plate ([`plate`](../src/signs.rs#L475)) is three of them: the plate, its border, and the
plate again inside the border.

**Signs glow at night.** Real signs are retroreflective, so while the time of day's `night` level
(the one that turns the night lights on) is above zero, the green signs' white borders and legends
glow warm white, at `HUD_GLOW_MAX` times that level: up through dusk, gone by morning. The glow is
drawn in the overlay's plain `Textured` mode, under what it lights: the borders' from the sign
kit's glow atlas, a soft halo either side of an edge; the legends' from a twin of the font atlas
made at load, white with an alpha that falls off across the distance field's padding outside each
glyph.

**Allocation-free.** `layout` allocates nothing, and the demo formats its numbers into
[`StackStr`](../src/hud.rs#L104), a fixed-capacity `fmt::Write` buffer on the
stack (overflow is dropped rather than panicking — HUD text is short and cosmetic). Every glyph and
shape goes to the renderer as it is made, so the whole per-frame HUD path is heap-free.

**Safe area.** Positions are derived from `surface_size` shrunk by
[`safe_area_insets`](https://github.com/parsabee/StickShiftEngine/blob/v0.2.2/crates/stickshift-render-api/src/device.rs#L171) (`[top, right, bottom, left]`
in pixels), so the HUD stays clear of notches, rounded corners and home indicators. A desktop
window reports zeros; an iOS host (planned for v0.9) would report real insets. The score plate sits
at `inset + HUD_MARGIN`, and the title and game-over signs are centred in the *safe* rectangle, not
the raw drawable ([hud.rs:750](../src/hud.rs#L750)).

**Clear of the road.** While driving, the signs along the top keep off the road ahead, so the player
can see it out to the horizon on any screen, and they never move. One layout serves every screen,
the one the narrowest phone upright needs: the score plate top-left with the spare life's sign and
the "×2" in a row under it, the alert sign top-right, scaled with the rest of the HUD. Only its size
is fitted, once per screen: `HudAssets::top_layout` caches a `TopLayout` (the score's signs' scale
and the alert sign's) in a `Cell` keyed by the surface size, safe area and pixels per point, and
works it out again only when one of those changes. To fit it, `CarRunner::resting_road_view` builds
the chase camera at rest (`ChaseController::desired_position`/`desired_target` with the game's
chase settings, the engine camera's 45° field of view and the game's clip planes) behind a car on a
straight road heading `-Z`, and projects the road's edges (`HUD_ROAD_HALF` either side of its
centreline, the left one with the car in the right lane and the right with it in the left) from
`HUD_ROAD_REACH`'s near end to its far one: a wedge narrowing to the horizon (`RoadView`). The
score's signs take the biggest of `HUD_FIT_STEP`'s steps (down to `HUD_FIT_LEAST`) that stands them
left of it by `HUD_ROAD_CLEAR` inside the safe area, room kept for a six-digit score
(`HUD_SCORE_ROOM`); then the top right's (the pause button, the square beside it and the alert
sign under them) the biggest that stands them right of it and of them. Both corners' squares are
as wide as the score plate needs or the wider alert sign's lettering, so they stand the same. The live
camera never enters into it, so the signs stay put as it lags the car, swings through a curve or
drifts in a crash.

The HUD also carries the demo's full-screen washes, recorded first so everything composites over
them: opaque black on `Ready` (the title screen), that black retiring over `HUD_FADE_SECONDS`
once a run starts, and a partial dim behind the game-over signs. Opening on the title, the black
lifts on the drone's view instead (`Title::black`), nothing is washed over the car driving in, and
as the player takes it the signs fade up over the scene over `HUD_FADE_SECONDS`
(`CarRunner::signs_alpha`), there being no black for them to come out of.

### The title

The windowed launch opens on a title ([`title.rs`](../src/title.rs), `CarRunner::with_intro`); the
`--smoke` run and the tests are built without one, so they start a run at once as before. It is a
`Title` held by the game until the player has the car, and two states: `Ready` until DRIVE is
pressed on the main menu, `Arriving` while the car drives in. `title.rs` is its timing and motion, pure functions of the
title's clock: the stages one after another (`TITLE_LEAD`, `TITLE_ENGINE`, `TITLE_BETWEEN`,
`TITLE_LOGO_IN`, `TITLE_REVEAL`, `TITLE_PROMPT`, about six seconds), how opaque each part is at
the moment, and the drive-in. The main menu takes its keys only once it begins to come up
(`Title::ready`): nothing skips it.

**The drone.** It hovers `DRONE_OUT` beyond the right guardrail, `DRONE_HEIGHT` up, swaying on
three slow sines (`DRONE_SWAY`), `DRONE_PASS` short of where the run begins, looking `DRONE_LOOK`
back down the road through a long lens (`DRONE_FOV_DEG`, against the chase camera's
`CAMERA_FOV_DEG`), which draws the traffic coming up it in close. Its pass is about the chase
camera's distance, so through the drive-in it mostly rises and swings in over the road. Where a run
begins at the road's start, that also puts a streetlight on its side just behind it rather than in
front of it.

**Its world.** The scene fills only ahead of its focus and lets go of anything `DESPAWN_BEHIND`
behind it, but the drone looks back past the far end of the fog (`DRONE_VIEW`). So while there is
a title, `init` primes twice: from the far end of the view, then from the car, which waits there
out of sight `DRONE_ENTRY` back from the drone (`CarRunner::car_hidden`: not drawn, its lamps not
lit). `keep_title_view` holds `despawn_behind` out to the far end of the view, as far behind the car
as that is, and `terrain_behind` the ground; both go back to their usual reach as the player takes
the car, and what was kept goes on the next stream. The night lights are picked from in front of
the title's camera along its look (`light_focus`), and the rain falls ahead of where it looks
(`view_heading`); as the player takes the car that is where the car is, so nothing jumps.

**Its traffic.** The car's lane is opened down the view at `init` (`clear_title_lane`: each car
there moves over to a lane beside it with room, or goes), and until the player has the car the
traffic keeps to its lanes (each car's `joinable` lanes are its own) and makes no way for the
waiting car, so the lane stays open. The traffic still drives, so to keep it coming however long
the title is up, `loop_title_traffic` brings each car that drives out past the streamed world ahead
back in at the far end of the view, out of the fog, in its lane with room (`DRONE_ROOM`) and at a
fresh pace of its own; one in the car's lane comes back in out of the drone's sight ahead of it
(`DRONE_LANE_CLEAR`), and an oncoming car goes round the other way.

**The drive-in.** The start key clears the weather to fine, as starting a run does (the title has
been in the run's weather since `init`), and the car comes in: from where it waited to where the run begins in `TITLE_DRIVE_IN`, slowing
evenly to the run's speed (`Title::car`), braking from `DRONE_BRAKE_FROM`, the world streaming with
it. The camera turns onto the car (`Title::on_the_car`), its lens widens from early on
(`Title::widen`) so the car is never drawn huge as it comes by, and from `DRONE_FOLLOW_FROM` it
goes over to the chase camera's place behind the car (`Title::follow`), easing in to arrive moving
with it. At the end (counted in steps, snapped to exactly the end) `take_control` begins the run:
the title goes, the camera is set where the chase camera wants it (it is there already), the
music starts ([below](#sound)), and a
chaser is sent if the flags ask.

### Pausing and the menus

**The main menu is a wheel** ([`wheel.rs`](../src/wheel.rs)), as are the showroom's paints:
its items (`MainChoice`: DRIVE, HANDBOOK, CARS and QUIT, which asks the engine to close the
game, `EngineCtx::request_exit`) stand round a drum turning through
a band in its middle (`wheel::place`: an item `offset` round from the band stands
`sin(offset·WHEEL_SPREAD_DEG)` down, as big as its cosine, and fades out half way round to the
next but one, so on a small wheel an item going round the back is never seen to), and it goes
round, past the last to the first. A `Wheel` keeps where it stands (`at`, in items, not wrapped, so
it turns the way it was turned) and where it is turning to, easing there (`WHEEL_EASE`).
`wheel::step` is its input: `Up`/`Down` turn it an item; the mouse, taking hold of it, drags it
round (a pull past `WHEEL_TAP` of an item is a drag) and, let go, it settles on the nearest item;
a tap on an item above or below turns it into the band, and a tap on the band, or `Space`,
presses the item picked. The `Title` keeps the main menu's wheel. `Pointer` carries whether the
button is held as well as whether it went down, for the drag.

**The pause menu and the game-over screen** are wheels too, of their choices
([`menu.rs`](../src/menu.rs): RESUME and QUIT, `PauseChoice`; RESTART and QUIT, `OverChoice`),
but lists (`Wheel::list`): with two items a wheel going round would swing the other from one side
of the band to the other as it turned, so a list stops at its first item and its last, dragged
only `LIST_GIVE` past either. `CarRunner::pause_wheel` is set to RESUME as the run pauses, and
`over_wheel` to RESTART as it ends, so `Space` replays after a crash as it always has. The game
reads the mouse every step (`CarRunner::pointer`: the engine gives the cursor in window points,
the HUD lays out in drawable pixels, so it is scaled by `surface_scale`; a click is the left
button seen going down) and asks the HUD where each wheel stands (`main_menu_rects`,
`pause_menu_rects`, `game_over_rects`, `pause_button_rect`), from the same layout functions it
draws with, so what is hit is what is drawn. A wheel's lettering is white on nothing, a soft dark
shadow under it (`HUD_BUTTON_SHADOW`, the font's glow twin tinted dark) so it reads over the
scene; its band has a faint white wash (`HUD_BUTTON_WASH`) and a white outline round it, glowing
at night. Only each menu's own sign, OFF-RAMP, PAUSED or CARS, is a green sign.

**Pausing.** While `Playing`, `Escape` or a click on the pause button pauses: `GameState::Paused`,
in which `update` runs only the pause menu, so nothing else moves. The car goes quiet over
`PAUSE_HUSH` (its engine's layers and the siren to silence; the brakes' screech stopped; the tyres'
smoke and marks and the spray turned off); the music and the freeway play on. Drawn, the driving
HUD, then a dim, then the menu: a green PAUSED sign over its wheel, centred and fitted to the
safe area as the game-over board is. RESUME (or `Escape`) puts the hum and the siren back and
returns to `Playing`, the roar coming back as it always does if `Up` is held.

**Quitting to the main menu.** QUIT, paused or after a crash (`back_to_the_menu`), ends the run (`end_run`, the run's half of a replay, split out
of `start_new_run`: the chase and the rival gone, the score and the run's state back to a run's
start, the best untouched) and lays a title out further along the same road: the scene fills only
ahead of its focus, so the drone's view, which looks back, can't be rebuilt behind the car.
`title_start_ahead` picks where its run begins: far enough on that the far end of the drone's view
is no further back than the world is kept, past any ramp taken, and on past any interchange
(`2 × INTERCHANGE_OPEN` either way of the view and the car's way in). The stream then walks there in
steps short of its reach, so it fills every slot it passes (a focus that jumps past the frontier
skips slots), priming as `init` does, a car on every traffic lot. The title starts at
`Title::reveal_at`: its sign up on black, the black lifting on the drone's view, no logos. The
engine stops, the music loop stops (the menu is the traffic alone; the music starts again as the
next run does), and the traffic layer comes back up to `TITLE_TRAFFIC_VOLUME`.

### Unlockables: the showroom

CARS on the main menu is `GameState::Showroom`, with a `Showroom` of `Room::Unlockables`
([`showroom.rs`](../src/showroom.rs)) beside the `Title`, which stays (its drone keeps swaying, its
highlight kept). `showroom.rs` is the move's timing, pure functions of how far along it is
(`along`: seconds from the key, run backwards on the way back): the camera looks up from the
drone's view (`SHOWROOM_LOOK_UP`), rises `SHOWROOM_SKY` (`SHOWROOM_RISE`), falls at the showroom
(`SHOWROOM_FALL`) and looks down at the car (`SHOWROOM_LOOK_DOWN`), 2.5 s in all
(`SHOWROOM_IN`), each stage overlapping the next a little. The camera is a heading and a pitch
(`CarRunner::showroom_view`): its pitch eases from the drone's up to `SHOWROOM_SKY_PITCH_DEG`
and, at the showroom, down to the car's; its heading turns from the drone's to the showroom's
(`Showroom::looking`, the shorter way round) only while it is looking up into the sky, so the
turn is never seen against the ground.

**The world moves on at the top of the rise.** The scene fills only ahead of its focus, so the
showroom is further along the road: `showroom_at` picks it `SHOWROOM_AWAY` on from the title's
start, how far drawn from the seed and a count of visits (a place of its own each time), and
steps on to a level stretch whose three lanes are each their own (`lanes::joinable` all open: no
exit lane leaving, no entrance lane joining) from `SHOWROOM_CLEAR` back down the road to past its
camera, no interchange within `INTERCHANGE_OPEN_BLEND`. When the camera reaches the top
(`Showroom::due`), `move_to_the_showroom` despawns every car (traffic, oncoming, ramp riders,
ghosts) and walks the stream on (`walk_to`, as QUIT does) with `spawn_lot`'s `traffic` off, so no
lot it fills gets a car; `keep_title_view` keeps the world `DRONE_VIEW` back down the road from
the car, as the camera looks that way. Looking up, nothing on the ground is in view, so the move
is unseen, and the frame it costs (some 80–100 ms in a release build) falls where the camera
stands still at the top. Both sides of the swap draw the camera from the same heading and pitch,
so it looks the same way before and after.

**The car** stands in the middle lane: `car_hidden` is false while the world is at the showroom,
`place_player` lifts it by `Showroom::lift` (`SHOWROOM_HOVER`, bobbing by `SHOWROOM_BOB`) and its
heading turns at `SHOWROOM_SPIN`, at `SHOWROOM_FACING` (front three quarters) as the camera has
looked down at it. The camera stands in front of it (`showroom_back`: far enough that the circle
it turns in fills `SHOWROOM_FRAME` of the view's width, so it fits an upright phone too),
`SHOWROOM_EYE` over the road, looking back down the road as the drone does.

**The signs** fade up as the camera looks down (`Showroom::signs`) while the main menu's fade as it
looks up (`Showroom::menu`). They stand where the driving HUD's do (`top_rects`, as the run's
`TopLayout` has them): a green CARS sign where the score's plate stands and as tall, its
lettering (`HUD_SHOWROOM_PT`) shrunk if need be to stand clear of the U-turn sign; and at the
foot, where the main menu's wheel stands, a wheel of the player's car's paints (`CAR_PAINTS`: each
one's name, its bodywork's and its stripes' colours, the best score that unlocks it, and
whether it is hidden while it is locked). Each paint on the wheel is a ribbon
(`paint_wheel`): a rounded bar in its bodywork's colour (`CarPaint::swatch`; the car's own from
`CAR_OWN_COLOURS`) with one stripe along it in its stripes', edged in white, `HUD_RIBBON_*` its
proportions. The car is drawn in the paint shown (`Showroom::shown`, `CarRunner::paint_drawn`);
`Space` or a tap on the band (`wheel::step`'s press) picks it as the one driven
(`CarRunner::driven`) and begins the way back, but for one not unlocked yet
(`Unlocks::unlocked`, against `CarRunner::best_ever`), which can't be picked. Going back by
the U-turn sign or `Escape` leaves the paint driven as it was. A locked paint's hint
(`Unlocks::hint`: the score it takes, in thousands or millions, `showroom::score_word`) stands
on a yellow sign under the CARS sign, where the spare life's sign stands while driving and as
tall, as wide as the widest hint this launch can show (`Unlocks::hints`) whichever it shows. A
hidden paint, while it is locked (`Unlocks::hidden`), stands on the wheel as `HIDDEN_PAINT`,
with no ribbon and no hint.

**Unlocking** (`showroom::Unlocks`, `CarRunner::unlocks`): each paint at its `CarPaint::unlock_at`,
unless `--unlock-at PAINT=SCORE` gives it another for the launch (`Unlocks::at`), and any
`--unlock` names unlocked whatever the best (`Unlocks::given`). Everything that asks whether a
paint is unlocked asks it: CARS, the NEW COLOR UNLOCKED banner (`beat_best_ever`), and the save's
paint as it is read.

**The paints.** Each is the player's car with two cells of its colour atlas filled
(`CAR_PAINT_CELLS`, the cells the rival swaps: the bodywork's yellow and the stripes' black) before
the atlas is uploaded (`load_repainted_model`, `fill_cells`), its meshes shared with the car as it
is; all are loaded at start-up (`CarRunner::player_paints`) and the player is drawn in the one
driven. The last is the rival's own (black, a yellow stripe).

**Blacked out.** A paint not unlocked yet stands the car in its place blacked out
(`CarRunner::blacked_out`, `PlacedModel::BlackedOut`, `CarRunner::blacked_out_car`): its parts
coloured per vertex uploaded again in `SHOWROOM_BLACKED_OUT` (`load_blacked_out_model`; the
vertex-colour pipeline ignores a material's base colour), its textured parts blacked by their
material's base colour as they are drawn, with no clear coat and nothing on it lit, and no
headlamps cast from it at night. Every light the shader adds is in proportion to a surface's
colour, so a black one stays black: a flat silhouette.

**The save** ([`save.rs`](../src/save.rs)): the best score of any run (`CarRunner::best_ever`) and
the paint driven, a `key value` line each in `~/Library/Application Support/Offramp/save.txt`
(`save::default_path`). The windowed launch reads it (`with_save`); a run that beats the best
writes it (`beat_best_ever`, saying any paint it unlocks), as does leaving the showroom. Written
beside its place and moved in, so never half written; a missing or unreadable one is a fresh
save. The tests and the smoke run keep none, and `--best` (`with_best`) previews the paints as if
its score were the best, keeping nothing.

The U-turn sign for
going back stands in the pause button's corner square (`top_rects(..).pause`): a white regulatory
plate, black bordered, the sign kit's `Picture::UTurn` in ink. `showroom_rects` gives the HUD's
own rects for clicking. The wheel turns as the main menu's does (a new type in its first paint),
`Left`/`Right` or the arrows go through its paints; `Escape` or the U-turn sign goes back.

**Back.** `leave_the_showroom` picks the next main menu at once, its drone's view beginning past
everything the showroom streamed (`title_start_from(show.s + spawn_ahead + spawn_interval)`), so
the walk fills its view with traffic; the camera turns to its drone's heading up in the sky. At
the top, `move_to_the_drone` makes it the `Title` and walks there, clearing the car's lane as QUIT
does. The freeway's traffic layer fades to silence over the rise there and back up to
`TITLE_TRAFFIC_VOLUME` over the fall back. At the top on the way there, `showroom_sound_up` starts
two layers from silence, up over the fall: the showroom's music (`SHOWROOM_MUSIC_ASSET` at
`SHOWROOM_MUSIC_VOLUME`) and the car idling (the engine's hum at `SHOWROOM_IDLE_RATE`, soft at
`SHOWROOM_IDLE_VOLUME`); BACK stops both over the rise (`showroom_sound_down`). The loop channel,
the driving music's, is left alone. When the move is done the `Showroom` goes and the game is
`Ready` on the title, CARS highlighted.


### The driver's handbook

HANDBOOK on the main menu is the same `GameState::Showroom`, its `Showroom` of
`Room::Handbook`: the same move there and back, the same place (a road of its own, no traffic),
and the same music; but the car is hidden there throughout (`car_hidden`, so neither drawn nor
lighting the road at night), and no engine idles under the music (`ShowroomSound::idle` is
Unlockables' alone). Its keys are the
pager's (`pager::step`): `Left`/`Right` turn a page, the mouse swipes the page shown
(`ShowroomRects::page`, pages `pitch` apart, the next just off the screen to its right).
`Pager` eases from page to page as a wheel eases round (`WHEEL_EASE`), turns on a swipe of
`PAGER_FLICK` of a page, and gives `PAGER_GIVE` past either end.

The words are [`handbook.rs`](../src/handbook.rs): `PAGES`, each a section (its number, its
title, its `Rule`s: a number, a heading, a few sentences, and the `Sign` pictured beside it). The
HUD sets a page (`set_page`) into pieces (the green band, lines of text, signs), breaking lines
between words to fit (`each_line`, allocating nothing), at type from `HUD_PAGE_MOST` down to
`HUD_PAGE_LEAST` times its size, the biggest that fits the page (`page`). The signs are the
game's own (`rule_sign`): the "×2", the stop sign (`stop_sign`, the pause button's), the near
miss's needle, the slippery road diamond, a police car and the evading sweep (`bonus_picture`,
`car_picture`), the rival's car, the spare life's blue cross; and a white sign
with arrows for steering and braking, a yellow one with a car in a burst for collisions, a green
one with the exit arrow for exits. Under the page, a dot for each, the one shown white.
### Sound

The engine's audio layer ([stickshift-audio](https://github.com/parsabee/StickShiftEngine/blob/main/crates/stickshift-audio/src/mixer.rs), reached as
`ctx.audio()`) plays sounds by opaque handle: `load`, `play_once`, a single music loop channel
(`play_looping`, `stop_looping`), **layers** (`play_layer`, `set_layer_volume`, `stop_layer`: loops
that play beside the music and each other, each with its own volume, faded over a duration), and
`set_master_volume`. As with the sun, the engine has no idea *which* sound is which — that is
entirely the demo's policy, and it is worth copying in four respects.

**Load at `init`, play from events.** Every WAV is loaded once in `init` into `Sounds` and
referenced by handle after that, exactly like the meshes; decoding a 27-second track is not
something that may happen near a fixed update. Nothing is played at load time. There is also no
error handling and no availability check at these call sites *on purpose*: the layer never fails
and never requires an audio device, so the same code is audible in the windowed build and a silent
no-op headlessly.

**The music starts when the player does, and never restarts.** It comes up as the first run
begins — as the player takes the car the title drove in, or on `Ready → Playing`, the first
`Space`, in a game built without a title — and then it keeps
looping for the rest of the session: a crash does not stop it and a replay does not restart it. The
alternative (stop on crash, restart on replay) cuts the track mid-phrase and restarts it from the
top on every retry, which in a game you retry constantly is far more noticeable than a bed that
simply keeps going under the game-over screen. The failure mode this avoids is the interesting one: a naive
"start the music when the state becomes `Playing`" fires again on every replay, so after one retry
the player hears two copies of the track drifting apart. Two things prevent it — the demo only
triggers on the transition, and the engine's layer has a **single loop channel** where re-asking for
the sound already looping starts nothing. The freeway's traffic comes up on the same edge, on a
layer of its own, and is kept the same way: started once a session, never again. The one break is
deliberate: quitting a run from the pause menu stops the music, the main menu being the freeway's
sound alone, and it starts again from the top as the next run begins.

**The title has a sound of its own, building to the drop.** The title opens silent, and the
freeway's traffic layer starts at `Volume::SILENT` on its first step and fades up to
`TITLE_TRAFFIC_VOLUME` (a few dB under where the music plays, the traffic alone) by
`Title::engine_gone_at`, where it stays. The start key starts the engine's pair of layers far off
(`ENGINE_FAR_VOLUME`) and fades them over the drive-in's second to a crescendo
(`ENGINE_CRESCENDO_VOLUME`, the roar well over the music's level), their playback rate gliding up
at the same time (`ENGINE_CRESCENDO_RATE`, through the engine's `set_layer_rate`), so the note
rises as it closes in. Over the same second the traffic sinks to `TRAFFIC_VOLUME`. A one-shot
whoosh (`pass_by.wav`, `PASS_BY_VOLUME`) is begun `PASS_BY_LEAD` before the car is level with the
drone (`Title::passing`), so its loudest moment lands there. As the player takes the car
(`take_control`), the crescendo drops over `ENGINE_DROP` (the roar to silence, the hum to
`ENGINE_HUM_VOLUME`, both rates to 1) and the music cuts in.

**The engine is a pair of layers per run.** [`start_engine`](../src/game.rs#L1005) starts a hum and
a roar, the roar silent; while `Up` is held the roar fades up over the hum
(`ENGINE_ROAR_FADE`), and fades back out when it is let go. A crash stops both, dying away over
`ENGINE_STOP_FADE`, and a replay starts a fresh pair. Volumes are set only on the change, never
every step.

**One-shots fire on edges, not from states.** Each is played from the step where its event
happens, never from anything that notices a state still holds — which would re-fire it every frame:

- a **tyre chirp** as `Up` is pressed;
- a **skid** as the tyre marks begin (their emitter's rate going from none to some), not again
  while they last;
- a **horn** from each traffic car the player passes within `NEAR_MISS_GAP`, once per car (a car is
  remembered while it is beside the player's);
- a **thud** from a bump, under the same `CRASH_BUMP_COOLDOWN` as its slowdown;
- a **crash** from `crash`, the run's one live→ended transition: a crunch for a low crash, a
  smash for a medium or high one ([below](#wreck-effects)).

Chirps, skids and horns each have a few recordings, played in turn so a repeat is not the same
sound twice.

Levels are named constants in [config.rs](../src/config.rs) (the "Audio mix" section), in decibels
relative to each file's recorded level; every committed WAV is peak-normalised, so a level is how
far under full scale it plays. The music sits ~11 dB under the crashes so they cut through, the
traffic about as far under the music, and the master keeps a little headroom because the beds and
a crash land on top of each other at the exact moment a run ends.

All of it is tested with **no audio device and nothing to listen to**: the headless harness holds a
silent layer that still records every request, so
`the_music_is_never_layered_across_a_crash_and_replay` drives run → crash → replay → crash and
asserts one loop and one traffic layer were ever started,
`a_crash_sounds_once_per_ended_run_and_not_once_per_frame` plays the crash out and sits in
`GameOver` for 500 frames and asserts the crash count did not climb, and the engine, chirp, skid,
horn and bump tests check each sound starts on its edge and not again.

---

## 6. Determinism and testing

**The seeded PRNG.** [rng.rs](../src/rng.rs) holds two deliberately separate
sources of randomness, and neither reads wall-clock time:

- [`Rng`](../src/rng.rs#L30), a SplitMix64 seeded once from
  [`config::SEED`](../src/config.rs#L89), advanced *only* when `spawn_lot`
  picks an obstacle lane. This is the sequence tests depend on.
- [`hash_u64`](../src/rng.rs#L64) and the `*_for_slot` helpers, which derive
  **cosmetic** choices (traffic-car variant and its paint, lateral jitter) straight from the
  lot's index without touching `Rng`. Whether a traffic lot spawns a car, and everything about its
  driver, come from the lot's hash the same way. The road's curves come from the same seed, one
  generator per section of road ([§3](#the-road)), and so do its districts and every plot's
  buildings and their colourways ([city.rs](../src/city.rs)), from the seed, the lot and the side.

The split is the point: adding scenery variety can never perturb the obstacle world. The same
seed always produces the same lane sequence and the same obstacle positions whether or not a
building is drawn beside them.

**The `--smoke` oracle.** `cargo run -p offramp -- --smoke` boots the same `Game` under the
headless driver, runs **120 frames** against a `NullRenderer` with no GPU and no Metal device,
asserts the driver ran exactly that many frames, prints `smoke: 120 frames OK`, and exits 0
([main.rs:219](../src/main.rs#L219)). Like the tests, it is built without the title. It taps `Space` on the first frame —
without that it would replay 120 frames of a motionless title screen and assert nothing — then
releases it, so the car runs straight down the middle lane on empty input, on the straight every
session opens with. It is the game's
continuous oracle: CI runs it on every push to `main` and every pull request
([ci.yml](../.github/workflows/ci.yml)), and two unit tests pin both the run and the exact stdout
contract line ([main.rs:247](../src/main.rs#L247)).

**The headless harness.** [`Headless`](https://github.com/parsabee/StickShiftEngine/blob/v0.2.2/crates/stickshift-core/src/headless.rs#L92) is what makes
gameplay testable at all. It owns the engine state a `Game` runs against — scene, input, perf,
accumulator, a `NullRenderer`, and a **silent** `Audio` layer — runs `init` once, and steps frames on
the synthetic clock. A test can seed input before a run (`input_mut`), step in chunks, and afterwards
inspect the ECS world, the `Scene`, the recorded draws, the engine-owned `camera`, **and what the
game asked to hear** (`audio`). Those last two accessors are why the demo can test *view* and *sound*
behaviour with no GPU and no speakers — `the_camera_stays_with_the_car_across_a_rebase` asserts on
real camera poses, and the two audio tests on real play requests, in a plain `cargo test`.

The demo's own suite ([game.rs:2476](../src/game.rs#L2476) onward) covers, all
headlessly: steering (a held key turns the car, its transform and its headlight beams that way;
let go and it straightens up where it is; both keys cancel), touching a guardrail ending the run,
no place across the road (rails and lane lines included) that traffic never drives through,
the curving road late in a session (the player, every traffic car and every building standing
where the road puts them and turned with it, each lot's meshes freed as it falls behind and none
drawn after, the camera looking down the road through curves and lane changes), the frozen title state and the
opening fade retiring on the fixed timestep, the title's opening (the start key taken only once its
main menu is up; a second later the car come in past the drone, down an open lane touching
nothing, to where the run begins at its speed and the camera the chase camera; the drone's traffic
coming for minutes, none lost, and its world standing to the far end of its view until the player
has the car), the difficulty ramp and its cap (including that the
cap, accelerating flat out on top of it, keeps per-step motion below the footprints' overlap
window, so collisions cannot tunnel), accelerating (twice the speed over a second held and back in
half once let go, scoring faster, traffic cruising at the run's pace regardless, a bump knocking it
out, and every hit harder for it), the
crash test matching the cars' bodies, traffic (speeds of its own and never above the player's,
never moving into the player or another car over a 20 000-frame drive, lane changes with three in
four signalled a full second first, blinkers and brake lights reaching the drawn lamps, the corner
lamps split by side, about as many cars on screen as standing traffic had, and the same drive
every time), crash → `Crashing` → `GameOver` → replay, how hard a hit is (a square hit crashing
from the start, a glancing hit only bumping early on but crashing once the run has picked up
speed, a guardrail turning the car back off it early on, slower for it but never below the start,
and crashing it at speed), the crash itself (the cars it takes carrying on and coming to rest
within its time with the score standing, thrown up and tipped over at speed and drawn so, `Space`
skipping it, the camera drifting to a stop while it watches, traffic braking for the wreck or
joining it and never driving into it, a replay clearing it), sparks (the emitter's sparks bouncing
off the road, a bump throwing them from between the cars, a rail from its face, a harder crash
throwing more, a rebase carrying them as far as the world, and in the wreck: an impact throwing them
where the cars meet, a car on its roof but not one on its wheels, grinding along a rail), tyre smoke
and marks (a puff off both rear tyres on pressing `Up`, thinning as the speed builds and none held
at full speed; no marks from a quick lane change, marks from a held turn that darken and stop on
release, a flick marking sooner than a fresh turn, the marks lying flat on the road under the rear
tyres, a crash stopping both), sound (the engine roaring over its hum while `Up` is held and a
chirp once as it is pressed, a skid as the marks begin and not again while they last, a horn once
per car passed close and none for a wide pass, a bump's thud without a crash, a crash's sound and
effects by how hard it hit), the wreck's effects (steam, smoke and flames by tier, under the
bonnet as the wreck moves, put out by a replay), scoring (the run's speed a second, exactly double from the moment `Up`
is pressed and still only double flat out, faster later in a run; a near miss paying once between
two cars and between a car and a rail, about 100 at the start and scaled up and doubled later, a
wide gap paying nothing, a crash taking the ×2 away; the white ×2 sign beside the score plate and
as tall as it, and a bonus sign centred over the car, rising, fading and gone), obstacle streams
identical across two runs of the same seed, streaming staying bounded over 5 000 frames (with exactly one physics body per live obstacle, still
in step with its transform after a rebase), the
two long-run rebase tests from [§3](#3-scene-streaming-and-the-floating-origin-rebase), nothing
despawned while its light or shadow can still reach the view, and the time of day: a day of six
one-minute phases and eight minutes, no visible jump anywhere in it (the sky fill tinted as the
renderer tints it included), a sun that never turns faster than a degree a second, the sun handed
to the moon only in the dark, a clock that runs only while driving and carries across a crash, the
clock's sun pushed every frame, the night lights and glows present at night and absent by day and
inside the light cap, night lights coming up gradually far ahead, the committed models' lamp and
window names, the streetlight layout, and the far city band: its exact hand-over to the stream
(through a rebase, on a straight road and through curves), and no building ever appearing at full
height ([daytime.rs](../src/daytime.rs) has the clock's own tests, [road.rs](../src/road.rs) the
road's: straight at the start, the heading limit, every curve takeable at top speed, curves growing
over the session, positions continuous along it, the same road from the same seed, and the rebase;
[vehicle.rs](../src/vehicle.rs) the car's: the grip cap at every speed, a lane crossed in about the
same time at any speed, straightening without swinging past, following a curve round and lining up
with it with no key held, the wheel that holds a curve, the inside of a curve covering more road, the guardrails, and
the footprint test; and [traffic.rs](../src/traffic.rs) the drivers': settling at cruising speed,
following a slower car at a safe distance, passing it, staying out of a lane the player is coming
up on, never stepping into the player, blinking before moving, following a curve in its lane,
places spread across the lane and kept in the next one, two cars in one lane never passing side by
side, a lane change never sweeping across the player alongside, and the share of signallers).

The long-drive tests steer with an autopilot ([autopilot.rs](../src/autopilot.rs), built only
for the tests and the demo recorder). Each step it simulates a few plans over the next two
seconds (head for each lane, now or after a short wait) against the traffic (each car driving on at
its speed and drifting toward the lane it is heading for), picks the one that
stays clear longest, and steers there by holding the arrow keys, through the game's own input.
Letting go lines the car up with the road, curves included, so it only steers to change lanes. It
still crashes now and then at speed, so those tests replay after a crash and check every crash
against the cars' bodies.

Two things the demo deliberately does *not* do, so you don't go looking for them: collision is a
game-side test of the cars' footprints in the road's frame
([`hits`](../src/game.rs#L847)), not a contact query against the obstacles' physics bodies;
and player motion is **kinematic**, a bicycle model in game code with its transform written
directly, never solved (the engine's
[ARCHITECTURE §5](https://github.com/parsabee/StickShiftEngine/blob/v0.2.2/docs/ARCHITECTURE.md#5-physics-decision)).

---

## 7. The boundary, and what enforces it

The demo names cars, roads, lanes, obstacles and scores freely. No engine crate does — and that
is not a convention, it is a test.

Five crates carry a self-scanning **guard test** that embeds the crate's own source with
`include_str!` and fails if a forbidden game word appears as a whole token anywhere in it:

| Guard test | Crate |
|---|---|
| `boundary_tests::no_game_specific_symbols` ([lib.rs:140](https://github.com/parsabee/StickShiftEngine/blob/v0.2.2/crates/stickshift-core/src/lib.rs#L140)) | `stickshift-core` |
| `tests::no_game_specific_symbols` ([lib.rs:1246](https://github.com/parsabee/StickShiftEngine/blob/v0.2.2/crates/stickshift-scene/src/lib.rs#L1246)) | `stickshift-scene` |
| `guard_tests::no_game_specific_symbols` ([lib.rs:74](https://github.com/parsabee/StickShiftEngine/blob/v0.2.2/crates/stickshift-assets/src/lib.rs#L74)) | `stickshift-assets` |
| `guard_tests::no_game_specific_symbols` ([lib.rs](https://github.com/parsabee/StickShiftEngine/blob/v0.2.2/crates/stickshift-audio/src/lib.rs)) | `stickshift-audio` |
| `tests::test_no_game_specific_symbols` ([lib.rs:723](https://github.com/parsabee/StickShiftEngine/blob/v0.2.2/crates/stickshift-ecs/src/lib.rs#L723)) | `stickshift-ecs` |

The forbidden words are assembled from ASCII byte codes rather than written as literals, so each
test's own body contains no occurrence of them and can scan every file in its crate — itself
included — with no exclusion window. Matching is case-insensitive and whole-word, so an
incidental substring inside a larger identifier does not trip the guard.

The practical consequence for a game author: **if a concept has a game name, it belongs in your
crate.** The demo's per-entity variant tags are the clearest illustration —
[components.rs](../src/components.rs) defines `TrafficVariant`,
`BuildingVariant`, `GuardrailTag` and `Obstacle` as ordinary hecs components that ride on the *same* entities
as the engine-generic `TransformComponent` / `RenderComponent`. They
compose freely; they just cannot be *defined* in `stickshift-ecs`, because the guard would reject them
there.

One more guard bears on the demo, and it runs in the engine's own CI
([ci.yml](https://github.com/parsabee/StickShiftEngine/blob/v0.2.2/.github/workflows/ci.yml)), not
this repo's: the **render-seam firewall**, which fails if
`cargo tree -p stickshift-render-api -e normal` mentions `metal`. Combined with the factory
injection in [§1](#1-the-game--enginectx-boundary), `metal` reaches the process only through
`stickshift-render` and the game binary.

For the layer diagram, the crate dependency graph, and the sequence diagrams of the frame loop,
streaming and asset load, see [DESIGN.md](https://github.com/parsabee/StickShiftEngine/blob/v0.2.2/docs/DESIGN.md) §1, §2, §5, §8, §9 — this document does not
duplicate them. The invariant table in [DESIGN.md](https://github.com/parsabee/StickShiftEngine/blob/v0.2.2/docs/DESIGN.md) §11 lists every cross-cutting
invariant and the mechanism that enforces it.

---

## 8. Running it

```sh
cargo run -p offramp                        # windowed, Metal backend (macOS)
cargo run -p offramp -- --smoke             # headless oracle: 120 frames, prints "smoke: 120 frames OK", exits 0
cargo run -p offramp -- --time-of-day dusk  # hold dawn, morning, noon, afternoon, dusk or night
```

| Key | Action |
|---|---|
| `Left` / `Right` | Steer left / right, for as long as the key is held |
| `Up` | Accelerate, for as long as the key is held; in a menu, the button above |
| `Down` | Brake; in a menu, the button below |
| `Space` | Press the highlighted button (on the main menu, DRIVE starts the run); replay after a crash |
| `Escape` | Pause the run, and resume it |
| Mouse | Click a menu's button, or the pause button |
| `Cmd-Q` | Quit (as does the window's close button) |

Controls are handled at [game.rs:769](../src/game.rs#L769) (steering),
[game.rs:777](../src/game.rs#L777) (accelerating) and
[game.rs:2348](../src/game.rs#L2348) (`Space`, per state). The windowed run turns the engine's
`quit_on_escape` off, so `Escape` reaches the game, which pauses with it ([below](#pausing-and-the-menus)).

The **Graphics** menu in the macOS menu bar adjusts shadows, shadow distance, draw distance and
resolution. It comes from the engine's windowed entry, not the demo. The only demo-side
code is the HUD's UI scale in [hud.rs](../src/hud.rs), which keeps the text the
same size at every resolution. Draw distance scales the demo's 180-unit reach and its fog together
(0.5× / 0.75× / 1×). See [GETTING_STARTED.md](https://github.com/parsabee/StickShiftEngine/blob/v0.2.2/docs/GETTING_STARTED.md#graphics-settings-the-built-in-menu-or-your-own-ui).

### The web build

The same binary crate builds for `wasm32-unknown-unknown` and runs in a web page, on WebGPU,
through the engine's browser host (`stickshift_web::start`): `main` there spawns
[`web::run`](../src/web.rs), and the window's code (the CLI's run, the winit runner, recording,
diagnostics) is compiled out. The engine's `stickshift-core` is built without `windowed` there
(the game's `Cargo.toml` turns it on natively only), and `stickshift-web` comes in.

- **Files.** [`build.rs`](../build.rs) lists every runtime file under `assets/` (models, the
  sounds, the font atlas). `web::run` fetches them all at once from `assets/` beside the page,
  counting them in on the page's status line, and hands them to `files::provide`; from then on
  `files::read` serves them by the same paths the native build reads from disk
  (`asset_root::init` is `assets` there).
- **Flags.** The page's address is read as the command line: `?road-rage&seed=42` is
  `--road-rage --seed 42` (`web::query_args`), parsed by the same `Cli`, so `Cli::game` builds the
  game alike. The window's own flags do nothing.
- **The save** goes to the page's `localStorage` under `offramp.save` (`save::default_path` and
  `Save::load`/`store` there), in the same text.
- **The menu** has no QUIT (`MainChoice::ALL`): there is nothing to quit to.
- **Not drawn there yet:** particles (the wreck's smoke, sparks, tyre smoke, rain), which the
  engine's WebGPU backend does not draw yet. The game creates and feeds its emitters as ever.

`scripts/web.sh` builds it (`cargo build --target wasm32-unknown-unknown`, then `wasm-bindgen
--target web`) into `target/web` with [`web/index.html`](../web/index.html) and the runtime files.
CI lints the web build (`cargo clippy --target wasm32-unknown-unknown -- -D warnings`).

---

## See also

- [GETTING_STARTED.md](https://github.com/parsabee/StickShiftEngine/blob/v0.2.2/docs/GETTING_STARTED.md) — the minimal steps to stand up your own game.
- [README.md](../README.md) — the game's README:
  how to run it, the module map, and the asset licences.
- [ARCHITECTURE.md](https://github.com/parsabee/StickShiftEngine/blob/v0.2.2/docs/ARCHITECTURE.md) — authoritative constraints (the *why*).
- [DESIGN.md](https://github.com/parsabee/StickShiftEngine/blob/v0.2.2/docs/DESIGN.md) — diagrams. · [INTEGRATION.md](https://github.com/parsabee/StickShiftEngine/blob/v0.2.2/docs/INTEGRATION.md) — test/doc discipline.
- Inline API docs: `cargo doc --workspace --no-deps --open`.
